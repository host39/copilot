//! Prefix search with the default ts_rank weights. Eligibility and rank are separate:
//! two prefixes can match one position and a compound may impose a phrase constraint.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::sync::LazyLock;

use crate::repositories::search::{Clauses, MAX_OCCURRENCES, WEIGHT, headline, words};

pub(crate) struct ChatQuery {
    plan: Clauses,
}

type Postings<'a> = BTreeMap<Cow<'a, str>, Vec<u16>>;

impl ChatQuery {
    pub(crate) fn new(query: &str) -> Self {
        let plan = Clauses::new(words(query).map(|(_, word)| word.into_owned()).collect());
        Self { plan }
    }

    /// The title branch does not need a rank.
    pub(crate) fn matches(&self, text: &str) -> bool {
        self.document(text).is_some()
    }

    pub(crate) fn rank(&self, text: &str) -> Option<f32> {
        let doc = self.document(text)?;
        if self.plan.terms.len() == 1 {
            Some(frequency(&doc))
        } else {
            Some(proximity(&doc, &self.plan.terms))
        }
    }

    /// Generate this only for the final message hits. Titles use the original title.
    pub(crate) fn snippet(&self, text: &str) -> String {
        headline::snippet(&self.plan, text)
    }

    fn document<'a>(&self, text: &'a str) -> Option<Postings<'a>> {
        let terms = &self.plan.terms;
        if terms.is_empty() {
            return None;
        }
        let mut doc = Postings::new();
        let mut seen = vec![false; terms.len()];
        for (position, word) in words(text) {
            let mut found = false;
            for (term, present) in terms.iter().zip(&mut seen) {
                if word.starts_with(term) {
                    found = true;
                    *present = true;
                }
            }
            if found {
                let hits = doc.entry(word).or_default();
                if hits.len() < MAX_OCCURRENCES && hits.last() != Some(&position) {
                    hits.push(position);
                }
            }
        }
        if seen.contains(&false) {
            return None;
        }
        for group in &self.plan.groups {
            if group.len() > 1 && !phrase(&doc, terms, group) {
                return None;
            }
        }
        Some(doc)
    }
}

/// A compound operand becomes a sequence of adjacent prefix tests on reparse.
fn phrase(doc: &Postings<'_>, terms: &[String], group: &[usize]) -> bool {
    let occurrences = |index: usize| {
        doc.iter()
            .filter(move |(word, _)| word.starts_with(&terms[index]))
            .flat_map(|(_, hits)| hits.iter().copied())
    };
    let mut ends: Vec<_> = occurrences(group[0]).collect();
    for &index in &group[1..] {
        ends.sort_unstable();
        ends = occurrences(index)
            .filter(|p| ends.binary_search(&(p - 1)).is_ok())
            .collect();
        if ends.is_empty() {
            return false;
        }
    }
    true
}

fn frequency(doc: &Postings<'_>) -> f32 {
    // One harmonic sum per actual completion. The normalizer and final addition
    // are double precision, with a round to float after each completion.
    let mut score = 0.0_f32;
    for hits in doc.values() {
        let sum = (1..=hits.len()).fold(0.0_f32, |s, j| s + WEIGHT / (j * j) as f32);
        score = (f64::from(score) + f64::from(sum - WEIGHT + WEIGHT) / 1.644_934_066_85) as f32;
    }
    score
}

static PAIR_WEIGHTS: LazyLock<[f32; 102]> = LazyLock::new(|| {
    std::array::from_fn(|distance| {
        let weight = if distance > 100 {
            1e-30_f32
        } else {
            (1.0 / (1.005 + 0.05 * (distance as f64 / 1.5 - 2.0).exp())) as f32
        };
        (WEIGHT * WEIGHT * weight).sqrt()
    })
});

fn proximity(doc: &Postings<'_>, terms: &[String]) -> f32 {
    // calc_rank_and retains only the *last* completion of each previous
    // operand. Keep the UTF-8 byte order and its per-pair rounding.
    let mut score = None;
    let mut previous: Vec<&[u16]> = Vec::new();
    for term in terms {
        let mut last = None;
        for (word, hits) in doc {
            if !word.starts_with(term) {
                continue;
            }
            last = Some(hits.as_slice());
            for other in &previous {
                for &position in hits {
                    for &prior in *other {
                        let distance = position.abs_diff(prior);
                        if distance == 0 {
                            continue;
                        }
                        let pair = PAIR_WEIGHTS[usize::from(distance.min(101))];
                        let next = match score {
                            None => pair,
                            Some(r) => {
                                (1.0 - (1.0 - f64::from(r)) * (1.0 - f64::from(pair))) as f32
                            }
                        };
                        // All pairs are <= 0.1. From here even the strongest pair
                        // changes the result by less than half an f32 ULP.
                        if next >= 1.0 - 2.0 * f32::EPSILON {
                            return next;
                        }
                        score = Some(next);
                    }
                }
            }
        }
        if let Some(hits) = last {
            previous.push(hits);
        }
    }
    score.unwrap_or(1e-20)
}

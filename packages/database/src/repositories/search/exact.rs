//! Exact OR retrieval and the distinct per-word predicates used by file search.

#[cfg(test)]
use crate::repositories::search::Clauses;
use crate::repositories::search::{MAX_OCCURRENCES, WEIGHT, distinct, words};

/// A supplied query with no lexemes matches nothing. An absent query is handled
/// by the repository without constructing a plan.
pub(crate) struct RetrievalQuery(Vec<String>);

impl RetrievalQuery {
    pub(crate) fn new(query: &str) -> Self {
        Self(distinct(query))
    }

    pub(crate) fn rank(&self, text: &str) -> Option<f32> {
        // Every matching occurrence forms a one-word cover, even when two
        // different terms share the final saturated position.
        let mut count = 0;
        occurrences(&self.0, text, |_, _| count += 1);
        (count > 0).then(|| (f64::from(count) * f64::from(WEIGHT)) as f32)
    }
}

fn occurrences(terms: &[String], text: &str, mut visit: impl FnMut(u16, usize)) {
    let mut seen = vec![(0, 0); terms.len()];
    for (position, word) in words(text) {
        if let Ok(index) = terms.binary_search_by(|term| term.as_str().cmp(&word)) {
            let (last, count) = &mut seen[index];
            if *last != position && *count < MAX_OCCURRENCES {
                *count += 1;
                *last = position;
                visit(position, index);
            }
        }
    }
}

#[cfg(test)]
pub(crate) struct FileQuery(Clauses);

#[cfg(test)]
impl FileQuery {
    pub(crate) fn new(query: &str) -> Self {
        Self(Clauses::new(distinct(query)))
    }

    pub(crate) fn len(&self) -> usize {
        self.0.groups.len()
    }

    /// Each original query word counts at most once per piece. Return its
    /// index in the sorted term list for the frequency and coverage passes.
    pub(crate) fn matches(&self, text: &str) -> Vec<usize> {
        let mut seen = vec![false; self.0.terms.len()];
        for (_, word) in words(text) {
            if let Ok(index) = self
                .0
                .terms
                .binary_search_by(|term| term.as_str().cmp(&word))
            {
                seen[index] = true;
            }
        }
        self.0
            .groups
            .iter()
            .enumerate()
            .filter(|(_, group)| !group.is_empty() && group.iter().all(|&index| seen[index]))
            .map(|(index, _)| index)
            .collect()
    }

    /// Include pieces without matches in total, and words without hits in the denominator.
    pub(crate) fn weights(&self, total: u64, frequencies: &[u64]) -> Vec<f64> {
        debug_assert_eq!(frequencies.len(), self.len());
        frequencies
            .iter()
            .map(|&hits| ((total as f64 - hits as f64 + 0.5) / (hits as f64 + 0.5)).ln_1p())
            .collect()
    }

    pub(crate) fn score(&self, hits: &[usize], weights: &[f64]) -> f32 {
        if hits.is_empty() {
            return 0.0;
        }
        let matched: f64 = hits.iter().map(|&index| weights[index]).sum();
        (matched / weights.iter().sum::<f64>()) as f32
    }

    /// ts_rank_cd over the OR of the reparsed AND clauses. Only the bounded
    /// shortlist needs this tie-break rank.
    pub(crate) fn rank(&self, text: &str) -> f32 {
        let mut doc = Vec::new();
        occurrences(&self.0.terms, text, |pos, index| doc.push((pos, index)));
        doc.sort_unstable();

        // For each new end, the latest matching start of a clause is the
        // earliest of its members' last occurrences. Moving past that start
        // permits overlapping covers, just as PostgreSQL's backwards scan does.
        let mut last = vec![None; self.0.terms.len()];
        let mut next = 0;
        let mut rank = 0.0;
        for (end, &(position, index)) in doc.iter().enumerate() {
            last[index] = Some(end);
            let start = self
                .0
                .groups
                .iter()
                .filter(|group| group.contains(&index))
                .filter_map(|group| group.iter().map(|&i| last[i]).min().flatten())
                .max();
            if let Some(start) = start.filter(|&s| s >= next) {
                let width = end - start;
                let span = usize::from(position - doc[start].0);
                let noise = span.checked_sub(width).unwrap_or(width / 2);
                rank += f64::from(WEIGHT) / (1 + noise) as f64;
                next = start + 1;
            }
        }
        rank as f32
    }
}

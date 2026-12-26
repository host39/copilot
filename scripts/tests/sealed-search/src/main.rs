//! Synthetic CPU and working-set experiment for ADR-018. No SQL, model calls or user data.
//! The simple prefix scorer estimates costs. It cannot certify PostgreSQL search parity.
//! Run with cargo run --release --locked --manifest-path scripts/tests/sealed-search/Cargo.toml

use std::collections::{HashMap, HashSet};
use std::io::{self, Write};
use std::time::Instant;

use half::f16;
use half::slice::HalfFloatSliceExt;
use rsauth::{EncryptionConfig, SealedField, Sealer};
use uuid::Uuid;

const OWNER: Uuid = Uuid::from_u128(1);
const OTHER: Uuid = Uuid::from_u128(2);
const TERMS: SealedField = SealedField::new("fixture", "bench.words", "prefix");
const TEXT: SealedField = SealedField::new("fixture", "bench.messages", "text");
const NOTES: SealedField = SealedField::new("fixture", "bench.notes", "embedding");
const CHUNKS: SealedField = SealedField::new("fixture", "bench.chunks", "embedding");
const DIM: usize = 1536;

struct Row {
    owner: Uuid,
    sealed: Vec<u8>,
}

type Index = HashMap<Vec<u8>, Vec<usize>>;
type Hits = Vec<(f64, usize)>;

// Only for disposable synthetic word candidates. Each posting list is in ascending row order.
fn key(cipher: &Sealer, owner: Uuid, word: &str) -> Vec<u8> {
    let prefix = word.chars().take(4).collect::<String>();
    let mut input = owner.as_bytes().to_vec();
    input.extend_from_slice(prefix.as_bytes());
    cipher.hash(TERMS, &input)
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
}

fn message(id: usize) -> String {
    let length = match id % 20 {
        0 => 2048,
        1..=5 => 512,
        _ => 128,
    };
    let mut text = String::new();
    if id.is_multiple_of(997) {
        text.push_str("Rare-nebula Café build_904 ");
    }
    if id.is_multiple_of(11) {
        text.push_str("project milestone ");
    }
    let phrases = [
        "the weekly status update for item ",
        "please summarize the release notes ",
        "File uploaded with request number ",
        "follow up on the meeting for ticket ",
        "read the draft and check the totals ",
        "what time is the next train to stop ",
        "retry the failed test in run ",
        "budget for the next order ",
    ];
    let mut n = id;
    while text.len() < length {
        n = n.wrapping_mul(1664525).wrapping_add(1013904223);
        text.push_str(phrases[(n >> 12) % phrases.len()]);
        text.push_str(&(n % 4096).to_string());
        text.push_str(". ");
    }
    text.truncate(length);
    text
}

fn build_index(cipher: &Sealer, rows: &[Row]) -> Index {
    let mut index = Index::new();
    for (id, row) in rows.iter().enumerate() {
        let place = TEXT.at(rsauth::UserId::from(row.owner), id);
        let text = cipher
            .open_text(&place, &row.sealed)
            .expect("fixture text")
            .to_lowercase();
        let mut prefixes = HashSet::new();
        for word in words(&text) {
            for (i, c) in word.char_indices().take(4) {
                prefixes.insert(&word[..i + c.len_utf8()]);
            }
        }
        for prefix in prefixes {
            index
                .entry(key(cipher, row.owner, prefix))
                .or_default()
                .push(id);
        }
    }
    index
}

fn vector(id: usize) -> [f16; DIM] {
    // Eight dense clusters. The first two vectors of each cluster tie.
    let mut n = (if id < 16 { id / 2 } else { id }) as u32;
    let cluster = n % 8;
    std::array::from_fn(|i| {
        n = n.wrapping_mul(1664525).wrapping_add(1013904223);
        let noise = (n >> 16) as f32 / 65536.0 - 0.5;
        let signal = if i % 8 == cluster as usize { 0.5 } else { 0.0 };
        f16::from_f32(noise + signal)
    })
}

fn cosine(bytes: &[u8], query: &[f32]) -> f64 {
    assert_eq!(bytes.len(), DIM * 2);
    let half: [f16; DIM] =
        std::array::from_fn(|i| f16::from_le_bytes([bytes[2 * i], bytes[2 * i + 1]]));
    let mut decoded = [0.0; DIM];
    half.convert_to_f32_slice(&mut decoded);
    let (mut dot, mut xx, mut yy) = (0.0, 0.0, 0.0);
    for (&x, &y) in decoded.iter().zip(query) {
        let (x, y) = (f64::from(x), f64::from(y));
        dot += x * y;
        xx += x * x;
        yy += y * y;
    }
    dot / (xx * yy).sqrt()
}

enum Query {
    Prefix(Vec<&'static str>),
    Semantic(Box<[f32; DIM]>, &'static str),
}

impl Query {
    fn score(&self, bytes: Vec<u8>) -> Option<f64> {
        match self {
            Self::Prefix(terms) => {
                let text = String::from_utf8(bytes)
                    .expect("fixture text")
                    .to_lowercase();
                let mut rank = 0;
                for term in terms {
                    let count = words(&text).filter(|word| word.starts_with(term)).count();
                    if count == 0 {
                        return None;
                    }
                    rank += count;
                }
                Some(rank as f64)
            }
            Self::Semantic(query, _) => Some(cosine(&bytes, query.as_slice())),
        }
    }

    fn candidates<'a>(&self, cipher: &Sealer, index: &'a Index) -> &'a [usize] {
        let lookup = |term: &str| {
            index
                .get(&key(cipher, OWNER, term))
                .map_or(&[][..], Vec::as_slice)
        };
        match self {
            Self::Prefix(terms) => terms
                .iter()
                .map(|t| lookup(t))
                .min_by_key(|s| s.len())
                .expect("query"),
            Self::Semantic(_, term) => lookup(term),
        }
    }
}

struct Corpus<'a> {
    cipher: &'a Sealer,
    rows: Vec<Row>,
    index: Index,
    field: SealedField,
    limit: usize,
}

impl Corpus<'_> {
    fn search(&self, query: &Query, indexed: bool) -> (Hits, usize) {
        let mut hits = Hits::with_capacity(self.limit + 1);
        let mut opened = 0;
        let mut visit = |id: usize| {
            let row = &self.rows[id];
            if row.owner != OWNER {
                return;
            }
            let place = self.field.at(rsauth::UserId::from(OWNER), id);
            let bytes = self.cipher.open(&place, &row.sealed).expect("fixture row");
            opened += 1;
            if let Some(score) = query.score(bytes) {
                // Latest first for messages and notes, earliest file/part first for chunks.
                let tie = if self.field == CHUNKS { !id } else { id };
                let hit = (score, tie);
                let at = hits.partition_point(|entry| *entry > hit);
                if at < self.limit {
                    hits.insert(at, hit);
                    hits.truncate(self.limit);
                }
            }
        };
        if !indexed {
            (0..self.rows.len()).for_each(visit);
        } else {
            let candidates = query.candidates(self.cipher, &self.index);
            for &id in candidates {
                visit(id);
            }
            if matches!(query, Query::Semantic(..)) {
                // Word matches can go first but cannot rule out a better semantic match.
                let mut marked = candidates.iter().copied().peekable();
                for id in 0..self.rows.len() {
                    if marked.next_if_eq(&id).is_none() {
                        visit(id);
                    }
                }
            }
        }
        (hits, opened)
    }
}

fn run(cipher: &Sealer, n: usize, field: SealedField, limit: usize) -> io::Result<()> {
    let labels = [
        "east", "west", "blue", "pink", "lamp", "room", "july", "june",
    ];
    let queries = if field == TEXT {
        [
            "week",
            "s",
            "café",
            "milest",
            "rare neb",
            "build 904",
            "item 403",
            "project update",
            "the the",
            "nothing",
            "updating",
            "status for",
        ]
        .into_iter()
        .map(|s| Query::Prefix(words(s).collect()))
        .collect::<Vec<_>>()
    } else {
        labels
            .iter()
            .enumerate()
            .map(|(i, label)| {
                let mut query = Box::new([0.0; DIM]);
                vector(2 * i).convert_to_f32_slice(query.as_mut_slice());
                Query::Semantic(query, label)
            })
            .collect()
    };
    let mut rows = Vec::with_capacity(n + 16);
    for id in 0..n + 16 {
        let owner = if id < n { OWNER } else { OTHER };
        let place = field.at(rsauth::UserId::from(owner), id);
        let source = if id < n { id } else { id - n };
        let sealed = if field == TEXT {
            cipher.seal(&place, message(source).as_bytes())
        } else {
            let bytes: Vec<_> = vector(source)
                .iter()
                .flat_map(|x| x.to_le_bytes())
                .collect();
            cipher.seal(&place, &bytes)
        };
        rows.push(Row { owner, sealed });
    }
    let started = Instant::now();
    let index = if field == TEXT {
        build_index(cipher, &rows)
    } else {
        let mut index = Index::new();
        // One independent word label per vector. The tied winners have no word in common.
        for (id, row) in rows.iter().enumerate().skip(16) {
            index
                .entry(key(cipher, row.owner, labels[(id / 8) % 8]))
                .or_default()
                .push(id);
        }
        index
    };
    let build = started.elapsed();
    let sealed: usize = rows.iter().map(|r| r.sealed.len()).sum();
    let max = rows.iter().map(|r| r.sealed.len()).max().expect("rows");
    let postings: usize = index.values().map(Vec::len).sum();
    let keys: usize = index.keys().map(Vec::len).sum();
    let mut out = io::stdout().lock();
    writeln!(
        out,
        "{} rows={n} sealed_bytes={sealed} max_row={max} build_ms={} postings={postings} index_payload_bytes={}",
        field.table(),
        build.as_millis(),
        keys + postings * size_of::<usize>()
    )?;
    let corpus = Corpus {
        cipher,
        rows,
        index,
        field,
        limit,
    };
    measure(&corpus, &queries, n, &mut out)
}

fn measure(
    corpus: &Corpus<'_>,
    queries: &[Query],
    n: usize,
    out: &mut impl Write,
) -> io::Result<()> {
    let field = corpus.field;
    let mut samples = [Vec::new(), Vec::new()];
    let mut opened = [0; 2];
    let mut first = [0.0; 2];
    for pass in 0..=3 {
        for (i, q) in queries.iter().enumerate() {
            let mut results = [Hits::new(), Hits::new()];
            for variant in [(pass + i) % 2, (pass + i + 1) % 2] {
                let started = Instant::now();
                let (hits, count) = corpus.search(q, variant == 1);
                let ms = started.elapsed().as_secs_f64() * 1000.0;
                if pass == 0 {
                    first[variant] += ms;
                } else {
                    samples[variant].push(ms);
                    opened[variant] += count;
                }
                for &(_, tie) in &hits {
                    let id = if field == CHUNKS { !tie } else { tie };
                    assert!(id < n, "foreign owner");
                }
                if field == TEXT {
                    // The accented term is present only on every 997th row.
                    if i == 2 {
                        assert_eq!(hits.len(), n.div_ceil(997).min(corpus.limit));
                    }
                } else {
                    assert_eq!(count, n);
                    let best = if field == CHUNKS { !(2 * i) } else { 2 * i + 1 };
                    assert_eq!(hits.len(), corpus.limit);
                    assert_eq!(hits[0].1, best, "semantic winner without a matching word");
                }
                results[variant] = hits;
            }
            assert_eq!(results[0], results[1], "ordered search results");
        }
    }
    for (i, times) in samples.iter_mut().enumerate() {
        times.sort_by(f64::total_cmp);
        let percentile = |p: usize| times[(p * times.len()).div_ceil(100) - 1];
        writeln!(
            out,
            "{} first_mean_ms={:.2} warm={} p50_ms={:.2} p95_ms={:.2} max_ms={:.2} mean_opened={} ordered_recall=100%",
            ["scan", "keyed"][i],
            first[i] / queries.len() as f64,
            times.len(),
            percentile(50),
            percentile(95),
            percentile(100),
            opened[i] / times.len()
        )?;
    }
    Ok(())
}

fn main() -> io::Result<()> {
    // Public, disposable example key from RSAuth's sealer documentation.
    let config =
        EncryptionConfig::new("AAECAwQFBgcICQoLDA0ODxAREhMUFRYXGBkaGxwdHh8").expect("fixture key");
    let cipher = rsauth::sealer(&config, "copilot-search-fixture");
    for n in [10_000, 100_000] {
        run(&cipher, n, TEXT, 20)?;
        run(&cipher, n, NOTES, 10)?;
        run(&cipher, n, CHUNKS, 40)?;
    }
    Ok(())
}

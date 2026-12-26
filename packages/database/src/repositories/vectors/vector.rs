//! Half-precision payload and cosine distance for one authorized, opened embedding.
//! A missing embedding stays NULL in the repository. Its absence is distinct from
//! a present all-zero vector, which has an undefined distance and sorts last.

use std::cmp::Ordering;

use half::f16;
use half::slice::HalfFloatSliceExt;

// pgvector allows this many dimensions when a model's size is inferred.
const MAX_DIMENSIONS: usize = 16_000;

#[derive(Debug)]
pub(super) struct InvalidVector;

/// The dimension is implied by the authenticated length. Store two little-endian
/// bytes per component, with no machine-specific padding or plaintext metadata.
pub(super) fn encode(vector: &[f32]) -> Result<Vec<u8>, InvalidVector> {
    if !(1..=MAX_DIMENSIONS).contains(&vector.len()) {
        return Err(InvalidVector);
    }
    let mut bytes = Vec::with_capacity(vector.len() * 2);
    for &value in vector {
        let half = f16::from_f32(value);
        if !half.is_finite() {
            return Err(InvalidVector);
        }
        bytes.extend(half.to_le_bytes());
    }
    Ok(bytes)
}

/// Compare the double-precision distances before converting any file hit to a score.
/// PostgreSQL treats all NaNs as equal and greater than each finite number.
#[derive(Clone, Copy, Debug)]
pub(super) struct Distance(f64);

impl Distance {
    pub(super) fn score(self) -> f32 {
        (1.0 - self.0) as f32
    }
}

impl Ord for Distance {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0
            .partial_cmp(&other.0)
            .unwrap_or_else(|| self.0.is_nan().cmp(&other.0.is_nan()))
    }
}

impl PartialOrd for Distance {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Distance {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Distance {}

pub(super) struct VectorQuery {
    values: Vec<f32>,
    squared: f64,
}

impl VectorQuery {
    /// Quantize the query as well as the stored row, just like the halfvec cast.
    pub(super) fn new(query: &[f32]) -> Result<Self, InvalidVector> {
        let values = decode(&encode(query)?)?;
        Ok(Self {
            squared: dot(&values, &values),
            values,
        })
    }

    pub(super) fn distance(&self, bytes: &[u8]) -> Result<Distance, InvalidVector> {
        if bytes.len() != 2 * self.values.len() {
            return Err(InvalidVector);
        }
        let row = decode(bytes)?;
        let cosine = dot(&self.values, &row) / (self.squared * dot(&row, &row)).sqrt();
        Ok(Distance(1.0 - cosine.clamp(-1.0, 1.0)))
    }
}

// Both callers have checked the length against a bounded count of dimensions.
fn decode(bytes: &[u8]) -> Result<Vec<f32>, InvalidVector> {
    let halves: Vec<_> = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(f16::from_le_bytes)
        .collect();
    if halves.iter().any(|value| !value.is_finite()) {
        return Err(InvalidVector);
    }
    let mut values = vec![0.0; halves.len()];
    halves.convert_to_f32_slice(&mut values);
    Ok(values)
}

/// Match the reduction order measured against pgvector 1.0.0 on x86-64 with F16C.
/// Products of two finite binary16 inputs fit exactly in f32. Only the additions
/// round. Accumulate in 16 lanes, including a possible last half block, then
/// reduce in pairs before adding the scalar tail. An f64 sum changes close ties.
fn dot(left: &[f32], right: &[f32]) -> f64 {
    let end = left.len() / 8 * 8;
    let mut lanes = [0.0_f32; 16];
    for (x, y) in left[..end].chunks(16).zip(right[..end].chunks(16)) {
        for ((sum, a), b) in lanes.iter_mut().zip(x).zip(y) {
            *sum += a * b;
        }
    }
    for width in [8, 4, 2, 1] {
        for i in 0..width {
            lanes[i] += lanes[i + width];
        }
    }
    let mut total = lanes[0];
    for (a, b) in left[end..].iter().zip(&right[end..]) {
        total += a * b;
    }
    f64::from(total)
}

#[cfg(test)]
mod tests;

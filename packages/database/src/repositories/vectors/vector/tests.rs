//! Synthetic halfvec results from pgvector 1.0.0 on x86-64 with F16C.
//! Check float8send(embedding <=> query) and float4send((1 - distance)::real)
//! separately. SQL orders by the former and file hits return the latter.

use std::cmp::Reverse;

use crate::repositories::vectors::vector::{Distance, MAX_DIMENSIONS, VectorQuery, encode};

fn distance(query: &VectorQuery, row: &[f32]) -> Distance {
    query.distance(&encode(row).unwrap()).unwrap()
}

#[test]
fn stored_halves_round_to_even_and_preserve_signed_zero() {
    let encoded = encode(&[
        1.0 + 1.0 / 2048.0,
        1.0 + 3.0 / 2048.0,
        65_519.0,
        2.0_f32.powi(-24),
        -2.0_f32.powi(-25),
    ])
    .unwrap();
    assert_eq!(
        encoded,
        [0x00, 0x3c, 0x02, 0x3c, 0xff, 0x7b, 0x01, 0x00, 0x00, 0x80]
    );
}

#[test]
fn malformed_payloads_and_invalid_queries_fail_without_truncating() {
    for value in [
        f32::NAN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        65_520.0,
        -65_520.0,
    ] {
        assert!(encode(&[value]).is_err());
        assert!(VectorQuery::new(&[value]).is_err());
    }
    assert!(encode(&[]).is_err());
    assert!(VectorQuery::new(&vec![1.0; MAX_DIMENSIONS + 1]).is_err());
    let query = VectorQuery::new(&[1.0]).unwrap();
    for invalid in [
        &[][..],
        &[0],
        &[0, 0, 0],
        &[0, 0, 0, 0],
        &[0, 0x7c],
        &[0, 0xfe],
    ] {
        assert!(query.distance(invalid).is_err());
    }
    let largest = vec![1.0; MAX_DIMENSIONS];
    let query = VectorQuery::new(&largest).unwrap();
    assert_eq!(distance(&query, &largest).score(), 1.0);
}

#[test]
fn query_is_quantized_and_file_score_rounding_cannot_collapse_distance_order() {
    let quantized = VectorQuery::new(&[0.2, 0.3]).unwrap();
    let result = distance(&quantized, &[1.0, 0.0]);
    assert_eq!(result.0.to_bits(), 0x3fdc_825a_2a08_1384);
    assert_eq!(result.score().to_bits(), 0x3f0d_f697);
    let query = VectorQuery::new(&[1.0, 0.0]).unwrap();
    let farther = distance(&query, &[265.0, 1.0]);
    let nearer = distance(&query, &[266.0, 1.0]);
    assert_eq!(nearer.score(), farther.score());
    assert!(nearer < farther);
}

#[test]
fn null_is_skipped_and_zero_vectors_sort_last_with_route_specific_ties() {
    let query = VectorQuery::new(&[1.0, 0.0]).unwrap();
    let same = Some([1.0, 0.0]);
    let zero = Some([0.0, 0.0]);
    let rows = [
        (1, 1, 1, same),
        (1, 2, 2, same),
        (2, 1, 3, same),
        (3, 1, 4, zero),
        (3, 2, 5, zero),
        (4, 1, 6, Some([-1.0, 0.0])),
        (4, 2, 7, None),
        (4, 3, 8, Some([0.0, 1.0])),
    ];
    let mut ranked: Vec<_> = rows
        .into_iter()
        .filter_map(|(file, part, id, vector)| Some((distance(&query, &vector?), file, part, id)))
        .collect();
    ranked.sort_unstable_by_key(|&(d, file, part, _)| (d, file, part));
    let ids = |r: &[(Distance, i32, i32, i32)]| r.iter().map(|row| row.3).collect::<Vec<_>>();
    assert_eq!(ids(&ranked), [1, 2, 3, 8, 6, 4, 5]);
    assert_eq!(ranked[4].0.score(), -1.0);
    assert!(ranked[5].0.score().is_nan());
    let zero_query = VectorQuery::new(&[0.0, 0.0]).unwrap();
    assert_eq!(ranked[5].0, distance(&zero_query, &[1.0, 0.0]));
    ranked.sort_unstable_by_key(|&(d, _, _, id)| (d, Reverse(id)));
    assert_eq!(ids(&ranked), [3, 2, 1, 8, 6, 5, 4]);
}

#[test]
fn dense_half_precision_reduction_matches_the_reference_embedding_fixture() {
    // Same deterministic values as scripts/tests/sealed-search.
    let embedding = |mut seed: u32| {
        let cluster = seed % 8;
        (0..1536)
            .map(|i| {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let noise = (seed >> 16) as f32 / 65_536.0 - 0.5;
                noise + if i % 8 == cluster { 0.5 } else { 0.0 }
            })
            .collect::<Vec<_>>()
    };
    let query = VectorQuery::new(&embedding(0)).unwrap();
    let row = encode(&embedding(16)).unwrap();
    assert_eq!(row.len(), 3072);
    let result = query.distance(&row).unwrap();
    assert_eq!(result.0.to_bits(), 0x3fe7_4e0a_3a06_4ca4);
    assert_eq!(result.score().to_bits(), 0x3e8b_1f5c);
}

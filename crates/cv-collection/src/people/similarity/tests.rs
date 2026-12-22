#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use cv_fixtures::faces::{dot, face};

use super::*;
use crate::progress::Progress;

const THRESHOLD: f32 = 0.3;
/// Порядок додавання в ядра інший: пара на самому порозі може розійтися на останній біт.
const ROUNDING: f32 = 1e-5;

type Pairs = BTreeMap<(usize, usize), f32>;

/// П'ятеро людей серед облич, які ні на кого не схожі, щоб пари вище за поріг були.
fn vectors(count: usize, seed: u64) -> Vec<Vector> {
    (0..count as u64)
        .map(|number| {
            let person = if number % 3 == 0 { number } else { number % 5 };
            face(seed * 1_000_000 + person, seed * 1_000_000 + number, 1.0)
        })
        .collect()
}

fn found(vectors: &[Vector], queries: &[u32], targets: &[u32], is_same: bool) -> Pairs {
    Comparison {
        vectors,
        queries,
        targets: &Targets::new(vectors, targets),
        is_same,
        threshold: THRESHOLD,
        cancel: &Cancel::new(),
        progress: Progress::new(&|_| ()).part(0.0, 1.0),
    }
    .run(
        |pairs: &mut Pairs, query, target, similarity| {
            let twice = pairs.insert((query, target), similarity);
            assert_eq!(twice, None, "пара {query}, {target} двічі");
        },
        |mut left, mut right| {
            let count = left.len() + right.len();
            left.append(&mut right);
            assert_eq!(left.len(), count, "та сама пара у двох потоках");
            left
        },
    )
    .unwrap()
}

fn assert_same(found: &Pairs, expected: &Pairs) {
    for (pair, similarity) in expected {
        assert!(
            *similarity < THRESHOLD + ROUNDING || found.contains_key(pair),
            "немає {pair:?}"
        );
    }
    for (pair, similarity) in found {
        assert!(*similarity >= THRESHOLD);
        if *similarity >= THRESHOLD + ROUNDING {
            assert!((similarity - expected[pair]).abs() < ROUNDING, "{pair:?}");
        }
    }
}

fn numbers(range: std::ops::Range<usize>) -> Vec<u32> {
    range.map(|number| u32::try_from(number).unwrap()).collect()
}

#[test]
fn every_similar_pair_is_visited_once() {
    for count in [0, 1, 2, 17, 255, 1037, 4500] {
        let vectors = vectors(count, count as u64);
        let mut expected = Pairs::new();
        for left in 0..count {
            for right in left + 1..count {
                let similarity = dot(&vectors[left], &vectors[right]);
                if similarity >= THRESHOLD {
                    expected.insert((left, right), similarity);
                }
            }
        }
        assert!(count < 255 || expected.len() > count);
        let all = numbers(0..count);
        assert_same(&found(&vectors, &all, &all, true), &expected);
    }
}

#[test]
fn every_similar_pair_of_two_sets_is_visited_once() {
    for (queries, targets) in [(3, 5), (301, 777), (5, 9001), (1030, 2600)] {
        let vectors = vectors(queries + targets, 1);
        let mut expected = Pairs::new();
        for query in 0..queries {
            for target in 0..targets {
                let similarity = dot(&vectors[query], &vectors[queries + target]);
                if similarity >= THRESHOLD {
                    expected.insert((query, target), similarity);
                }
            }
        }
        assert!(!expected.is_empty());
        let (queries, targets) = (numbers(0..queries), numbers(queries..queries + targets));
        assert_same(&found(&vectors, &queries, &targets, false), &expected);
    }
}

#[test]
fn a_processor_without_avx2_gets_the_same_products() {
    let vectors = vectors(20, 7);
    let faces = numbers(4..20);
    let targets = Targets::new(&vectors, &faces);
    let queries = std::array::from_fn(|row| &vectors[row]);
    let (mut fast, mut plain) = ([[0.0; LANES]; ROWS], [[0.0; LANES]; ROWS]);
    assert!(multiply(queries, &targets.panels[0], THRESHOLD, &mut fast));
    assert!(multiply_plainly(
        queries,
        &targets.panels[0],
        THRESHOLD,
        &mut plain
    ));
    for (row, query) in queries.iter().enumerate() {
        for lane in 0..LANES {
            let expected = dot(query, &vectors[4 + lane]);
            assert!((fast[row][lane] - expected).abs() < ROUNDING);
            assert!((plain[row][lane] - expected).abs() < ROUNDING);
            assert!((similarity(query, &vectors[4 + lane]) - expected).abs() < ROUNDING);
        }
    }

    // Нічого не досягло порогу.
    assert!(!multiply(queries, &targets.panels[0], 1.1, &mut fast));
    assert!(!multiply_plainly(
        queries,
        &targets.panels[0],
        1.1,
        &mut plain
    ));
}

#[test]
fn a_cancelled_comparison_stops() {
    let vectors = vectors(100, 1);
    let all = numbers(0..100);
    let cancel = Cancel::new();
    cancel.cancel();
    let result = Comparison {
        vectors: &vectors,
        queries: &all,
        targets: &Targets::new(&vectors, &all),
        is_same: true,
        threshold: THRESHOLD,
        cancel: &cancel,
        progress: Progress::new(&|_| ()).part(0.0, 1.0),
    }
    .run(|(), _, _, _| (), |(), ()| ());
    assert_eq!(result, Err(Cancelled));
}

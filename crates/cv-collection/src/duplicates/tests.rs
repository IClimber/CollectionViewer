#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;

use super::*;

fn options(max_distance: u32, grouping: Grouping) -> Options {
    Options {
        max_distance,
        grouping,
        max_rows: usize::MAX,
    }
}

fn found(hashes: &[u64], options: Options) -> Groups {
    find(hashes, options, &Cancel::new(), &|_| {}).unwrap()
}

/// Пошук із заданою кількістю частин і межею пар.
fn found_with(hashes: &[u64], options: Options, chunks: u32, max_matches: usize) -> Groups {
    let index = HammingIndex::with_chunks(hashes, options.max_distance, chunks);
    let cancel = Cancel::new();
    find_in(&index, hashes.len(), options, max_matches, &cancel, &|_| {}).unwrap()
}

fn is_grouped(groups: &[Vec<u32>], file: u32) -> bool {
    groups.iter().any(|group| group.contains(&file))
}

/// Групи за означенням: для кожного файла по порядку — схожі на нього файли після нього.
fn by_definition(hashes: &[u64], options: Options) -> Groups {
    let mut groups: Vec<Vec<u32>> = Vec::new();
    let mut rows = 0;
    for (leader, hash) in (0..).zip(hashes) {
        if options.grouping == Grouping::Exclusive && is_grouped(&groups, leader) {
            continue;
        }
        let mut similar: Vec<(u32, u32)> = (0..)
            .zip(hashes)
            .skip(leader as usize + 1)
            .map(|(file, other)| ((hash ^ other).count_ones(), file))
            .filter(|&(distance, file)| {
                distance <= options.max_distance
                    && match options.grouping {
                        Grouping::Exclusive => !is_grouped(&groups, file),
                        Grouping::AllPairs => !groups
                            .iter()
                            .any(|group| group.contains(&leader) && group.contains(&file)),
                    }
            })
            .collect();
        if similar.is_empty() {
            continue;
        }
        similar.sort_unstable();
        let mut group = vec![leader];
        group.extend(similar.iter().map(|&(_, file)| file));
        if rows + group.len() > options.max_rows {
            group.truncate(options.max_rows - rows);
            groups.extend((group.len() > 1).then_some(group));
            return Groups {
                groups,
                is_truncated: true,
            };
        }
        rows += group.len();
        groups.push(group);
    }
    Groups {
        groups,
        is_truncated: false,
    }
}

/// Найпростіший генератор випадкових чисел: тести мають щоразу отримувати ті самі.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mixed = (self.0 ^ self.0 >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let mixed = (mixed ^ mixed >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ mixed >> 31
    }

    fn below(&mut self, limit: u64) -> u64 {
        self.next() % limit
    }
}

/// Як справжні: старший біт завжди 1, а серед поодиноких є купки схожих, що відрізняються від
/// спільної середини щонайбільше на `max_flips` бітів.
fn clustered(count: usize, max_flips: u32, seed: u64) -> Vec<u64> {
    let mut random = Random(seed);
    let mut hashes = Vec::new();
    while hashes.len() < count {
        let center = random.next() | 1 << 63;
        let size = if random.below(4) == 0 {
            2 + random.below(10)
        } else {
            1
        };
        for _ in 0..size {
            let flips = random.below(u64::from(max_flips) + 1);
            hashes.push((0..flips).fold(center, |hash, _| hash ^ 1 << random.below(63)));
        }
    }
    hashes.truncate(count);
    // Щоб купки лежали впереміш.
    for last in (1..count).rev() {
        let other = usize::try_from(random.below(last as u64 + 1)).unwrap();
        hashes.swap(last, other);
    }
    hashes
}

/// 0 схожий на 1 і 2, 1 — на 3, а 3 на 0 — ні.
const EXAMPLE: [u64; 4] = [0, 0b0011, 0b1100_0000_0000, 0b11_1111];

#[test]
fn an_exclusive_group_takes_files_similar_to_its_first_one() {
    let found = found(&EXAMPLE, options(4, Grouping::Exclusive));
    assert_eq!(found.groups, [[0, 1, 2]]);
    assert!(!found.is_truncated);
}

#[test]
fn all_pairs_add_a_group_for_a_pair_not_yet_shown_together() {
    let found = found(&EXAMPLE, options(4, Grouping::AllPairs));
    assert_eq!(found.groups, [vec![0, 1, 2], vec![1, 3]]);
}

#[test]
fn the_most_similar_go_first_and_equally_similar_keep_their_order() {
    let hashes = [0, 0b111, 0b1, 0b11, 0b100];
    let found = found(&hashes, options(3, Grouping::Exclusive));
    assert_eq!(found.groups, [[0, 2, 4, 3, 1]]);
}

#[test]
fn files_unlike_each_other_make_no_groups() {
    for hashes in [&[0, u64::MAX, 0x0F0F_0F0F_0F0F_0F0F][..], &[]] {
        for grouping in [Grouping::Exclusive, Grouping::AllPairs] {
            assert_eq!(found(hashes, options(10, grouping)).groups.len(), 0);
        }
    }
}

#[test]
fn identical_files_make_one_group() {
    let hashes = [0x8123_4567_89AB_CDEF; 50];
    let all: Vec<u32> = (0..50).collect();
    for options in [
        options(0, Grouping::Exclusive),
        options(3, Grouping::AllPairs),
    ] {
        assert_eq!(found(&hashes, options).groups, [&all[..]]);
    }
}

#[test]
fn any_number_of_chunks_gives_the_groups_of_the_definition() {
    for grouping in [Grouping::Exclusive, Grouping::AllPairs] {
        for max_distance in [0, 1, 2, 3, 5, 8, 12, 16, 32] {
            let hashes = clustered(600, max_distance + 2, u64::from(max_distance));
            let options = options(max_distance, grouping);
            let expected = by_definition(&hashes, options);
            assert!(expected.groups.len() > 1);

            // Менше частин — більші пороги: перебирати довелося б забагато близьких ключів.
            let fewest = (max_distance + 4) / 4;
            let most = (max_distance + 1).min(16);
            for chunks in BTreeSet::from([0, fewest, fewest.midpoint(most), most]) {
                let found = found_with(&hashes, options, chunks, MAX_MATCHES);
                assert_eq!(found, expected, "{options:?}, частин {chunks}");
            }
        }
    }
}

#[test]
fn the_chosen_number_of_chunks_gives_the_groups_of_the_definition() {
    for grouping in [Grouping::Exclusive, Grouping::AllPairs] {
        for max_distance in [4, 10] {
            let hashes = clustered(3000, max_distance + 2, 100 + u64::from(max_distance));
            let options = options(max_distance, grouping);
            assert_eq!(found(&hashes, options), by_definition(&hashes, options));
        }
    }
}

#[test]
fn a_block_with_too_many_pairs_is_divided() {
    let hashes = clustered(1500, 8, 7);
    for grouping in [Grouping::Exclusive, Grouping::AllPairs] {
        let options = options(6, grouping);
        let expected = by_definition(&hashes, options);
        assert_eq!(found_with(&hashes, options, 3, 5), expected);
    }
}

#[test]
fn the_search_stops_at_the_limit_of_files() {
    let hashes = clustered(1500, 6, 13);
    for grouping in [Grouping::Exclusive, Grouping::AllPairs] {
        for max_rows in [0, 1, 7, 40] {
            let options = Options {
                max_rows,
                ..options(4, grouping)
            };
            let found = found(&hashes, options);
            assert!(found.is_truncated);
            assert!(found.groups.concat().len() <= max_rows);
            assert_eq!(found, by_definition(&hashes, options));
        }
    }

    let exactly = Options {
        max_rows: 3,
        ..options(4, Grouping::Exclusive)
    };
    assert!(!found(&EXAMPLE, exactly).is_truncated);
}

#[test]
fn the_search_stops_when_asked() {
    let cancel = Cancel::new();
    cancel.cancel();
    let hashes = clustered(100, 3, 1);
    let found = find(&hashes, options(3, Grouping::Exclusive), &cancel, &|_| {});
    assert_eq!(found, Err(Cancelled));

    // І посеред роботи.
    let cancel = Cancel::new();
    let hashes = clustered(3000, 3, 1);
    let stop = |_| cancel.cancel();
    let found = find(&hashes, options(3, Grouping::Exclusive), &cancel, &stop);
    assert_eq!(found, Err(Cancelled));
}

#[test]
fn progress_only_grows_and_reaches_the_end() {
    let reports = Mutex::new(Vec::new());
    let hashes = clustered(3000, 4, 2);
    let options = options(3, Grouping::Exclusive);
    find(&hashes, options, &Cancel::new(), &|done| {
        lock(&reports).push(done);
    })
    .unwrap();

    let reports = reports.into_inner().unwrap();
    assert!(reports.is_sorted());
    assert_eq!(reports.last(), Some(&1.0));
}

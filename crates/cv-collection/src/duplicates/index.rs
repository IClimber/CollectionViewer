//! Пошук хешів, що відрізняються від заданого не більше ніж на поріг бітів.
//!
//! Біти, якими хеші взагалі відрізняються, діляться на кілька частин, а поріг — між ними. У
//! двох близьких хешів хоч одна частина відрізняється не більше ніж на свою частку порогу, тож
//! досить переглянути хеші, у яких ця частина така сама або близька (multi-index hashing).
//! Скільки частин, вирішує оцінка вартості; малий ряд і великий поріг дешевше перебрати
//! цілком.

use std::ops::Range;
use std::sync::atomic::{AtomicUsize, Ordering};

use cv_core::cancel::{Cancel, Cancelled};
use rayon::prelude::*;

use super::close::next_close;
use super::index_of;

/// Скільки бітів щонайбільше має частина, для якої початки кошиків лежать таблицею (64 МБ).
/// Ширша шукає свій кошик серед ключів, які справді є.
const MAX_TABLE_BITS: u32 = 24;
const MAX_CHUNKS: u32 = 16;
/// Більше кошиків на один хеш переглядати немає сенсу.
const MAX_PROBES: f64 = 1_048_576.0;

/// Хеші, розкладені так, щоб швидко знаходити близькі.
#[derive(Debug)]
pub(super) struct HammingIndex<'a> {
    hashes: &'a [u64],
    max_distance: u32,
    /// Порожні — перебір.
    chunks: Vec<Chunk>,
}

/// Хеш, близький до `leader`. Порядок пар: за хешем, далі найближчі першими.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Match {
    pub(super) leader: u32,
    pub(super) distance: u32,
    pub(super) index: u32,
}

/// Чому пошук не дав усіх пар.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stop {
    /// Пар більше, ніж дозволено.
    TooMany,
    Cancelled,
}

impl From<Cancelled> for Stop {
    fn from(_: Cancelled) -> Self {
        Self::Cancelled
    }
}

/// Чого шукати й коли зупинитися.
pub(super) struct Request<'a> {
    /// Номери хешів, для яких шукаються близькі.
    pub(super) leaders: &'a [u32],
    /// Скільки пар щонайбільше.
    pub(super) max_matches: usize,
    pub(super) cancel: &'a Cancel,
    /// Дізнається частку зробленого.
    pub(super) progress: &'a (dyn Fn(f64) + Sync),
}

impl<'a> HammingIndex<'a> {
    pub(super) fn new(hashes: &'a [u64], max_distance: u32) -> Self {
        let bits = varying_bits(hashes).count_ones();
        let count = choose_chunk_count(hashes.len(), max_distance, bits);
        Self::with_chunks(hashes, max_distance, count)
    }

    /// `count` — на скільки частин ділити біти, щонайбільше `max_distance + 1`; 0 — перебір.
    pub(super) fn with_chunks(hashes: &'a [u64], max_distance: u32, count: u32) -> Self {
        let mut bits = varying_bits(hashes);
        if bits.count_ones() < count {
            bits = u64::MAX;
        }
        // Частини незалежні: кожна будується у своєму потоці.
        let chunks = split_bits(bits, count)
            .into_par_iter()
            .zip(0..count)
            .map(|(mask, chunk)| Chunk::new(hashes, mask, threshold(max_distance, count, chunk)))
            .collect();
        Self {
            hashes,
            max_distance,
            chunks,
        }
    }

    /// Для кожного з `request.leaders` — усі близькі хеші після нього, які пропускає
    /// `can_join`, кожен один раз і в порядку [`Match`].
    pub(super) fn search(
        &self,
        request: &Request<'_>,
        can_join: impl Fn(u32, u32) -> bool + Sync,
    ) -> Result<Vec<Match>, Stop> {
        let search = Search {
            index: self,
            request,
            can_join,
            count: AtomicUsize::new(0),
        };
        let mut matches = if self.chunks.is_empty() {
            search.scan_all()?
        } else {
            let mut matches = Vec::new();
            for chunk in 0..self.chunks.len() {
                matches.append(&mut search.scan_chunk(chunk)?);
            }
            matches
        };
        matches.par_sort_unstable();
        Ok(matches)
    }

    /// Чи пару, що відрізняється цими бітами, вже знайшла одна з попередніх частин.
    fn is_found_before(&self, chunk: usize, difference: u64) -> bool {
        self.chunks[..chunk]
            .iter()
            .any(|earlier| (difference & earlier.mask).count_ones() <= earlier.threshold)
    }
}

struct Search<'a, F> {
    index: &'a HammingIndex<'a>,
    request: &'a Request<'a>,
    can_join: F,
    /// Скільки пар знайшли всі потоки разом.
    count: AtomicUsize,
}

impl<F: Fn(u32, u32) -> bool + Sync> Search<'_, F> {
    /// Кожен хеш порівнюється з усіма після нього.
    fn scan_all(&self) -> Result<Vec<Match>, Stop> {
        let leaders = self.request.leaders;
        self.in_parallel(leaders.len(), 0, |item, matches| {
            let leader = leaders[item];
            let hash = self.index.hashes[leader as usize];
            let after = leader as usize + 1;
            each_close(
                &self.index.hashes[after..],
                hash,
                self.index.max_distance,
                |at| {
                    let index = index_of(after + at);
                    if (self.can_join)(leader, index) {
                        matches.push(self.pair(leader, index));
                    }
                },
            );
        })
    }

    /// Хеші, в яких частина `chunk` однакова, переглядають її кошики разом: кошик читається з
    /// пам'яті раз на всіх.
    fn scan_chunk(&self, number: usize) -> Result<Vec<Match>, Stop> {
        let chunk = &self.index.chunks[number];
        let mut leaders: Vec<(u64, u32)> = self
            .request
            .leaders
            .par_iter()
            .map(|&leader| (chunk.key(self.index.hashes[leader as usize]), leader))
            .collect();
        leaders.par_sort_unstable();
        let runs: Vec<&[(u64, u32)]> = leaders.chunk_by(|a, b| a.0 == b.0).collect();

        self.in_parallel(runs.len(), number, |item, matches| {
            let run = runs[item];
            let queries: Vec<u64> = run
                .iter()
                .map(|&(_, leader)| self.index.hashes[leader as usize])
                .collect();
            for probe in &chunk.probes {
                let bucket = chunk.bucket(run[0].0 ^ probe);
                let hashes = &chunk.hashes[bucket.clone()];
                // Усередині — довший із двох рядів: він переглядається по вісім.
                if hashes.len() >= queries.len() {
                    for (&(_, leader), &hash) in run.iter().zip(&queries) {
                        each_close(hashes, hash, self.index.max_distance, |at| {
                            self.add(number, leader, bucket.start + at, matches);
                        });
                    }
                } else {
                    for (at, &hash) in hashes.iter().enumerate() {
                        each_close(&queries, hash, self.index.max_distance, |query| {
                            self.add(number, run[query].1, bucket.start + at, matches);
                        });
                    }
                }
            }
        })
    }

    fn add(&self, number: usize, leader: u32, position: usize, matches: &mut Vec<Match>) {
        let chunk = &self.index.chunks[number];
        let index = chunk.indices[position];
        if index <= leader {
            return;
        }
        let difference = self.index.hashes[leader as usize] ^ chunk.hashes[position];
        if !self.index.is_found_before(number, difference) && (self.can_join)(leader, index) {
            matches.push(self.pair(leader, index));
        }
    }

    fn pair(&self, leader: u32, index: u32) -> Match {
        let difference = self.index.hashes[leader as usize] ^ self.index.hashes[index as usize];
        Match {
            leader,
            distance: difference.count_ones(),
            index,
        }
    }

    /// Виконує `scan` для кожного з `items` на всіх ядрах і збирає знайдене.
    fn in_parallel(
        &self,
        items: usize,
        chunk: usize,
        scan: impl Fn(usize, &mut Vec<Match>) + Sync,
    ) -> Result<Vec<Match>, Stop> {
        let done = AtomicUsize::new(0);
        let found: Vec<Vec<Match>> = (0..items)
            .into_par_iter()
            .try_fold(Vec::new, |mut matches, item| {
                self.request.cancel.check()?;
                let before = matches.len();
                scan(item, &mut matches);
                let added = matches.len() - before;
                if self.count.fetch_add(added, Ordering::Relaxed) + added > self.request.max_matches
                {
                    return Err(Stop::TooMany);
                }
                self.report(done.fetch_add(1, Ordering::Relaxed) + 1, items, chunk);
                Ok(matches)
            })
            .collect::<Result<_, _>>()?;
        Ok(found.concat())
    }

    /// Приблизно щовідсотка.
    #[allow(clippy::cast_precision_loss)]
    fn report(&self, done: usize, items: usize, chunk: usize) {
        if done == items || done.is_multiple_of((items / 100).max(1)) {
            let chunks = self.index.chunks.len().max(1) as f64;
            (self.request.progress)((chunk as f64 + done as f64 / items as f64) / chunks);
        }
    }
}

/// Кличе `found` для кожної позиції з хешем, близьким до `hash`.
fn each_close(hashes: &[u64], hash: u64, max_distance: u32, mut found: impl FnMut(usize)) {
    let mut from = 0;
    while let Some(at) = next_close(hashes, from, hash, max_distance) {
        found(at);
        from = at + 1;
    }
}

/// Частина бітів: хеші, розкладені по кошиках із однаковою частиною — ключем.
#[derive(Debug)]
struct Chunk {
    mask: u64,
    threshold: u32,
    runs: Vec<Run>,
    /// Чим ключ може відрізнятися від близького.
    probes: Vec<u64>,
    /// Номери хешів, кошик за кошиком.
    indices: Vec<u32>,
    /// Самі хеші в тому ж порядку: кошик читається підряд.
    hashes: Vec<u64>,
    buckets: Buckets,
}

/// Де в [`Chunk::indices`] лежить кошик.
#[derive(Debug)]
enum Buckets {
    /// Кошик `key` — від `starts[key]` до `starts[key + 1]`.
    Table(Vec<u32>),
    /// Лише ключі, які є; кошик `keys[i]` — від `starts[i]` до `starts[i + 1]`.
    Sorted { keys: Vec<u64>, starts: Vec<u32> },
}

/// Суцільна ділянка бітів частини; у ключі вони йдуть, починаючи з `offset`.
#[derive(Debug, Clone, Copy)]
struct Run {
    shift: u32,
    mask: u64,
    offset: u32,
}

impl Chunk {
    fn new(hashes: &[u64], mask: u64, threshold: u32) -> Self {
        let width = mask.count_ones();
        let mut probes = Vec::new();
        add_probes(&mut probes, 0, 0..width, threshold);

        let runs = runs_of(mask);
        let keys: Vec<u64> = hashes.iter().map(|&hash| key_of(&runs, hash)).collect();
        let (indices, buckets) = if width <= MAX_TABLE_BITS {
            in_table(&keys, width)
        } else {
            sorted(&keys)
        };
        Self {
            mask,
            threshold,
            hashes: indices
                .iter()
                .map(|&index| hashes[index as usize])
                .collect(),
            runs,
            probes,
            indices,
            buckets,
        }
    }

    fn key(&self, hash: u64) -> u64 {
        key_of(&self.runs, hash)
    }

    fn bucket(&self, key: u64) -> Range<usize> {
        let (starts, at) = match &self.buckets {
            Buckets::Table(starts) => (starts, as_position(key)),
            Buckets::Sorted { keys, starts } => match keys.binary_search(&key) {
                Ok(at) => (starts, at),
                Err(_) => return 0..0,
            },
        };
        starts[at] as usize..starts[at + 1] as usize
    }
}

fn key_of(runs: &[Run], hash: u64) -> u64 {
    runs.iter().fold(0, |key, run| {
        key | ((hash >> run.shift) & run.mask) << run.offset
    })
}

/// Номери хешів за ключами, розкладені сортуванням підрахунком.
fn in_table(keys: &[u64], width: u32) -> (Vec<u32>, Buckets) {
    // Поки що `starts[key + 1]` — скільки хешів у кошику `key`.
    let mut starts = vec![0; (1 << width) + 1];
    for &key in keys {
        starts[as_position(key) + 1] += 1;
    }
    let mut sum = 0;
    for start in &mut starts {
        sum += *start;
        *start = sum;
    }

    let mut indices = vec![0; keys.len()];
    for (index, &key) in keys.iter().enumerate() {
        let start = &mut starts[as_position(key)];
        indices[*start as usize] = index_of(index);
        *start += 1;
    }
    // Тепер `starts[key]` — кінець кошика, тобто початок наступного.
    starts.rotate_right(1);
    starts[0] = 0;
    (indices, Buckets::Table(starts))
}

/// Номери хешів за ключами, коли ключі заширокі для таблиці.
fn sorted(keys: &[u64]) -> (Vec<u32>, Buckets) {
    let mut indices: Vec<u32> = (0..index_of(keys.len())).collect();
    indices.par_sort_unstable_by_key(|&index| (keys[index as usize], index));

    let (mut present, mut starts) = (Vec::new(), vec![0]);
    for bucket in indices.chunk_by(|&a, &b| keys[a as usize] == keys[b as usize]) {
        present.push(keys[bucket[0] as usize]);
        starts.push(starts[starts.len() - 1] + index_of(bucket.len()));
    }
    let buckets = Buckets::Sorted {
        keys: present,
        starts,
    };
    (indices, buckets)
}

/// Ключ, за яким кошик береться з таблиці, має щонайбільше [`MAX_TABLE_BITS`] бітів.
#[allow(clippy::cast_possible_truncation)]
fn as_position(key: u64) -> usize {
    key as usize
}

fn runs_of(mut mask: u64) -> Vec<Run> {
    let mut runs = Vec::new();
    let mut offset = 0;
    while mask != 0 {
        let shift = mask.trailing_zeros();
        let length = (mask >> shift).trailing_ones();
        let run = Run {
            shift,
            mask: u64::MAX >> (64 - length),
            offset,
        };
        offset += length;
        mask &= !(run.mask << shift);
        runs.push(run);
    }
    runs
}

/// `mask` і він же з кожним набором щонайбільше `left` бітів із `bits`.
fn add_probes(probes: &mut Vec<u64>, mask: u64, bits: Range<u32>, left: u32) {
    probes.push(mask);
    if left > 0 {
        for bit in bits.clone() {
            add_probes(probes, mask | 1 << bit, bit + 1..bits.end, left - 1);
        }
    }
}

/// Біти, якими хеші відрізняються: решта на відстань не впливає.
fn varying_bits(hashes: &[u64]) -> u64 {
    let any = hashes.iter().fold(0, |any, hash| any | hash);
    let all = hashes.iter().fold(u64::MAX, |all, hash| all & hash);
    any & !all
}

/// Біти `bits` від старшого, поділені на `count` майже рівних частин.
fn split_bits(bits: u64, count: u32) -> Vec<u64> {
    let mut left = bits;
    (0..count)
        .map(|chunk| {
            let mut mask = 0;
            for _ in 0..share(bits.count_ones(), count, chunk) {
                let highest = 1 << left.ilog2();
                mask |= highest;
                left &= !highest;
            }
            mask
        })
        .collect()
}

/// На скільки бітів щонайбільше може відрізнятися частина, щоб пара вважалася знайденою нею.
fn threshold(max_distance: u32, count: u32, chunk: u32) -> u32 {
    share(max_distance + 1 - count, count, chunk)
}

/// Скільки з `total` дістається частині: порівну, а зайве — першим.
fn share(total: u32, count: u32, chunk: u32) -> u32 {
    total / count + u32::from(chunk < total % count)
}

/// Найдешевша за оцінкою кількість частин; 0 — перебір.
///
/// Оцінка — у порівняннях двох хешів. Кожен хеш переглядає всі кошики на відстані порогу
/// частини: за сам кошик платить пам'ять, а порівнюється половина його вмісту — лише хеші після
/// цього. Вміст кошика — як у рівномірно розкиданих хешів.
#[allow(clippy::cast_precision_loss)]
fn choose_chunk_count(count: usize, max_distance: u32, bits: u32) -> u32 {
    let bits = if bits == 0 { u64::BITS } else { bits };
    let total = count as f64;
    let mut best = (0, 0.5 * total * total);
    for chunks in 1..=(max_distance + 1).min(bits).min(MAX_CHUNKS) {
        let cost = (0..chunks).try_fold(4.0 * total * f64::from(chunks), |cost, chunk| {
            let width = share(bits, chunks, chunk);
            let probes = volume(width, threshold(max_distance, chunks, chunk));
            let (probe, build) = match width {
                0..=16 => (2.0, f64::from(width).exp2()),
                17..=MAX_TABLE_BITS => (8.0, f64::from(width).exp2()),
                _ => (4.0 * total.log2(), total * total.log2()),
            };
            let compared = 0.5 * total / f64::from(width).exp2();
            (probes <= MAX_PROBES).then_some(cost + build + total * probes * (probe + compared))
        });
        if let Some(cost) = cost
            && cost < best.1
        {
            best = (chunks, cost);
        }
    }
    best.0
}

/// Скільки ключів завширшки `width` лежить на відстані не більше `threshold` від заданого.
fn volume(width: u32, threshold: u32) -> f64 {
    let mut combinations = 1.0;
    let mut volume = 1.0;
    for ones in 1..=threshold.min(width) {
        combinations *= f64::from(width - ones + 1) / f64::from(ones);
        volume += combinations;
    }
    volume
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparing_everything_is_chosen_only_when_it_is_cheaper() {
        assert_eq!(choose_chunk_count(0, 10, 0), 0);
        assert_eq!(choose_chunk_count(50, 10, 63), 0);
        assert_eq!(choose_chunk_count(100_000, 32, 63), 0);
        assert_eq!(choose_chunk_count(1_000_000, 0, 63), 1);
        assert!((1..=11).contains(&choose_chunk_count(10_000_000, 10, 63)));
    }

    #[test]
    fn bits_are_divided_without_gaps_or_overlaps() {
        for count in 1..=16 {
            let masks = split_bits(u64::MAX >> 1, count);
            assert_eq!(masks.iter().fold(0, |all, mask| all | mask), u64::MAX >> 1);
            assert_eq!(masks.iter().map(|mask| mask.count_ones()).sum::<u32>(), 63);
        }
    }
}

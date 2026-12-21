//! Пошук близького хеша в ряду: з AVX2 перевіряється по вісім хешів за раз.

#![allow(unsafe_code)]

/// Перша від `from` позиція, де хеш відрізняється від `hash` не більше ніж на `max_distance`
/// бітів.
pub(super) fn next_close(
    hashes: &[u64],
    from: usize,
    hash: u64,
    max_distance: u32,
) -> Option<usize> {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("popcnt") {
        // SAFETY: процесор має обидва набори інструкцій, які потрібні функції.
        return unsafe { with_avx2(hashes, from, hash, max_distance) };
    }
    one_by_one(hashes, from, hash, max_distance)
}

/// Вбудовується завжди, щоб узяти набір інструкцій того, хто викликав: без `popcnt` кожне
/// порівняння — десяток дій.
#[allow(clippy::inline_always)]
#[inline(always)]
fn one_by_one(hashes: &[u64], from: usize, hash: u64, max_distance: u32) -> Option<usize> {
    hashes[from..]
        .iter()
        .position(|other| (other ^ hash).count_ones() <= max_distance)
        .map(|offset| from + offset)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,popcnt")]
fn with_avx2(hashes: &[u64], from: usize, hash: u64, max_distance: u32) -> Option<usize> {
    use std::arch::x86_64::{
        _mm256_castsi256_pd, _mm256_cmpgt_epi64, _mm256_loadu_si256, _mm256_movemask_pd,
        _mm256_set1_epi64x, _mm256_xor_si256,
    };

    let query = _mm256_set1_epi64x(hash.cast_signed());
    let limit = _mm256_set1_epi64x(i64::from(max_distance) + 1);
    let (eights, _) = hashes[from..].as_chunks::<8>();
    for (index, eight) in eights.iter().enumerate() {
        let (fours, _) = eight.as_chunks::<4>();
        let mut close = 0;
        for (half, four) in fours.iter().enumerate() {
            // SAFETY: у `four` рівно чотири числа, а вирівнювання ця інструкція не потребує.
            let values = unsafe { _mm256_loadu_si256(four.as_ptr().cast()) };
            let distances = ones(_mm256_xor_si256(values, query));
            let mask =
                _mm256_movemask_pd(_mm256_castsi256_pd(_mm256_cmpgt_epi64(limit, distances)));
            close |= mask << (4 * half);
        }
        if close != 0 {
            return Some(from + 8 * index + close.trailing_zeros() as usize);
        }
    }
    one_by_one(hashes, from + 8 * eights.len(), hash, max_distance)
}

/// Скільки одиниць у кожному з чотирьох чисел: півбайти рахуються за таблицею, байти
/// додаються.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
#[inline]
fn ones(values: std::arch::x86_64::__m256i) -> std::arch::x86_64::__m256i {
    use std::arch::x86_64::{
        _mm256_add_epi8, _mm256_and_si256, _mm256_sad_epu8, _mm256_set1_epi8, _mm256_setr_epi8,
        _mm256_setzero_si256, _mm256_shuffle_epi8, _mm256_srli_epi16,
    };

    let table = _mm256_setr_epi8(
        0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3, 3, 4, //
        0, 1, 1, 2, 1, 2, 2, 3, 1, 2, 2, 3, 2, 3, 3, 4,
    );
    let half = _mm256_set1_epi8(0x0F);
    let low = _mm256_shuffle_epi8(table, _mm256_and_si256(values, half));
    let high = _mm256_shuffle_epi8(
        table,
        _mm256_and_si256(_mm256_srli_epi16::<4>(values), half),
    );
    _mm256_sad_epu8(_mm256_add_epi8(low, high), _mm256_setzero_si256())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_close_hash_is_found_at_every_position() {
        for search in [next_close, one_by_one] {
            for position in 0..37 {
                let mut hashes = [u64::MAX; 37];
                hashes[position] = 0b101;
                for from in 0..=position {
                    assert_eq!(search(&hashes, from, 0, 2), Some(position));
                }
                assert_eq!(search(&hashes, position + 1, 0, 2), None);

                // На біт далі від межі — вже не близький.
                hashes[position] = 0b111;
                assert_eq!(search(&hashes, 0, 0, 2), None);
            }
        }
    }
}

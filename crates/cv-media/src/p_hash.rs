//! Перцептивний хеш: у схожих зображень він відрізняється на мало бітів.
//!
//! Зображення, зменшене до 32×32 у відтінках сірого, → 64 найнижчі частоти косинусного
//! перетворення → біт 1 там, де частота сильніша за їхню медіану. Хеші лежать у колекціях, тож
//! порядок обчислень тут — частина формату.

use crate::cosines::COSINES;

/// Сторона семплу.
pub(crate) const SIDE: usize = 32;
/// Скільки нижніх частот іде в хеш за кожним напрямком.
pub(crate) const LOW: usize = 8;
/// Частота, що дорівнює медіані, як-от в однотонного зображення, дає 0, хоч би як лягла
/// похибка округлення.
const MEDIAN_TOLERANCE: f64 = 1e-6;

/// Семпл зображення: яскравість 32×32 точок, рядок за рядком.
pub type Sample = [u8; SIDE * SIDE];

/// Хеш семплу. Біти йдуть від старшого: він — частота (0, 0), тобто сума яскравості.
#[must_use]
pub fn compute(sample: &Sample) -> i64 {
    let (lines, _) = sample.as_chunks::<SIDE>();
    // Спершу кожен рядок, тоді кожен стовпець того, що вийшло.
    let mut rows = [[0.0; LOW]; SIDE];
    for (row, line) in rows.iter_mut().zip(lines) {
        for (sum, cosines) in row.iter_mut().zip(&COSINES) {
            for (&gray, cosine) in line.iter().zip(cosines) {
                *sum += f64::from(gray) * cosine;
            }
        }
    }
    let mut frequencies = [0.0; LOW * LOW];
    for (index, sum) in frequencies.iter_mut().enumerate() {
        for (row, cosine) in rows.iter().zip(&COSINES[index / LOW]) {
            *sum += row[index % LOW] * cosine;
        }
    }

    let mut sorted = frequencies;
    sorted.sort_unstable_by(f64::total_cmp);
    let median = f64::midpoint(sorted[LOW * LOW / 2 - 1], sorted[LOW * LOW / 2]);
    frequencies.iter().fold(0, |hash, frequency| {
        hash << 1 | i64::from(frequency - median > MEDIAN_TOLERANCE)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Яскравість у точці (x, y), як її дає `pixel`.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn hash_of(mut pixel: impl FnMut(i32, i32) -> f64) -> i64 {
        let mut sample = [0; SIDE * SIDE];
        for (y, line) in (0..).zip(sample.chunks_mut(SIDE)) {
            for (x, gray) in (0..).zip(line) {
                *gray = pixel(x, y).round() as u8;
            }
        }
        compute(&sample)
    }

    /// Тло з градієнтом і предмети з різкими краями, як на справжніх знімках.
    fn scene(x: i32, y: i32) -> f64 {
        if y > 27 {
            f64::from(30 + 2 * x)
        } else if x > 18 && x < 29 && y > 14 {
            90.0
        } else if (x - 10).pow(2) + (y - 9).pow(2) < 36 {
            220.0
        } else {
            f64::from(40 + 4 * y + 2 * x)
        }
    }

    fn other_scene(x: i32, y: i32) -> f64 {
        if (x - 24).pow(2) + (y - 20).pow(2) < 25 {
            250.0
        } else if x > 4 && x < 14 && y > 4 && y < 28 {
            50.0
        } else {
            f64::from(200 - 5 * y)
        }
    }

    fn distance(a: i64, b: i64) -> u32 {
        (a ^ b).count_ones()
    }

    #[test]
    fn the_first_bit_is_always_set() {
        assert!(hash_of(scene) < 0);
        assert!(hash_of(other_scene) < 0);
    }

    #[test]
    fn brightness_and_noise_change_few_bits() {
        let original = hash_of(scene);
        let brighter = hash_of(|x, y| scene(x, y) * 0.9 + 20.0);
        let noisy = hash_of(|x, y| scene(x, y) + f64::from((x * 7 + y * 13) % 17 - 8));

        assert!(distance(original, brighter) <= 2);
        assert!(distance(original, noisy) <= 6);
    }

    #[test]
    fn different_images_are_far_apart() {
        let original = hash_of(scene);

        assert!(distance(original, hash_of(other_scene)) > 16);
        assert!(distance(original, hash_of(|x, y| 255.0 - scene(x, y))) > 32);
    }

    #[test]
    fn a_plain_image_has_only_the_first_bit() {
        assert_eq!(hash_of(|_, _| 128.0), i64::MIN);
    }
}

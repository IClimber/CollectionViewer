//! Перебір пар схожих облич.
//!
//! Схожість двох облич — скалярний добуток їхніх векторів. Обличчя переставлені панелями: в
//! панелі поруч стоять значення одного виміру, тож чотири обличчя множаться на шістнадцять
//! відразу, а добутки весь час лишаються в регістрах.

#![allow(unsafe_code)]

use std::sync::atomic::{AtomicUsize, Ordering};

use cv_core::cancel::{Cancel, Cancelled};
use cv_media::faces::{VECTOR_LENGTH, Vector};
use rayon::prelude::*;

use crate::progress::Part;

/// Скільки облич у панелі.
const LANES: usize = 16;
/// Скільки облич множиться на панель за раз.
const ROWS: usize = 4;
/// Стільки панелей лишається в кеші ядра, поки їх проходять усі обличчя завдання.
const PANELS_PER_TILE: usize = 16;
const TILES_PER_TASK: usize = 16;
const PANELS_PER_TASK: usize = PANELS_PER_TILE * TILES_PER_TASK;
const ROWS_PER_TASK: usize = 512;

type Panel = [[f32; LANES]; VECTOR_LENGTH];
/// Схожість кожного з чотирьох облич із кожним обличчям панелі.
type Products = [[f32; LANES]; ROWS];

/// Обличчя, з якими порівнюють, переставлені панелями.
pub(super) struct Targets<'a> {
    panels: Vec<Panel>,
    /// Їхні номери, за місцем серед панелей.
    pub(super) faces: &'a [u32],
}

impl<'a> Targets<'a> {
    /// Обличчя з номерами `faces` у ряду `vectors`.
    pub(super) fn new(vectors: &[Vector], faces: &'a [u32]) -> Self {
        let panels = faces
            .par_chunks(LANES)
            .map(|chunk| {
                let mut panel = [[0.0; LANES]; VECTOR_LENGTH];
                for (lane, &face) in chunk.iter().enumerate() {
                    for (lanes, value) in panel.iter_mut().zip(vectors[face as usize]) {
                        lanes[lane] = value;
                    }
                }
                panel
            })
            .collect();
        Self { panels, faces }
    }
}

/// Наскільки схожі двоє облич: від -1 до 1.
pub(crate) fn similarity(left: &Vector, right: &Vector) -> f32 {
    let (left, _) = left.as_chunks::<8>();
    let (right, _) = right.as_chunks::<8>();
    // Вісім окремих сум компілятор рахує разом, а одну мусив би складати по порядку.
    let mut sums = [0.0; 8];
    for (left, right) in left.iter().zip(right) {
        for (sum, (left, right)) in sums.iter_mut().zip(left.iter().zip(right)) {
            *sum += left * right;
        }
    }
    sums.iter().sum()
}

/// Додає `vector` до суми.
pub(super) fn add(sum: &mut Vector, vector: &Vector) {
    for (sum, value) in sum.iter_mut().zip(vector) {
        *sum += value;
    }
}

/// Той самий напрямок, але довжиною 1.
pub(super) fn normalize(vector: &mut Vector) {
    let length = similarity(vector, vector).sqrt();
    if length > 0.0 {
        for value in vector {
            *value /= length;
        }
    }
}

/// Кого з ким порівняти.
pub(super) struct Comparison<'a> {
    pub(super) vectors: &'a [Vector],
    /// Номери облич у ряду `vectors`.
    pub(super) queries: &'a [u32],
    pub(super) targets: &'a Targets<'a>,
    /// `targets` — це ті самі обличчя, що й `queries`: тоді кожна пара перебирається один раз,
    /// а саме з собою обличчя не порівнюється.
    pub(super) is_same: bool,
    /// Найменша схожість; більша за нуль.
    pub(super) threshold: f32,
    pub(super) cancel: &'a Cancel,
    pub(super) progress: Part<'a>,
}

impl Comparison<'_> {
    /// Кличе `visit` для кожної пари схожих: місце в `queries`, місце серед `targets`, схожість.
    /// Кожен потік складає знайдене у своє значення, а `merge` зводить їх докупи.
    pub(super) fn run<T>(
        &self,
        visit: impl Fn(&mut T, usize, usize, f32) + Sync,
        merge: impl Fn(T, T) -> T + Sync + Send,
    ) -> Result<T, Cancelled>
    where
        T: Default + Send,
    {
        let tasks: Vec<(usize, usize)> = (0..self.queries.len())
            .step_by(ROWS_PER_TASK)
            .flat_map(|row| {
                (0..self.targets.panels.len())
                    .step_by(PANELS_PER_TASK)
                    .map(move |panel| (row, panel))
            })
            .filter(|&(row, panel)| (panel + PANELS_PER_TASK) * LANES > self.first_target(row))
            .collect();
        let done = AtomicUsize::new(0);
        tasks
            .par_iter()
            .try_fold(T::default, |mut found, &(row, panel)| {
                self.cancel.check()?;
                self.run_task(row, panel, &mut |query, target, similarity| {
                    visit(&mut found, query, target, similarity);
                });
                self.progress
                    .report(done.fetch_add(1, Ordering::Relaxed) + 1, tasks.len());
                Ok(found)
            })
            .try_reduce(T::default, |left, right| Ok(merge(left, right)))
    }

    /// Перше обличчя, з яким треба порівняти запит `query`.
    fn first_target(&self, query: usize) -> usize {
        if self.is_same { query + 1 } else { 0 }
    }

    fn run_task(&self, row: usize, panel: usize, visit: &mut impl FnMut(usize, usize, f32)) {
        let end = (panel + PANELS_PER_TASK).min(self.targets.panels.len());
        let queries = &self.queries[row..(row + ROWS_PER_TASK).min(self.queries.len())];
        let mut products: Products = [[0.0; LANES]; ROWS];
        for tile in (panel..end).step_by(PANELS_PER_TILE) {
            for (block, queries) in queries.chunks(ROWS).enumerate() {
                let query = row + block * ROWS;
                // Панелі, де всі обличчя не далі за перше з чотирьох, нічого не дадуть.
                let first = tile.max(self.first_target(query) / LANES);
                let vectors = std::array::from_fn(|row| {
                    let face = queries.get(row).unwrap_or(&queries[0]);
                    &self.vectors[*face as usize]
                });
                for number in first..(tile + PANELS_PER_TILE).min(end) {
                    let panel = &self.targets.panels[number];
                    if !multiply(vectors, panel, self.threshold, &mut products) {
                        continue;
                    }
                    for (row, products) in products[..queries.len()].iter().enumerate() {
                        let query = query + row;
                        for (lane, &similarity) in products.iter().enumerate() {
                            let target = number * LANES + lane;
                            if similarity >= self.threshold
                                && target < self.targets.faces.len()
                                && target >= self.first_target(query)
                            {
                                visit(query, target, similarity);
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Множить обличчя на панель. Каже, чи хоч один добуток не менший за `threshold`; лише тоді
/// вони потрапляють у `products`.
fn multiply(
    vectors: [&Vector; ROWS],
    panel: &Panel,
    threshold: f32,
    products: &mut Products,
) -> bool {
    #[cfg(target_arch = "x86_64")]
    if is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma") {
        // SAFETY: процесор має обидва набори інструкцій, які потрібні функції.
        return unsafe { multiply_with_fma(vectors, panel, threshold, products) };
    }
    multiply_plainly(vectors, panel, threshold, products)
}

fn multiply_plainly(
    vectors: [&Vector; ROWS],
    panel: &Panel,
    threshold: f32,
    products: &mut Products,
) -> bool {
    *products = [[0.0; LANES]; ROWS];
    for (dimension, lanes) in panel.iter().enumerate() {
        for (sums, vector) in products.iter_mut().zip(vectors) {
            for (sum, value) in sums.iter_mut().zip(lanes) {
                *sum += vector[dimension] * value;
            }
        }
    }
    products.as_flattened().iter().any(|&sum| sum >= threshold)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
fn multiply_with_fma(
    vectors: [&Vector; ROWS],
    panel: &Panel,
    threshold: f32,
    products: &mut Products,
) -> bool {
    use std::arch::x86_64::{
        _CMP_GE_OQ, _mm256_cmp_ps, _mm256_fmadd_ps, _mm256_loadu_ps, _mm256_movemask_ps,
        _mm256_or_ps, _mm256_set1_ps, _mm256_setzero_ps, _mm256_storeu_ps,
    };

    let mut sums = [[_mm256_setzero_ps(); 2]; ROWS];
    for (dimension, lanes) in panel.iter().enumerate() {
        let (left, right) = lanes.split_at(LANES / 2);
        // SAFETY: у кожній половині рівно вісім чисел, а вирівнювання ця інструкція не потребує.
        let (left, right) = unsafe {
            (
                _mm256_loadu_ps(left.as_ptr()),
                _mm256_loadu_ps(right.as_ptr()),
            )
        };
        for (sum, vector) in sums.iter_mut().zip(vectors) {
            let value = _mm256_set1_ps(vector[dimension]);
            sum[0] = _mm256_fmadd_ps(value, left, sum[0]);
            sum[1] = _mm256_fmadd_ps(value, right, sum[1]);
        }
    }

    let limit = _mm256_set1_ps(threshold);
    let mut reached = _mm256_setzero_ps();
    for sum in sums.as_flattened() {
        reached = _mm256_or_ps(reached, _mm256_cmp_ps::<_CMP_GE_OQ>(*sum, limit));
    }
    if _mm256_movemask_ps(reached) == 0 {
        return false;
    }
    let (eights, _) = products.as_flattened_mut().as_chunks_mut::<8>();
    for (eight, sum) in eights.iter_mut().zip(sums.as_flattened()) {
        // SAFETY: у `eight` рівно вісім чисел, а вирівнювання ця інструкція не потребує.
        unsafe { _mm256_storeu_ps(eight.as_mut_ptr(), *sum) };
    }
    true
}

#[cfg(test)]
mod tests;

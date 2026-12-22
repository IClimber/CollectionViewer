//! Де на фото обличчя: модель `YuNet`.

use ort::session::{Session, SessionOutputs};
use ort::value::TensorRef;

use super::{Bounds, Landmarks, Pixels, runtime};
use crate::error::{Error, Result};

const MODEL: &str = "face_detection_yunet_2026may.onnx";
/// Модель приймає зображення, сторони якого діляться на стільки.
const DIVISOR: usize = 32;
/// Відповідь — три сітки з такими клітинками.
const STRIDES: [usize; 3] = [8, 16, 32];
/// Менш упевненим знахідкам віри немає.
const MIN_SCORE: f32 = 0.8;
/// Рамки, що перекриваються більше, — те саме обличчя.
const MAX_OVERLAP: f32 = 0.3;

#[derive(Debug)]
pub(super) struct Detector(Session);

/// Знайдене обличчя, у точках зображення.
#[derive(Debug, Clone)]
pub(super) struct Found {
    pub(super) bounds: Bounds,
    pub(super) landmarks: Landmarks,
    pub(super) score: f32,
}

impl Found {
    /// Те саме обличчя на більшому чи меншому зображенні.
    pub(super) fn scale(&mut self, x: f32, y: f32) {
        self.bounds = self.bounds.scaled(x, y);
        for point in &mut self.landmarks {
            point[0] *= x;
            point[1] *= y;
        }
    }
}

impl Detector {
    pub(super) fn load() -> Result<Self> {
        runtime::session(MODEL).map(Self)
    }

    /// Найвпевненіші першими.
    pub(super) fn detect(&mut self, image: &Pixels) -> Result<Vec<Found>> {
        let width = image.width.next_multiple_of(DIVISOR);
        let height = image.height.next_multiple_of(DIVISOR);
        let input = planes(image, width, height);
        let tensor = TensorRef::from_array_view(([1, 3, height, width], input.as_slice()))?;
        let outputs = self.0.run(ort::inputs![tensor])?;

        let mut found = Vec::new();
        for stride in STRIDES {
            let grid = Grid {
                step: stride as f32,
                columns: width / stride,
                classes: output(&outputs, "cls", stride)?,
                objects: output(&outputs, "obj", stride)?,
                boxes: output(&outputs, "bbox", stride)?.as_chunks().0,
                points: output(&outputs, "kps", stride)?.as_chunks().0,
            };
            found.extend(grid.faces());
        }
        Ok(without_repeats(found))
    }
}

fn output<'a>(outputs: &'a SessionOutputs<'_>, name: &str, stride: usize) -> Result<&'a [f32]> {
    let name = format!("{name}_{stride}");
    let value = outputs
        .get(&name)
        .ok_or_else(|| Error::Model(format!("no output {name}")))?;
    Ok(value.try_extract_tensor::<f32>()?.1)
}

/// Канали окремо: синій, зелений, червоний, від 0 до 255. Доповнення справа й знизу — нулі.
fn planes(image: &Pixels, width: usize, height: usize) -> Vec<f32> {
    let plane = width * height;
    let mut input = vec![0.0; 3 * plane];
    let (blue, rest) = input.split_at_mut(plane);
    let (green, red) = rest.split_at_mut(plane);
    for (y, row) in image.rgb.chunks_exact(image.width * 3).enumerate() {
        for (x, &[r, g, b]) in row.as_chunks().0.iter().enumerate() {
            let at = y * width + x;
            blue[at] = f32::from(b);
            green[at] = f32::from(g);
            red[at] = f32::from(r);
        }
    }
    input
}

/// Відповідь моделі для однієї сітки: у кожній клітинці — чи є в ній обличчя і де воно.
struct Grid<'a> {
    step: f32,
    columns: usize,
    classes: &'a [f32],
    objects: &'a [f32],
    /// Зсув центра від клітинки й логарифми розмірів.
    boxes: &'a [[f32; 4]],
    /// Зсуви п'яти точок від клітинки.
    points: &'a [[f32; 10]],
}

impl Grid<'_> {
    fn faces(&self) -> impl Iterator<Item = Found> {
        let scores = self.classes.iter().zip(self.objects);
        let cells = scores.zip(self.boxes.iter().zip(self.points)).enumerate();
        cells.filter_map(|(index, ((class, object), (cell, points)))| {
            let score = (class.clamp(0.0, 1.0) * object.clamp(0.0, 1.0)).sqrt();
            if score < MIN_SCORE {
                return None;
            }
            let column = (index % self.columns) as f32;
            let row = (index / self.columns) as f32;
            let (width, height) = (cell[2].exp() * self.step, cell[3].exp() * self.step);
            let bounds = Bounds {
                x: (column + cell[0]) * self.step - width / 2.0,
                y: (row + cell[1]) * self.step - height / 2.0,
                width,
                height,
            };
            let mut landmarks = Landmarks::default();
            for (point, [x, y]) in landmarks.iter_mut().zip(points.as_chunks().0) {
                *point = [(x + column) * self.step, (y + row) * self.step];
            }
            Some(Found {
                bounds,
                landmarks,
                score,
            })
        })
    }
}

/// Від найвпевненішого, без тих, хто перекриває вже взятих.
fn without_repeats(mut found: Vec<Found>) -> Vec<Found> {
    found.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Found> = Vec::new();
    for face in found {
        let is_new = kept
            .iter()
            .all(|other| overlap(face.bounds, other.bounds) <= MAX_OVERLAP);
        if is_new {
            kept.push(face);
        }
    }
    kept
}

/// Частка спільної площі двох рамок.
fn overlap(a: Bounds, b: Bounds) -> f32 {
    let width = (a.x + a.width).min(b.x + b.width) - a.x.max(b.x);
    let height = (a.y + a.height).min(b.y + b.height) - a.y.max(b.y);
    if width <= 0.0 || height <= 0.0 {
        return 0.0;
    }
    let shared = width * height;
    shared / (a.width * a.height + b.width * b.height - shared)
}

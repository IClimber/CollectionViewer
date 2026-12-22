//! Чиє обличчя: модель `SFace` робить із нього вектор.

use ort::session::Session;
use ort::value::TensorRef;

use super::{Landmarks, Pixels, Vector, runtime};
use crate::error::{Error, Result};

const MODEL: &str = "face_recognition_sface_2021dec.onnx";
/// Сторона вирівняного обличчя, яке бачить модель.
const SIDE: usize = 112;
/// Де на вирівняному обличчі мають опинитися очі, ніс і кутики рота.
const TEMPLATE: Landmarks = [
    [38.2946, 51.6963],
    [73.5318, 51.5014],
    [56.0252, 71.7366],
    [41.5493, 92.3655],
    [70.7299, 92.2041],
];

#[derive(Debug)]
pub(super) struct Recognizer(Session);

impl Recognizer {
    pub(super) fn load() -> Result<Self> {
        runtime::session(MODEL).map(Self)
    }

    /// Вектор обличчя з точками `landmarks` на зображенні `photo`.
    pub(super) fn vector(&mut self, photo: &Pixels, landmarks: &Landmarks) -> Result<Vector> {
        let input = aligned(photo, Placement::of(landmarks));
        let tensor = TensorRef::from_array_view(([1, 3, SIDE, SIDE], input.as_slice()))?;
        let outputs = self.0.run(ort::inputs![tensor])?;
        let raw = outputs[0].try_extract_tensor::<f32>()?.1;
        let mut vector = Vector::try_from(raw)
            .map_err(|_| Error::Model("unexpected length of the vector".to_owned()))?;
        let length = vector.iter().map(|value| value * value).sum::<f32>().sqrt();
        if length > 0.0 {
            for value in &mut vector {
                *value /= length;
            }
        }
        Ok(vector)
    }
}

/// Поворот, масштаб і зсув, що переводять точки фото в точки вирівняного обличчя:
/// `x' = a·x − b·y + shift_x`, `y' = b·x + a·y + shift_y`.
#[derive(Debug, Clone, Copy)]
struct Placement {
    a: f32,
    b: f32,
    shift_x: f32,
    shift_y: f32,
}

impl Placement {
    /// Те, що найменше схибить (найменші квадрати).
    #[allow(clippy::similar_names)]
    fn of(landmarks: &Landmarks) -> Self {
        let (from_x, from_y) = center(landmarks);
        let (to_x, to_y) = center(&TEMPLATE);
        let (mut along, mut across, mut length) = (0.0, 0.0, 0.0);
        for (from, to) in landmarks.iter().zip(&TEMPLATE) {
            let (sx, sy) = (f64::from(from[0]) - from_x, f64::from(from[1]) - from_y);
            let (dx, dy) = (f64::from(to[0]) - to_x, f64::from(to[1]) - to_y);
            along += dx * sx + dy * sy;
            across += dy * sx - dx * sy;
            length += sx * sx + sy * sy;
        }
        let (a, b) = if length > 0.0 {
            (along / length, across / length)
        } else {
            (1.0, 0.0)
        };
        Self {
            a: a as f32,
            b: b as f32,
            shift_x: (to_x - (a * from_x - b * from_y)) as f32,
            shift_y: (to_y - (b * from_x + a * from_y)) as f32,
        }
    }
}

/// Середина п'яти точок.
fn center(points: &Landmarks) -> (f64, f64) {
    let (x, y) = points.iter().fold((0.0, 0.0), |(x, y), point| {
        (x + f64::from(point[0]), y + f64::from(point[1]))
    });
    (x / 5.0, y / 5.0)
}

/// Вирівняне обличчя: канали окремо, червоний, зелений, синій; поза фото — чорне.
fn aligned(photo: &Pixels, placement: Placement) -> Vec<f32> {
    const PLANE: usize = SIDE * SIDE;
    let Placement { a, b, .. } = placement;
    let scale = a * a + b * b;
    let (a, b) = (a / scale, b / scale);

    let mut input = vec![0.0; 3 * PLANE];
    for y in 0..SIDE {
        for x in 0..SIDE {
            let dx = x as f32 - placement.shift_x;
            let dy = y as f32 - placement.shift_y;
            let color = photo.between(a * dx + b * dy, -b * dx + a * dy);
            for (channel, value) in color.into_iter().enumerate() {
                input[channel * PLANE + y * SIDE + x] = value;
            }
        }
    }
    input
}

impl Pixels {
    /// Колір між чотирма точками навколо (`x`, `y`).
    fn between(&self, x: f32, y: f32) -> [f32; 3] {
        let (left, top) = (x.floor(), y.floor());
        let (part_x, part_y) = (x - left, y - top);
        let (left, top) = (left as i32, top as i32);
        let (right, bottom) = (left.saturating_add(1), top.saturating_add(1));
        mix(
            mix(self.at(left, top), self.at(right, top), part_x),
            mix(self.at(left, bottom), self.at(right, bottom), part_x),
            part_y,
        )
    }

    fn at(&self, x: i32, y: i32) -> [f32; 3] {
        let (Ok(x), Ok(y)) = (usize::try_from(x), usize::try_from(y)) else {
            return [0.0; 3];
        };
        if x >= self.width || y >= self.height {
            return [0.0; 3];
        }
        let at = (y * self.width + x) * 3;
        [self.rgb[at], self.rgb[at + 1], self.rgb[at + 2]].map(f32::from)
    }
}

fn mix(from: [f32; 3], to: [f32; 3], part: f32) -> [f32; 3] {
    [0, 1, 2].map(|channel| from[channel] + (to[channel] - from[channel]) * part)
}

#[cfg(test)]
mod tests;

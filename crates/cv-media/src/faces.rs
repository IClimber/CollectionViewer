//! Обличчя на фото: де вони, вектор кожного і його аватарка.
//!
//! Моделі, підготовку входу й порядок обчислень міняти не можна: вектори порівнюються з уже
//! збереженими в колекціях.

// Розміри зображень, що йдуть у моделі, далеко менші за межі `f32` і `i32`.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss
)]

mod detector;
mod recognizer;
mod runtime;

use std::ffi::c_int;
use std::path::Path;
use std::sync::{Mutex, PoisonError};

use crate::error::Result;
use crate::still::Still;
use crate::vips::{Fit, Image, Space, Vips};
use detector::Detector;
use recognizer::Recognizer;

pub use runtime::disable_telemetry;

/// Версія пошуку облич. Файли, переглянуті іншою, сканування переглядає знову.
pub const SCAN_VERSION: i64 = 1;
/// Скільки чисел у векторі обличчя.
pub const VECTOR_LENGTH: usize = 128;
/// Сторона аватарки.
pub const AVATAR_SIZE: i32 = 128;

/// Робоче зображення не більше за стільки точок: з нього вирівнюються обличчя.
const WORKING_MAX_PIXELS: f64 = 4_000_000.0;
/// Детектору досить меншого.
const DETECTION_MAX_PIXELS: f64 = 500_000.0;
/// Менша сторона обличчя на робочому зображенні. Дрібніших не розпізнати.
const MIN_FACE_SIZE: i32 = 60;
/// Аватарка захоплює трохи більше, ніж саме обличчя.
const AVATAR_SCALE: f32 = 1.6;
const AVATAR_QUALITY: i32 = 85;

/// Вектор обличчя одиничної довжини: що ближчі двоє, то схожіші.
pub type Vector = [f32; VECTOR_LENGTH];
/// Очі, ніс і кутики рота: `[x, y]` кожної точки.
pub type Landmarks = [[f32; 2]; 5];

/// Рамка обличчя.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bounds {
    /// Лівий край.
    pub x: f32,
    /// Верхній край.
    pub y: f32,
    /// Ширина.
    pub width: f32,
    /// Висота.
    pub height: f32,
}

impl Bounds {
    /// Менша сторона, цілими точками.
    fn size(self) -> i32 {
        self.width.min(self.height) as i32
    }

    /// Та сама рамка на зображенні, ширшому в `x` і вищому в `y` разів.
    fn scaled(self, x: f32, y: f32) -> Self {
        Self {
            x: self.x * x,
            y: self.y * y,
            width: self.width * x,
            height: self.height * y,
        }
    }
}

/// Обличчя на фото. Рамка й точки — частки від ширини й висоти фото.
#[derive(Debug, Clone, PartialEq)]
pub struct Face {
    /// Де воно.
    pub bounds: Bounds,
    /// Точки, за якими його вирівняно.
    pub landmarks: Landmarks,
    /// Наскільки детектор упевнений, від 0 до 1.
    pub score: f32,
    /// Менша сторона рамки в точках робочого зображення.
    pub size: i32,
    /// Чим його порівнюють з іншими.
    pub vector: Vector,
    /// Файл JPEG: квадрат навколо обличчя.
    pub avatar: Vec<u8>,
}

/// Шукає обличчя, хоч і в кількох потоках одночасно.
///
/// Модель не можна викликати з двох потоків разом, тож кожному, хто працює одночасно, потрібна
/// своя. Решта завантажується, коли знадобиться, і все займає пам'ять, доки живе цей об'єкт.
#[derive(Debug)]
pub struct FaceFinder {
    idle: Mutex<Vec<Models>>,
}

#[derive(Debug)]
struct Models {
    detector: Detector,
    recognizer: Recognizer,
}

impl FaceFinder {
    /// Завантажує першу модель.
    ///
    /// # Errors
    ///
    /// Бракує бібліотеки чи моделей або не викликано [`disable_telemetry`].
    pub fn load() -> Result<Self> {
        Ok(Self {
            idle: Mutex::new(vec![Models::load()?]),
        })
    }

    /// Обличчя на зображенні, найвпевненіші першими.
    ///
    /// # Errors
    ///
    /// Зображення не прочитати або моделі не завантажити.
    pub fn find(&self, still: &Still) -> Result<Vec<Face>> {
        self.find_from(still, MIN_FACE_SIZE)
    }

    fn find_from(&self, still: &Still, min_size: i32) -> Result<Vec<Face>> {
        let photo = working(still.path())?;
        let idle = self
            .idle
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pop();
        let mut models = match idle {
            Some(models) => models,
            None => Models::load()?,
        };
        let faces = models.find(&photo, min_size)?;
        self.idle
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(models);
        Ok(faces)
    }
}

impl Models {
    fn load() -> Result<Self> {
        Ok(Self {
            detector: Detector::load()?,
            recognizer: Recognizer::load()?,
        })
    }

    fn find(&mut self, photo: &Image, min_size: i32) -> Result<Vec<Face>> {
        let (width, height) = photo.size();
        let (width, height) = (width as f32, height as f32);
        let mut found = match scale_to(photo, DETECTION_MAX_PIXELS) {
            None => self.detector.detect(&Pixels::of(photo)?)?,
            Some(scale) => {
                let small = Pixels::of(&photo.scaled(scale)?)?;
                let x = width / small.width as f32;
                let y = height / small.height as f32;
                let mut found = self.detector.detect(&small)?;
                for face in &mut found {
                    face.scale(x, y);
                }
                found
            }
        };

        found.retain(|face| face.bounds.size() >= min_size);
        // Точки цілого фото — це мегабайти, а облич здебільшого немає.
        if found.is_empty() {
            return Ok(Vec::new());
        }

        let pixels = Pixels::of(photo)?;
        let mut faces = Vec::with_capacity(found.len());
        for face in found {
            let vector = self.recognizer.vector(&pixels, &face.landmarks)?;
            faces.push(Face {
                avatar: avatar(photo, face.bounds)?,
                bounds: Bounds {
                    x: face.bounds.x / width,
                    y: face.bounds.y / height,
                    width: face.bounds.width / width,
                    height: face.bounds.height / height,
                },
                landmarks: face.landmarks.map(|[x, y]| [x / width, y / height]),
                score: face.score,
                size: face.bounds.size(),
                vector,
            });
        }
        Ok(faces)
    }
}

/// Точки зображення: по три числа, червоне, зелене й синє.
struct Pixels {
    rgb: Vec<u8>,
    width: usize,
    height: usize,
}

impl Pixels {
    fn of(image: &Image) -> Result<Self> {
        let (width, height) = image.size();
        Ok(Self {
            rgb: image.to_pixels()?,
            width: width as usize,
            height: height as usize,
        })
    }
}

/// Аватарка обличчя з рамкою `bounds`, частками від розмірів фото, наново з оригіналу.
///
/// # Errors
///
/// Зображення не прочитати.
pub fn avatar_of(still: &Still, bounds: Bounds) -> Result<Vec<u8>> {
    let photo = working(still.path())?;
    let (width, height) = photo.size();
    avatar(&photo, bounds.scaled(width as f32, height as f32))
}

/// Зображення, на якому шукаються обличчя: повернуте, як його показують, sRGB без прозорості.
fn working(path: &Path) -> Result<Image> {
    let vips = Vips::load()?;
    let header = vips.any(path)?;
    let (width, height) = header.size();
    let scale = scale_to(&header, WORKING_MAX_PIXELS).unwrap_or(1.0);
    let side = ((f64::from(width.max(height)) * scale) as c_int).max(1);
    vips.thumbnail(path, side, Fit::Shrunk)?
        .in_space(Space::Srgb)?
        .on_white()?
        .in_eight_bits()?
        .in_three_bands()?
        .in_memory()
}

/// У скільки разів змінити зображення, щоб у ньому стало `max_pixels` точок; `None` — їх і так
/// не більше.
fn scale_to(image: &Image, max_pixels: f64) -> Option<f64> {
    let (width, height) = image.size();
    let pixels = f64::from(width) * f64::from(height);
    (pixels > max_pixels).then(|| (max_pixels / pixels).sqrt())
}

/// Край квадрата зі стороною `side`, середина якого в `center` або якнайближче до неї.
fn edge(center: f32, side: c_int, limit: c_int) -> c_int {
    // Половина округлюється до парного: від рамки залежить аватарка.
    (center - side as f32 / 2.0)
        .clamp(0.0, (limit - side) as f32)
        .round_ties_even() as c_int
}

/// Квадрат навколо обличчя, що не виходить за межі фото. Рамка — у точках фото.
fn avatar(photo: &Image, bounds: Bounds) -> Result<Vec<u8>> {
    let (width, height) = photo.size();
    let wanted = bounds.width.max(bounds.height) * AVATAR_SCALE;
    let side = (wanted.min(width.min(height) as f32) as c_int).max(1);
    let corner = (
        edge(bounds.x + bounds.width / 2.0, side, width),
        edge(bounds.y + bounds.height / 2.0, side, height),
    );
    photo
        .square(corner, side)?
        .thumbnail(AVATAR_SIZE, Fit::Whole)?
        .to_bare_jpeg(AVATAR_QUALITY)
}

#[cfg(test)]
mod tests;

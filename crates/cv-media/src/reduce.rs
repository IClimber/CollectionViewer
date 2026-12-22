//! Мініатюра й семпл зображення.
//!
//! Виклики libvips, їхній порядок і параметри міняти не можна: від них залежать збережені в
//! колекціях хеші.

use std::ffi::c_int;
use std::path::Path;

use crate::error::{Error, Result};
use crate::p_hash::{SIDE, Sample};
use crate::still::THUMBNAIL_SIZE;
use crate::vips::{Fit, Image, Loader, Space, Vips};

/// PNG декодується в пам'ять цілим: у більших мініатюра й семпл робляться окремо.
const MAX_DECODED_PNG_PIXELS: i64 = 25_000_000;
/// Сторона семплу.
#[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
const SAMPLE_SIDE: c_int = SIDE as c_int;

/// Мініатюра, що вписується у квадрат зі стороною [`THUMBNAIL_SIZE`].
pub(crate) fn thumbnail(path: &Path) -> Result<Image> {
    in_colour(Vips::load()?.thumbnail(path, THUMBNAIL_SIZE, Fit::Inside)?)
}

/// Зображення, не більше за квадрат зі стороною `side`; менше лишається як є.
pub(crate) fn shrunk(path: &Path, side: c_int) -> Result<Image> {
    in_colour(Vips::load()?.thumbnail(path, side, Fit::Shrunk)?)
}

/// Семпл оригіналу, з якого рахується `p_hash`. Пропорції не зберігаються.
pub(crate) fn sample(path: &Path) -> Result<Box<Sample>> {
    to_sample(&Vips::load()?.thumbnail(path, SAMPLE_SIDE, Fit::Whole)?)
}

/// Мініатюра й семпл: де можна — за одне декодування, інакше окремо.
pub(crate) fn thumbnail_and_sample(path: &Path) -> Result<(Image, Result<Box<Sample>>)> {
    if let Ok(Some((thumbnail, sample))) = decode_once(path) {
        return Ok((thumbnail, Ok(sample)));
    }
    Ok((thumbnail(path)?, sample(path)))
}

/// Оригінал декодується на тому рівні, з якого рахується семпл, і з нього ж робиться
/// мініатюра. `None` — для цього файла той рівень не відтворити.
fn decode_once(path: &Path) -> Result<Option<(Image, Box<Sample>)>> {
    let Some(decoded) = decode_at_sample_level(path)? else {
        return Ok(None);
    };
    let sample = to_sample(&decoded.thumbnail(SAMPLE_SIDE, Fit::Whole)?)?;
    // Дрібному оригіналу на цьому рівні бракує точок на мініатюру: вона робиться окремо.
    let (width, height) = decoded.size();
    let thumbnail = if width.max(height) >= THUMBNAIL_SIZE {
        in_colour(decoded.thumbnail(THUMBNAIL_SIZE, Fit::Inside)?)?
    } else {
        thumbnail(path)?
    };
    Ok(Some((thumbnail, sample)))
}

/// Оригінал у пам'яті на тому самому рівні, з якого рахує семпл `vips_thumbnail`.
///
/// Файл читається підряд, як і в неї: з довільним доступом точки семплу подекуди інші на
/// одиницю.
fn decode_at_sample_level(path: &Path) -> Result<Option<Image>> {
    let vips = Vips::load()?;
    let loader = vips.loader(path)?;
    let image = match loader {
        Loader::Jpeg => vips.jpeg(path, jpeg_shrink(vips.jpeg(path, 1)?.size()))?,
        Loader::Png => vips.any(path)?,
        Loader::Other => return Ok(None),
    };
    let (width, height) = image.size();
    if loader == Loader::Png && i64::from(width) * i64::from(height) > MAX_DECODED_PNG_PIXELS {
        return Ok(None);
    }
    image.in_memory().map(Some)
}

/// У скільки разів зменшувати під час декодування JPEG, щоб дістати семпл: так обирає
/// `vips_thumbnail`.
fn jpeg_shrink((width, height): (c_int, c_int)) -> c_int {
    match width.min(height) / SAMPLE_SIDE {
        16.. => 8,
        8..16 => 4,
        4..8 => 2,
        _ => 1,
    }
}

/// Чорно-біле — у sRGB, як і решта мініатюр.
fn in_colour(image: Image) -> Result<Image> {
    if matches!(image.bands(), 1 | 2) {
        image.in_space(Space::Srgb)
    } else {
        Ok(image)
    }
}

/// Яскравість точок зображення, вже зменшеного до розміру семплу.
fn to_sample(image: &Image) -> Result<Box<Sample>> {
    let pixels = image
        .in_space(Space::Srgb)?
        .on_white()?
        .in_space(Space::Gray)?
        .in_eight_bits()?
        .to_pixels()?;
    // Іншого розміру вони лише тоді, коли в зображення не одна смуга.
    <Box<Sample>>::try_from(pixels.into_boxed_slice())
        .map_err(|_| Error::Image("unexpected size of the sample".to_owned()))
}

#[cfg(test)]
mod tests;

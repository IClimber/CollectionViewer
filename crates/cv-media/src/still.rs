//! Нерухоме зображення файла й те, що з нього робиться.

use std::path::{Path, PathBuf};

use crate::error::{Error, Result};
use crate::kind::MediaKind;
use crate::p_hash;
use crate::reduce;
use crate::video::Frame;
use crate::vips::Image;

/// Мініатюра вписується у квадрат із такою стороною.
pub const THUMBNAIL_SIZE: i32 = 200;

const JPEG_QUALITY: i32 = 85;
/// Зображення, на якому показують обличчя, не більше за квадрат із такою стороною.
const LARGE_PREVIEW_SIZE: i32 = 640;

/// Зображення, на яке дивляться замість файла: він сам або кадр відео.
#[derive(Debug)]
pub struct Still {
    path: PathBuf,
    /// Тимчасовий файл із кадром має дожити до кінця роботи.
    _frame: Option<Frame>,
}

/// У якому вигляді потрібна мініатюра.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoding {
    /// Щоб лежати в колекції: JPEG, а з прозорістю PNG.
    Stored,
    /// Щоб лише показати: PNG, без втрат.
    Lossless,
}

/// Мініатюра разом із хешем, пораховані за один раз.
#[derive(Debug)]
pub struct Preview {
    /// Файл мініатюри.
    pub thumbnail: Vec<u8>,
    /// Хеш може не вдатися й тоді, коли мініатюра є.
    pub p_hash: Result<i64>,
}

impl Still {
    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    /// Зображення файла `path`; з відео дістається кадр.
    ///
    /// # Errors
    ///
    /// Файл не є зображенням чи відео або кадру не дістати. Саме зображення ще не читається.
    pub fn of(path: &Path) -> Result<Self> {
        let frame = match path.to_str().and_then(MediaKind::of) {
            Some(MediaKind::Image) => None,
            Some(MediaKind::Video) => Some(Frame::take(path)?),
            None => return Err(Error::NotMedia),
        };
        Ok(Self {
            path: frame.as_ref().map_or_else(|| path.to_owned(), Frame::path),
            _frame: frame,
        })
    }

    /// Перцептивний хеш.
    ///
    /// # Errors
    ///
    /// Зображення не прочитати.
    pub fn p_hash(&self) -> Result<i64> {
        Ok(p_hash::compute(&*reduce::sample(&self.path)?))
    }

    /// Файл мініатюри.
    ///
    /// # Errors
    ///
    /// Зображення не прочитати.
    pub fn thumbnail(&self, encoding: Encoding) -> Result<Vec<u8>> {
        encode(&reduce::thumbnail(&self.path)?, encoding)
    }

    /// Файл PNG, на якому вже видно обличчя.
    ///
    /// # Errors
    ///
    /// Зображення не прочитати.
    pub fn large_preview(&self) -> Result<Vec<u8>> {
        reduce::shrunk(&self.path, LARGE_PREVIEW_SIZE)?.to_png()
    }

    /// Мініатюра й хеш. Більшість зображень для цього читається лише раз; і мініатюра, і хеш
    /// ті самі, що й окремо.
    ///
    /// # Errors
    ///
    /// Зображення не прочитати.
    pub fn preview(&self, encoding: Encoding) -> Result<Preview> {
        let (thumbnail, sample) = reduce::thumbnail_and_sample(&self.path)?;
        Ok(Preview {
            thumbnail: encode(&thumbnail, encoding)?,
            p_hash: sample.map(|sample| p_hash::compute(&sample)),
        })
    }
}

fn encode(image: &Image, encoding: Encoding) -> Result<Vec<u8>> {
    if encoding == Encoding::Lossless || image.has_alpha() {
        image.to_png()
    } else {
        image.to_jpeg(JPEG_QUALITY)
    }
}

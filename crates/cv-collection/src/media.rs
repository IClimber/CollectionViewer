//! Мініатюри й `p_hash` файлів: для показу, за командою користувача, для пошуку схожих.
//!
//! Файл колекції має одну мініатюру, скільки б посилань до нього не вело: усе тут робиться
//! для справжнього файла.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use cv_core::cancel::{Cancel, Cancelled};
use cv_media::kind::MediaKind;
use cv_media::still::{Encoding, Still};
use rayon::ThreadPoolBuilder;
use rayon::prelude::*;

use crate::collection::{Collection, FileStamp};
use crate::element::{Element, ElementKind, for_each_file};
use crate::error::Result;

/// Зображення чи відео з індексу.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct MediaFile {
    /// Повний шлях.
    pub path: String,
    /// Чи вже є `p_hash`.
    pub has_p_hash: bool,
}

/// Зразок, на який шукаються схожі.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample {
    /// Файл мініатюри.
    pub thumbnail: Vec<u8>,
    /// Перцептивний хеш.
    pub p_hash: i64,
}

impl Collection {
    /// Зображення й відео з індексу в теці й усіх її підтеках, за шляхом. Диск не
    /// перевіряється.
    ///
    /// # Errors
    ///
    /// Тека поза колекцією, колекцію закрито або помилка `SQLite`.
    pub fn media_files(&self, directory: &str) -> Result<Vec<MediaFile>> {
        let folder = self.folder(directory)?;
        let mut files = Vec::new();
        self.read_current(|connection| {
            let columns = "full_path, p_hash IS NOT NULL";
            for_each_file(connection, &folder, columns, |row| {
                let relative = row.get_ref(0)?.as_str()?;
                if MediaKind::of(relative).is_some() {
                    files.push(MediaFile {
                        path: self.place().absolute(relative),
                        has_p_hash: row.get(1)?,
                    });
                }
                Ok(())
            })
        })?;
        files.par_sort_unstable();
        Ok(files)
    }
}

/// Мініатюра файла, щоб її показати. Файл відкритої колекції бере її з кешу, а якої там немає,
/// та створюється разом із `p_hash`. Поза колекцією вона лише показується, і то тільки для
/// зображень: дістати кадр відео задовго.
///
/// `None` — мініатюри файл не має.
///
/// # Errors
///
/// Файл не прочитати або мініатюру не записати.
pub fn thumbnail(collection: Option<&Arc<Collection>>, path: &str) -> Result<Option<Vec<u8>>> {
    if let Some(collection) = collection {
        let path = collection.place().real_path(path);
        if let Some(cached) = collection.thumbnail(&path) {
            return if collection.has_thumbnail(&path) {
                Ok(Some(fs::read(cached)?))
            } else {
                create(collection, &path)
            };
        }
    }
    if MediaKind::of(path) != Some(MediaKind::Image) {
        return Ok(None);
    }
    let still = Still::of(Path::new(path))?;
    Ok(Some(still.thumbnail(Encoding::Lossless)?))
}

/// Створює в колекції мініатюру файла разом із `p_hash`. `None` — файла за цим шляхом немає
/// або посеред роботи на його місці опинився інший.
fn create(collection: &Arc<Collection>, path: &str) -> Result<Option<Vec<u8>>> {
    // До початку: за ним потім видно, чи це досі той самий файл.
    let Some(stamp) = FileStamp::of(Path::new(path)) else {
        return Ok(None);
    };
    let preview = Still::of(Path::new(path))?.preview(Encoding::Stored)?;
    if let Err(error) = &preview.p_hash {
        log::error!("Failed to compute p_hash of \"{path}\": {error}");
    }
    let p_hash = preview.p_hash.ok();
    let is_accepted = collection.commit_media(path, stamp, Some(&preview.thumbnail), p_hash)?;
    Ok(is_accepted.then_some(preview.thumbnail))
}

/// Створює в колекції те, чого файлові бракує: мініатюру разом із `p_hash` або лише його.
fn complete(collection: &Arc<Collection>, path: &str, has_p_hash: bool) -> Result<()> {
    if !collection.has_thumbnail(path) {
        create(collection, path)?;
    } else if !has_p_hash && let Some(stamp) = FileStamp::of(Path::new(path)) {
        let p_hash = Still::of(Path::new(path))?.p_hash()?;
        collection.commit_media(path, stamp, None, Some(p_hash))?;
    }
    Ok(())
}

/// Створює мініатюри й `p_hash`, яких бракує зображенням і відео теки й усіх її підтек.
/// `progress` дізнається, скільки файлів оброблено і скільки їх усього; звіти йдуть із різних
/// потоків. Файл, який не прочитати, пропускається.
///
/// # Errors
///
/// Тека поза колекцією, колекцію закрито, помилка `SQLite` або попросили зупинитися; пораховане
/// до цього лишається в колекції.
pub fn scan(
    collection: &Arc<Collection>,
    directory: &str,
    cancel: &Cancel,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<()> {
    let files = collection.media_files(directory)?;
    let done = AtomicUsize::new(0);
    // Власні потоки: спільні сканування зайняло б до кінця, і пошук дублікатів чекав би на нього.
    let threads = ThreadPoolBuilder::new().build().map_err(io::Error::other)?;
    let scanned = threads.install(|| {
        files.par_iter().try_for_each(|file| {
            cancel.check()?;
            if let Err(error) = complete(collection, &file.path, file.has_p_hash) {
                log::error!("Failed to process \"{}\": {error}", file.path);
            }
            progress(done.fetch_add(1, Ordering::Relaxed) + 1, files.len());
            Ok::<_, Cancelled>(())
        })
    });
    collection.flush_scan_results();
    Ok(scanned?)
}

/// Зразок для пошуку схожих. Файл з індексу бере його з колекції, а чого там бракує, те
/// створюється; решта рахується в пам'яті, і в колекції нічого не міняється.
///
/// # Errors
///
/// Це не зображення й не відео, файл не прочитати, колекцію закрито або помилка `SQLite`.
pub fn sample(collection: &Arc<Collection>, path: &str) -> Result<Sample> {
    let path = collection.place().real_path(path);
    if MediaKind::of(&path).is_some()
        && let Some(sample) = stored_sample(collection, &path)?
    {
        return Ok(sample);
    }
    let preview = Still::of(Path::new(&path))?.preview(Encoding::Lossless)?;
    Ok(Sample {
        thumbnail: preview.thumbnail,
        p_hash: preview.p_hash?,
    })
}

/// `None` — файла немає в індексі або в колекцію нічого не вдалося записати.
fn stored_sample(collection: &Arc<Collection>, path: &str) -> Result<Option<Sample>> {
    let (Some(file), Some(cached)) = (find_file(collection, path)?, collection.thumbnail(path))
    else {
        return Ok(None);
    };
    let mut p_hash = file.p_hash;
    if p_hash.is_none() || !collection.has_thumbnail(path) {
        if let Err(error) = complete(collection, path, p_hash.is_some()) {
            log::error!("Failed to process \"{path}\": {error}");
        }
        p_hash = find_file(collection, path)?.and_then(|file| file.p_hash);
    }
    let thumbnail = fs::read(cached).ok();
    Ok(p_hash
        .zip(thumbnail.filter(|thumbnail| !thumbnail.is_empty()))
        .map(|(p_hash, thumbnail)| Sample { thumbnail, p_hash }))
}

fn find_file(collection: &Collection, path: &str) -> Result<Option<Element>> {
    let element = collection.find(path)?;
    Ok(element.filter(|element| element.kind == ElementKind::File))
}

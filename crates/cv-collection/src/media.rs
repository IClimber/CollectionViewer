//! Мініатюри, `p_hash` й обличчя файлів: для показу, за командою користувача, для пошуку схожих.
//!
//! Файл колекції має одну мініатюру, скільки б посилань до нього не вело: усе тут робиться
//! для справжнього файла.

use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use cv_core::cancel::{Cancel, Cancelled};
use cv_media::faces::{Face, FaceFinder, SCAN_VERSION};
use cv_media::kind::MediaKind;
use cv_media::still::{Encoding, Still};
use rayon::ThreadPoolBuilder;
use rayon::prelude::*;

use crate::collection::{Collection, Computed, FileStamp};
use crate::element::{Element, ElementKind, for_each_file};
use crate::error::Result;

/// Зображення чи відео з індексу.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct MediaFile {
    /// Повний шлях.
    pub path: String,
    /// Чи вже є `p_hash`.
    pub has_p_hash: bool,
    /// Чи вже шукали обличчя.
    pub has_faces: bool,
}

/// На яких файлах сканування шукає обличчя.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FindFaces {
    /// Не шукає.
    Nowhere,
    /// Де їх іще не шукали.
    WhereMissing,
    /// На всіх, навіть якщо вже шукали.
    Everywhere,
}

impl FindFaces {
    fn are_wanted_on(self, file: &MediaFile) -> bool {
        match self {
            Self::Nowhere => false,
            Self::WhereMissing => !file.has_faces,
            Self::Everywhere => true,
        }
    }
}

/// Зразок, на який шукаються схожі.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sample {
    /// Файл мініатюри.
    pub thumbnail: Vec<u8>,
    /// Перцептивний хеш.
    pub p_hash: i64,
}

/// Обличчя файла, на які шукати схожі.
#[derive(Debug, Clone, PartialEq)]
pub struct FaceSample {
    /// Файл PNG, щоб показати, з чого вибирати.
    pub preview: Vec<u8>,
    /// Зліва направо.
    pub faces: Vec<Face>,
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
            let columns = "full_path, p_hash IS NOT NULL, faces_version";
            for_each_file(connection, &folder, columns, |row| {
                let relative = row.get_ref(0)?.as_str()?;
                if MediaKind::of(relative).is_some() {
                    files.push(MediaFile {
                        path: self.place().absolute(relative),
                        has_p_hash: row.get(1)?,
                        has_faces: row.get::<_, Option<i64>>(2)? == Some(SCAN_VERSION),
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
                create(collection, &path, None)
            };
        }
    }
    if MediaKind::of(path) != Some(MediaKind::Image) {
        return Ok(None);
    }
    let still = Still::of(Path::new(path))?;
    Ok(Some(still.thumbnail(Encoding::Lossless)?))
}

/// Створює в колекції мініатюру файла разом із `p_hash` і, з `finder`, обличчями. `None` —
/// файла за цим шляхом немає або посеред роботи на його місці опинився інший.
fn create(
    collection: &Arc<Collection>,
    path: &str,
    finder: Option<&FaceFinder>,
) -> Result<Option<Vec<u8>>> {
    // До початку: за ним потім видно, чи це досі той самий файл.
    let Some(stamp) = FileStamp::of(Path::new(path)) else {
        return Ok(None);
    };
    let still = Still::of(Path::new(path))?;
    let preview = still.preview(Encoding::Stored)?;
    if let Err(error) = &preview.p_hash {
        log::error!("Failed to compute p_hash of \"{path}\": {error}");
    }
    let computed = Computed {
        thumbnail: Some(&preview.thumbnail),
        p_hash: preview.p_hash.ok(),
        faces: finder.and_then(|finder| find_faces(finder, &still, path)),
    };
    let is_accepted = collection.commit_media(path, stamp, computed)?;
    Ok(is_accepted.then_some(preview.thumbnail))
}

/// `None` — не вдалося: решту порахованого це не зачіпає, а обличчя шукатимуться наступного разу.
fn find_faces(finder: &FaceFinder, still: &Still, path: &str) -> Option<Vec<Face>> {
    finder
        .find(still)
        .inspect_err(|error| log::error!("Failed to find faces in \"{path}\": {error}"))
        .ok()
}

/// Створює в колекції те, чого файлові бракує: мініатюру разом із `p_hash` або лише його, а з
/// `finder` ще й шукає обличчя. Усе — з одного читання кадру.
fn complete(
    collection: &Arc<Collection>,
    path: &str,
    has_p_hash: bool,
    finder: Option<&FaceFinder>,
) -> Result<()> {
    if !collection.has_thumbnail(path) {
        create(collection, path, finder)?;
    } else if (!has_p_hash || finder.is_some())
        && let Some(stamp) = FileStamp::of(Path::new(path))
    {
        let still = Still::of(Path::new(path))?;
        let computed = Computed {
            thumbnail: None,
            p_hash: (!has_p_hash).then(|| still.p_hash()).transpose()?,
            faces: finder.and_then(|finder| find_faces(finder, &still, path)),
        };
        collection.commit_media(path, stamp, computed)?;
    }
    Ok(())
}

/// Створює мініатюри й `p_hash`, яких бракує зображенням і відео теки й усіх її підтек, і шукає
/// на них обличчя.
///
/// `progress` дізнається, скільки файлів оброблено і скільки їх усього; звіти йдуть із різних
/// потоків. Файл, який не прочитати, пропускається.
///
/// # Errors
///
/// Тека поза колекцією, колекцію закрито, помилка `SQLite`, попросили зупинитися або не
/// завантажилися моделі для облич; пораховане лишається в колекції.
pub fn scan(
    collection: &Arc<Collection>,
    directory: &str,
    find_faces: FindFaces,
    cancel: &Cancel,
    progress: &(dyn Fn(usize, usize) + Sync),
) -> Result<()> {
    let files = collection.media_files(directory)?;
    let done = AtomicUsize::new(0);
    // Без моделей решта однаково робиться, а помилка повертається раз, а не з кожним файлом.
    let loaded = files
        .iter()
        .any(|file| find_faces.are_wanted_on(file))
        .then(FaceFinder::load)
        .transpose();
    let finder = loaded.as_ref().ok().and_then(Option::as_ref);
    // Власні потоки: спільні сканування зайняло б до кінця, і пошук дублікатів чекав би на нього.
    let threads = ThreadPoolBuilder::new().build().map_err(io::Error::other)?;
    let scanned = threads.install(|| {
        files.par_iter().try_for_each(|file| {
            cancel.check()?;
            let finder = finder.filter(|_| find_faces.are_wanted_on(file));
            if let Err(error) = complete(collection, &file.path, file.has_p_hash, finder) {
                log::error!("Failed to process \"{}\": {error}", file.path);
            }
            progress(done.fetch_add(1, Ordering::Relaxed) + 1, files.len());
            Ok::<_, Cancelled>(())
        })
    });
    collection.flush_scan_results();
    scanned?;
    loaded?;
    Ok(())
}

/// Шукає обличчя на одному файлі колекції, а заразом створює мініатюру й `p_hash`, яких йому
/// бракує.
///
/// # Errors
///
/// Файл не прочитати, пораховане не записати або не завантажилися моделі.
pub fn scan_file(collection: &Arc<Collection>, path: &str) -> Result<()> {
    let path = collection.place().real_path(path);
    let element = collection.find(&path)?;
    let has_p_hash = element.is_some_and(|element| element.p_hash.is_some());
    let finder = FaceFinder::load()?;
    complete(collection, &path, has_p_hash, Some(&finder))?;
    collection.flush_scan_results();
    Ok(())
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
        if let Err(error) = complete(collection, path, p_hash.is_some(), None) {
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

/// Обличчя файла, на які шукати схожі. У колекції нічого не міняється. Моделі довго
/// завантажуються, тож `finder` варто тримати, доки зразки ще можуть міняти.
///
/// # Errors
///
/// Це не зображення й не відео, файл не прочитати або не завантажити ще одну модель.
pub fn face_sample(finder: &FaceFinder, path: &str) -> Result<FaceSample> {
    let still = Still::of(Path::new(path))?;
    let (faces, preview) = rayon::join(|| finder.find(&still), || still.large_preview());
    let mut faces = faces?;
    faces.sort_by(|a, b| {
        a.bounds
            .x
            .total_cmp(&b.bounds.x)
            .then(a.bounds.y.total_cmp(&b.bounds.y))
    });
    Ok(FaceSample {
        preview: preview?,
        faces,
    })
}

/// Зображення файла, щоб показати на ньому обличчя: PNG.
///
/// # Errors
///
/// Це не зображення й не відео або файл не прочитати.
pub fn face_photo(path: &str) -> Result<Vec<u8>> {
    Ok(Still::of(Path::new(path))?.large_preview()?)
}

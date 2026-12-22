//! Файли службової теки: мініатюри, аватарки облич, тимчасові файли.
//!
//! Невдача тут лише пишеться в журнал програми: чого бракує, те створиться з оригіналу, коли
//! знадобиться, а зайва аватарка нікому не заважає (id облич не повторюються).

use std::fs::{self, Permissions};
use std::io::{self, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use tempfile::NamedTempFile;

use crate::index::{CacheChanges, SERVICE_DIRECTORY, ThumbnailChange};
use crate::is_missing;

/// Службова тека колекції.
#[derive(Debug, Clone)]
pub(crate) struct Cache {
    directory: PathBuf,
}

impl Cache {
    /// Створює службову теку в корені `root`, якщо її ще немає, і прибирає тимчасове.
    pub(crate) fn prepare(root: &str) -> io::Result<Self> {
        let cache = Self {
            directory: Path::new(root).join(SERVICE_DIRECTORY),
        };
        for directory in [cache.thumbnails(), cache.faces(), cache.temporary()] {
            fs::create_dir_all(directory)?;
        }
        for entry in fs::read_dir(cache.temporary())?.flatten() {
            remove(&entry.path(), "temporary file");
        }
        Ok(cache)
    }

    pub(crate) fn database(&self) -> PathBuf {
        self.directory.join("collection.db")
    }

    /// Назва з одруком — частина формату: так теку названо в наявних колекціях.
    fn thumbnails(&self) -> PathBuf {
        self.directory.join("thubmnails")
    }

    fn faces(&self) -> PathBuf {
        self.directory.join("faces")
    }

    fn temporary(&self) -> PathBuf {
        self.directory.join("temp")
    }

    /// Мініатюра файла: з назвою й розширенням оригіналу.
    pub(crate) fn thumbnail(&self, relative: &str) -> PathBuf {
        self.thumbnails().join(relative)
    }

    /// Аватарка обличчя: `faces/0012/12345.jpg`, по тисячі в теці.
    pub(crate) fn avatar(&self, face: i64) -> PathBuf {
        self.faces()
            .join(format!("{:04}", face / 1000))
            .join(format!("{face}.jpg"))
    }

    /// Мініатюра, ще не покладена на місце; без цього файл зникає сам.
    pub(crate) fn write_temporary(&self, thumbnail: &[u8]) -> io::Result<NamedTempFile> {
        let mut file = tempfile::Builder::new()
            // Як у звичайного нового файла: інакше її бачив би лише власник.
            .permissions(Permissions::from_mode(0o666))
            .tempfile_in(self.temporary())?;
        file.write_all(thumbnail)?;
        Ok(file)
    }

    /// Кладе готову мініатюру на її місце: там вона з'являється лише цілою.
    pub(crate) fn put_thumbnail(&self, file: NamedTempFile, relative: &str) -> io::Result<()> {
        let path = self.thumbnail(relative);
        create_parent(&path)?;
        file.persist(path)?;
        Ok(())
    }

    /// Кладе аватарку на її місце. Не вдалося — вона створиться з фото, коли знадобиться.
    pub(crate) fn put_avatar(&self, face: i64, avatar: &[u8]) -> io::Result<()> {
        let path = self.avatar(face);
        create_parent(&path)?;
        self.write_temporary(avatar)?.persist(path)?;
        Ok(())
    }

    fn delete_avatar(&self, face: i64) {
        remove(&self.avatar(face), "avatar");
    }

    /// Приводить кеш до щойно записаної зміни індексу.
    pub(crate) fn apply(&self, changes: &CacheChanges) {
        for change in &changes.thumbnails {
            match change {
                ThumbnailChange::Delete(relative) => self.delete_thumbnail(relative),
                ThumbnailChange::Move(from, to) => {
                    if let Err(error) = rename_existing(&self.thumbnail(from), &self.thumbnail(to))
                    {
                        // Краще створити мініатюру заново, ніж лишити її за старим шляхом.
                        log::error!("Failed to move the thumbnail \"{from}\": {error}");
                        self.delete_thumbnail(from);
                    }
                }
                ThumbnailChange::Copy(from, to) => {
                    if let Err(error) = copy_existing(&self.thumbnail(from), &self.thumbnail(to)) {
                        log::error!("Failed to copy the thumbnail \"{from}\": {error}");
                        self.delete_thumbnail(to);
                    }
                }
            }
        }
        for (face, avatar) in &changes.faces.written {
            if let Err(error) = self.put_avatar(*face, avatar) {
                log::error!("Failed to write the avatar {face}: {error}");
                // Стара, від попереднього пошуку, показувала б інше.
                self.delete_avatar(*face);
            }
        }
        for &(from, to) in &changes.faces.copied {
            if let Err(error) = copy_existing(&self.avatar(from), &self.avatar(to)) {
                log::error!("Failed to copy the avatar {from}: {error}");
            }
        }
        for &face in &changes.faces.deleted {
            self.delete_avatar(face);
        }
    }

    fn delete_thumbnail(&self, relative: &str) {
        remove(&self.thumbnail(relative), "thumbnail");
    }
}

/// Чи є цей файл кешу. Порожній не рахується: такими вони бувають після втрати живлення.
pub(crate) fn is_ready(path: &Path) -> bool {
    path.metadata().is_ok_and(|data| data.len() > 0)
}

/// Видаляє файл чи теку; чого немає, того не треба.
fn remove(path: &Path, what: &str) {
    let removed = match path.symlink_metadata() {
        Ok(data) if data.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(error) => Err(error),
    };
    if let Err(error) = removed
        && !is_missing(&error)
    {
        log::error!(
            "Failed to delete the {what} \"{}\": {error}",
            path.display()
        );
    }
}

fn create_parent(path: &Path) -> io::Result<()> {
    path.parent().map_or(Ok(()), fs::create_dir_all)
}

fn rename(from: &Path, to: &Path) -> io::Result<()> {
    create_parent(to)?;
    fs::rename(from, to)
}

fn rename_existing(from: &Path, to: &Path) -> io::Result<()> {
    if !from.try_exists()? {
        return Ok(());
    }
    rename(from, to)
}

fn copy_existing(from: &Path, to: &Path) -> io::Result<()> {
    if !from.try_exists()? {
        return Ok(());
    }
    if !from.is_dir() {
        create_parent(to)?;
        return fs::copy(from, to).map(drop);
    }
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        copy_existing(&entry.path(), &to.join(entry.file_name()))?;
    }
    Ok(())
}

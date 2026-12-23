//! Копіювання файлів і тек частинами: з поступом і можливістю зупинити.
//!
//! Копія файла має час, права й дані оригіналу, копія теки — її час. Посилання
//! розкриваються: копіюється те, до чого вони ведуть. Копія, що не вдалася чи яку скасували,
//! прибирається, а те, що вже лежало на її місці, не зачіпається.

use std::fs::{self, File, FileTimes, Metadata};
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

use cv_core::cancel::Cancel;
use rustix::fs::{AtFlags, CWD, FallocateFlags, Mode, OFlags, fallocate, linkat, open};
use rustix::io::Errno;

use crate::contents::Copied;
use crate::disk::{is_taken, remove, taken_or_io};
use crate::error::{Error, Result};

/// На швидкому SSD не повільніше, ніж копіювання ядром, а поступ і скасування ще плавні.
const BUFFER_SIZE: u64 = 1 << 20;
/// Дрібним файлам великий буфер ні до чого, а їх бувають десятки тисяч.
const SMALL_BUFFER_SIZE: u64 = 1 << 16;
/// Права нового файла до того, як їх обмежить umask.
const NEW_FILE_MODE: u32 = 0o666;

/// Кому розповідати про копіювання.
pub trait CopyProgress {
    /// Починається цей файл.
    fn file_started(&mut self, path: &Path);
    /// Скопійовано ще стільки байтів.
    fn copied(&mut self, bytes: u64);
}

/// Нікому.
impl CopyProgress for () {
    fn file_started(&mut self, _: &Path) {}
    fn copied(&mut self, _: u64) {}
}

/// Теки, в яких зараз іде обхід, від зовнішньої до внутрішньої. Обхід розкриває посилання,
/// тож без цього посилання на одну з них водило б його по колу.
#[derive(Default)]
pub(crate) struct OpenFolders(Vec<(u64, u64)>);

impl OpenFolders {
    /// Заходить у теку `path`.
    pub(crate) fn enter(&mut self, path: &Path, data: &Metadata) -> Result<()> {
        let folder = (data.dev(), data.ino());
        if self.0.contains(&folder) {
            return Err(Error::LinkLoop(path.to_owned()));
        }
        self.0.push(folder);
        Ok(())
    }

    /// Виходить з останньої теки.
    pub(crate) fn leave(&mut self) {
        self.0.pop();
    }
}

/// Скільки байтів перенесе копіювання файла чи теки. Чого не прочитати, те не рахується;
/// скасований підрахунок віддає те, що встиг.
#[must_use]
pub fn data_size(path: &Path, cancel: &Cancel) -> u64 {
    count_data(path, cancel, &mut OpenFolders::default())
}

fn count_data(path: &Path, cancel: &Cancel, open: &mut OpenFolders) -> u64 {
    let Ok(data) = path.metadata() else {
        return 0;
    };
    if !data.is_dir() {
        return data.len();
    }
    if cancel.is_cancelled() || open.enter(path, &data).is_err() {
        return 0;
    }
    let size = fs::read_dir(path).map_or(0, |entries| {
        entries
            .flatten()
            .map(|entry| count_data(&entry.path(), cancel, open))
            .sum()
    });
    open.leave();
    size
}

/// Копіює файл або теку з усім вмістом на вільне місце `to`. Повертає, що саме скопійовано.
///
/// # Errors
///
/// Попросили зупинитися, місце зайняте або помилка диска; копії тоді немає.
pub fn copy(
    from: &Path,
    to: &Path,
    progress: &mut dyn CopyProgress,
    cancel: &Cancel,
) -> Result<Copied> {
    if is_taken(to) {
        return Err(Error::AlreadyExists(to.to_owned()));
    }
    let mut copier = Copier::new(from, progress, cancel);
    copier.copy(from, to)?;
    Ok(copier.copied)
}

/// Копіює файл на місце іншого. Поки копіюються дані, старий лишається на місці; `make_room`
/// видаляє його, коли копія вже готова.
///
/// Де файлова система не вміє тримати файл без назви (FAT, NTFS, мережеві), місце звільняється
/// до копіювання, щойно видно, що оригінал читається.
pub(crate) fn copy_over(
    from: &Path,
    to: &Path,
    progress: &mut dyn CopyProgress,
    cancel: &Cancel,
    make_room: impl FnOnce() -> Result<()>,
) -> Result<Copied> {
    cancel.check()?;
    let mut copier = Copier::new(from, progress, cancel);
    // Відкриття каналу чекало б на того, хто в нього пише.
    if !copier.look_at(from)?.is_file() {
        return Err(Error::NotAFile(from.to_owned()));
    }
    let source = File::open(from).map_err(Error::io(from))?;
    let directory = to.parent().unwrap_or(to);
    let flags = OFlags::TMPFILE | OFlags::WRONLY | OFlags::CLOEXEC;
    match open(directory, flags, Mode::from_raw_mode(NEW_FILE_MODE)) {
        Ok(target) => {
            let target = File::from(target);
            copier.fill(&source, &target, from, to)?;
            make_room()?;
            // Єдиний спосіб дати назву такому файлові без особливих прав.
            let unnamed = format!("/proc/self/fd/{}", target.as_raw_fd());
            linkat(CWD, unnamed, CWD, to, AtFlags::SYMLINK_FOLLOW)
                .map_err(|error| taken_or_io(to, error.into()))?;
        }
        Err(Errno::OPNOTSUPP | Errno::ISDIR | Errno::INVAL | Errno::NOENT) => {
            make_room()?;
            copier.copy_opened(&source, from, to)?;
        }
        Err(error) => return Err(Error::Io(to.to_owned(), error.into())),
    }
    Ok(copier.copied)
}

/// Друга половина перенесення на інший том: видаляє з оригіналу те, що скопійовано. Якщо
/// лишилося щось іще, це помилка; тека тоді могла видалитися частково.
pub(crate) fn delete_original(copied: &Copied, from: &Path, to: &Path) -> Result<()> {
    let error = match copied.delete_original(from) {
        Ok(true) => return Ok(()),
        Ok(false) => None,
        Err(error) => Some(error),
    };
    Err(Error::OriginalLeft {
        from: from.to_owned(),
        to: to.to_owned(),
        error,
    })
}

struct Copier<'a> {
    /// Що копіюється.
    root: &'a Path,
    copied: Copied,
    progress: &'a mut dyn CopyProgress,
    cancel: &'a Cancel,
    buffer: Vec<u8>,
    open: OpenFolders,
}

impl<'a> Copier<'a> {
    fn new(root: &'a Path, progress: &'a mut dyn CopyProgress, cancel: &'a Cancel) -> Self {
        Self {
            root,
            copied: Copied::default(),
            progress,
            cancel,
            buffer: Vec::new(),
            open: OpenFolders::default(),
        }
    }

    /// Запам'ятовує елемент таким, яким він є до читання, і каже, що копіювати: посилання
    /// розкривається.
    fn look_at(&mut self, path: &Path) -> Result<Metadata> {
        let data = path.symlink_metadata().map_err(Error::io(path))?;
        let relative = path.strip_prefix(self.root).unwrap_or(path);
        self.copied.add(relative, &data);
        if data.is_symlink() {
            path.metadata().map_err(Error::io(path))
        } else {
            Ok(data)
        }
    }

    fn copy(&mut self, from: &Path, to: &Path) -> Result<()> {
        self.cancel.check()?;
        let data = self.look_at(from)?;
        if data.is_dir() {
            self.open.enter(from, &data)?;
            fs::create_dir(to).map_err(|error| taken_or_io(to, error))?;
            let copied = self.copy_contents(from, to, &data);
            self.open.leave();
            clean_up(copied, to)
        } else if data.is_file() {
            let source = File::open(from).map_err(Error::io(from))?;
            self.copy_opened(&source, from, to)
        } else {
            // Читання каналу чекало б на того, хто в нього пише.
            Err(Error::NotAFile(from.to_owned()))
        }
    }

    fn copy_contents(&mut self, from: &Path, to: &Path, data: &Metadata) -> Result<()> {
        for entry in fs::read_dir(from).map_err(Error::io(from))? {
            let entry = entry.map_err(Error::io(from))?;
            self.copy(&entry.path(), &to.join(entry.file_name()))?;
        }
        // Після вмісту: його запис змінив би час теки. Не кожен том його тримає.
        if let (Ok(modified), Ok(directory)) = (data.modified(), File::open(to)) {
            let _ = directory.set_modified(modified);
        }
        Ok(())
    }

    fn copy_opened(&mut self, source: &File, from: &Path, to: &Path) -> Result<()> {
        let target = File::create_new(to).map_err(|error| taken_or_io(to, error))?;
        let copied = self.fill(source, &target, from, to);
        drop(target);
        clean_up(copied, to)
    }

    /// Робить новий порожній файл копією: дані, час і права.
    fn fill(&mut self, source: &File, target: &File, from: &Path, to: &Path) -> Result<()> {
        self.progress.file_started(from);
        let data = source.metadata().map_err(Error::io(from))?;
        self.copy_data(source, target, &data, from, to)?;
        copy_properties(&data, target);
        Ok(())
    }

    fn copy_data(
        &mut self,
        source: &File,
        mut target: &File,
        data: &Metadata,
        from: &Path,
        to: &Path,
    ) -> Result<()> {
        // Місце береться одразу: якщо його бракує, про це краще дізнатися до копіювання.
        if data.len() > 0
            && let Err(error @ (Errno::NOSPC | Errno::DQUOT | Errno::FBIG)) =
                fallocate(target, FallocateFlags::empty(), 0, data.len())
        {
            return Err(Error::Io(to.to_owned(), error.into()));
        }

        let buffer = &mut self.buffer;
        let size = read_chunks(source, from, buffer, self.progress, self.cancel, |chunk| {
            target.write_all(chunk).map_err(Error::io(to))
        })?;
        // Оригінал міг скоротитися, поки копіювався: зайвого місця в кінці бути не має.
        if size < data.len() {
            target.set_len(size).map_err(Error::io(to))?;
        }
        Ok(())
    }
}

/// Віддає вміст файла частинами й повертає, скільки в ньому було байтів.
pub(crate) fn read_chunks(
    mut source: &File,
    path: &Path,
    buffer: &mut Vec<u8>,
    progress: &mut dyn CopyProgress,
    cancel: &Cancel,
    mut write: impl FnMut(&[u8]) -> Result<()>,
) -> Result<u64> {
    let size = source.metadata().map_err(Error::io(path))?.len();
    let size = size.clamp(SMALL_BUFFER_SIZE, BUFFER_SIZE);
    if (buffer.len() as u64) < size {
        buffer.resize(usize::try_from(size).unwrap_or(usize::MAX), 0);
    }
    let mut total = 0;
    loop {
        let read = source.read(buffer).map_err(Error::io(path))?;
        if read == 0 {
            return Ok(total);
        }
        cancel.check()?;
        write(&buffer[..read])?;
        total += read as u64;
        progress.copied(read as u64);
    }
}

/// Час і права оригіналу. Том, що їх не тримає (FAT), копії не заважає.
fn copy_properties(data: &Metadata, target: &File) {
    if let (Ok(accessed), Ok(modified)) = (data.accessed(), data.modified()) {
        let times = FileTimes::new()
            .set_accessed(accessed)
            .set_modified(modified);
        let _ = target.set_times(times);
    }
    let _ = target.set_permissions(data.permissions());
}

/// Недокопійоване створили ми самі, тож його можна прибрати. Що не прибереться, те покаже
/// звичайне оновлення списку.
fn clean_up(copied: Result<()>, to: &Path) -> Result<()> {
    if copied.is_err() {
        let _ = remove(to);
    }
    copied
}

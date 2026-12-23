//! Прості зміни на диску. Жодна з них нічого не перезаписує: що робити з однойменним
//! елементом, вирішує той, хто викликає.

use std::fs::{self, File, Permissions};
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::Path;

use cv_core::path::{self, INVALID_NAME_CHARS};
use rustix::fs::{AtFlags, CWD, RenameFlags, StatxFlags, renameat_with, statx};
use rustix::io::Errno;

use crate::error::{Error, Result};

/// Права власника на теку: читати, змінювати й заходити.
const OWNER_ALL: u32 = 0o700;
/// Виконувати з правами власника чи групи файла, а не того, хто запустив.
const SET_ID: u32 = 0o6000;

/// Чи може так називатися файл або тека.
#[must_use]
pub fn is_valid_name(name: &str) -> bool {
    !name.trim().is_empty() && name != "." && name != ".." && !name.contains(INVALID_NAME_CHARS)
}

/// Шлях нового елемента, якщо його можна так назвати.
pub(crate) fn new_path(directory: &str, name: &str) -> Result<String> {
    if is_valid_name(name) {
        Ok(path::combine(directory, name))
    } else {
        Err(Error::InvalidName(name.to_owned()))
    }
}

/// Створює порожній файл.
///
/// # Errors
///
/// Щось уже є за цим шляхом або помилка диска.
pub fn create_file(path: &Path) -> Result<()> {
    File::create_new(path)
        .map(drop)
        .map_err(|error| taken_or_io(path, error))
}

/// Створює порожню теку.
///
/// # Errors
///
/// Щось уже є за цим шляхом або помилка диска.
pub fn create_directory(path: &Path) -> Result<()> {
    fs::create_dir(path).map_err(|error| taken_or_io(path, error))
}

/// Перейменовує або переносить у межах тому. Де регістр назв не важить (FAT, exFAT), назва, що
/// відрізняється лише ним, зайнята самим елементом: система такого перейменування не робить.
///
/// # Errors
///
/// Нове місце зайняте або помилка диска.
pub fn rename(from: &Path, to: &Path) -> Result<()> {
    if from == to {
        return Ok(());
    }
    match renameat_with(CWD, from, CWD, to, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(()),
        // Не кожна файлова система вміє не заміняти (NTFS, мережеві): тоді перевіряємо самі.
        Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) if !is_taken(to) => {
            fs::rename(from, to).map_err(Error::io(from))
        }
        Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP | Errno::EXIST) => {
            Err(Error::AlreadyExists(to.to_owned()))
        }
        Err(error) => Err(Error::Io(from.to_owned(), error.into())),
    }
}

/// Ставить файл на місце іншого: на цьому місці завжди або старий файл, або новий.
pub(crate) fn replace(from: &Path, to: &Path) -> Result<()> {
    fs::rename(from, to).map_err(Error::io(from))?;
    // Дві назви одного файла: такі система лишає обидві.
    if is_taken(from) {
        fs::remove_file(from).map_err(Error::io(from))?;
    }
    Ok(())
}

/// Видаляє назавжди файл чи посилання або, якщо `is_directory`, теку з усім вмістом. Якщо там
/// щось іншого роду, це помилка: на місце файла тим часом могли покласти теку.
///
/// # Errors
///
/// Елемента немає, він іншого роду або помилка диска; тека тоді могла видалитися частково.
pub fn delete(path: &Path, is_directory: bool) -> Result<()> {
    if is_directory {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
    .map_err(Error::io(path))
}

/// Чи лежить за цим шляхом сама тека, а не посилання на неї.
pub(crate) fn is_directory(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|data| data.is_dir())
}

/// Видаляє теку, якщо вона порожня. `false` — щось у ній є.
pub(crate) fn remove_if_empty(directory: &Path) -> io::Result<bool> {
    match fs::remove_dir(directory) {
        Ok(()) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::DirectoryNotEmpty => Ok(false),
        Err(error) => Err(error),
    }
}

/// Чи нічого немає у файлі або теці за цим шляхом.
pub(crate) fn is_empty(path: &Path) -> bool {
    path.symlink_metadata().is_ok_and(|data| {
        if data.is_dir() {
            fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_none())
        } else {
            data.is_file() && data.len() == 0
        }
    })
}

pub(crate) fn remove(path: &Path) -> io::Result<()> {
    if is_directory(path) {
        fs::remove_dir_all(path)
    } else {
        fs::remove_file(path)
    }
}

/// Робить розпаковану теку звичайною: власник може змінювати й видаляти все, що в ній, а
/// програми з архіву не працюють з правами того, хто його розпакував.
pub(crate) fn tame(directory: &Path) -> io::Result<()> {
    let mode = directory.symlink_metadata()?.mode();
    if mode & OWNER_ALL != OWNER_ALL {
        fs::set_permissions(directory, Permissions::from_mode(mode | OWNER_ALL))?;
    }
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        let data = path.symlink_metadata()?;
        if data.is_dir() {
            tame(&path)?;
        } else if data.is_file() && data.mode() & SET_ID != 0 {
            fs::set_permissions(&path, Permissions::from_mode(data.mode() & !SET_ID))?;
        }
    }
    Ok(())
}

/// Чи є щось за цим шляхом, хоч би й посилання в нікуди.
#[must_use]
pub fn is_taken(path: &Path) -> bool {
    path.symlink_metadata().is_ok()
}

/// Чи перенесеться елемент у цю теку лише копіюванням і видаленням оригіналу: вона на іншому
/// томі. Самої теки може ще не бути: важить найближча над нею, що вже є.
///
/// Звідки елемент, каже тека, у якій він лежить: сам він може бути місцем, куди підключено
/// інший том, а перейменування не має переносити вміст того тому.
#[must_use]
pub fn is_on_other_volume(path: &Path, directory: &Path) -> bool {
    let from = path.parent().and_then(volume);
    let to = directory.ancestors().find_map(volume);
    from.is_some() && to.is_some() && from != to
}

/// Том, на якому лежить тека, разом із місцем, де його підключено: через межу між двома
/// такими місцями система не перейменовує, навіть якщо том той самий.
fn volume(directory: &Path) -> Option<(u32, u32, u64)> {
    let data = statx(CWD, directory, AtFlags::empty(), StatxFlags::MNT_ID).ok()?;
    Some((data.stx_dev_major, data.stx_dev_minor, data.stx_mnt_id))
}

/// Чи це той самий елемент під двома шляхами.
pub(crate) fn is_same(first: &Path, second: &Path) -> bool {
    let (Ok(first), Ok(second)) = (first.symlink_metadata(), second.symlink_metadata()) else {
        return false;
    };
    (first.dev(), first.ino()) == (second.dev(), second.ino())
}

pub(crate) fn taken_or_io(path: &Path, error: io::Error) -> Error {
    if error.kind() == io::ErrorKind::AlreadyExists {
        Error::AlreadyExists(path.to_owned())
    } else {
        Error::Io(path.to_owned(), error)
    }
}

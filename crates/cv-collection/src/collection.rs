//! Відкрита колекція: індекс, кеш мініатюр і аватарок.
//!
//! Індекс міняється лише після успішної зміни на диску ([`crate::operation::Operation`]) і
//! звіркою з диском ([`crate::host::Host::sync`]); мініатюри й `p_hash` потрапляють у колекцію
//! через [`Collection::commit_media`].

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, SystemTime};

use cv_core::cancel::Cancel;
use rusqlite::Connection;

use crate::cache::Cache;
use crate::database::{BulkDatabase, Database};
use crate::element::{self, Element};
use crate::error::{Error, Result};
use crate::index::{Disk, Indexer, Step};
use crate::journal::{self, Journal, Pending};
use crate::lock;
use crate::place::Place;
use crate::search::Search;
use crate::tags;

/// Скільки результати сканування чекають, щоб записатися разом: транзакція на кожен файл
/// займала б більше часу, ніж саме сканування.
const FLUSH_DELAY: Duration = Duration::from_millis(500);

/// Відкрита колекція. Відкриває й закриває її [`crate::host::Host`].
#[derive(Debug)]
pub struct Collection {
    place: Place,
    cache: Cache,
    with_hidden: AtomicBool,
    /// Зміни індексу й кешу ідуть по одній; береться раніше за `database`.
    writer: Mutex<Writer>,
    /// `None` — колекцію закрито.
    database: Mutex<Option<Database>>,
    journal: Journal,
}

/// Пораховане під час сканування, що ще не записано.
#[derive(Debug, Default)]
struct Writer {
    p_hashes: Vec<(String, i64)>,
    is_flush_scheduled: bool,
    is_closed: bool,
}

/// Розмір і час зміни файла: за ними видно, що за шляхом досі той самий файл.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    size: u64,
    modified: SystemTime,
}

impl FileStamp {
    /// `None` — файла за цим шляхом немає.
    #[must_use]
    pub fn of(path: &Path) -> Option<Self> {
        let data = path.metadata().ok().filter(fs::Metadata::is_file)?;
        Some(Self {
            size: data.len(),
            modified: data.modified().ok()?,
        })
    }
}

impl Collection {
    /// Відкриває колекцію в теці `root`; нову спершу індексує.
    pub(crate) fn open(
        root: &str,
        with_hidden: bool,
        cancel: &Cancel,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Self> {
        let place = Place::new(root);
        // Інакше службова тека створила б і корінь, якого немає.
        if !Path::new(place.root()).is_dir() {
            return Err(Error::UnreadableRoot);
        }
        let cache = Cache::prepare(place.root())?;
        let path = cache.database();
        if !path.try_exists()? {
            build(
                &path,
                &Disk::new(place.root(), with_hidden),
                cancel,
                progress,
            )?;
        }

        let database = Database::open(&path)?;
        Ok(Self {
            journal: Journal::open(database.connection())?,
            database: Mutex::new(Some(database)),
            place,
            cache,
            with_hidden: AtomicBool::new(with_hidden),
            writer: Mutex::default(),
        })
    }

    /// Записує все, що чекало, і закриває базу. Викликати, коли жоден крок не триває.
    pub(crate) fn close(&self) -> Result<()> {
        let mut writer = lock(&self.writer);
        self.write_scan_results(&mut writer);
        writer.is_closed = true;

        // Операції, що скінчилися, записані: їхні рядки журналу більше не потрібні.
        let finished = self.journal.take_finished();
        if !finished.is_empty()
            && let Err(error) = self.transaction(|database| journal::forget(database, &finished))
        {
            log::error!("Failed to clear the journal of the collection: {error}");
        }
        lock(&self.database).take().map_or(Ok(()), Database::close)
    }

    /// Де лежить колекція.
    #[must_use]
    pub fn place(&self) -> &Place {
        &self.place
    }

    /// Чи індексувати відтепер приховані файли.
    pub fn set_with_hidden(&self, with_hidden: bool) {
        self.with_hidden.store(with_hidden, Ordering::Relaxed);
    }

    /// Де лежить мініатюра файла; `None` — файл поза колекцією. Її самої може ще не бути.
    #[must_use]
    pub fn thumbnail(&self, path: &str) -> Option<PathBuf> {
        self.place
            .relative_element(path)
            .map(|relative| self.cache.thumbnail(&relative))
    }

    /// Де лежить аватарка обличчя. Її самої може ще не бути.
    #[must_use]
    pub fn avatar(&self, face: i64) -> PathBuf {
        self.cache.avatar(face)
    }

    /// Чи є мініатюра файла. Порожня не рахується: такою вона буває після втрати живлення.
    pub(crate) fn has_thumbnail(&self, path: &str) -> bool {
        self.thumbnail(path)
            .and_then(|thumbnail| thumbnail.metadata().ok())
            .is_some_and(|data| data.len() > 0)
    }

    /// Шлях теки в індексі; тека-посилання — це тека, до якої воно веде. Посилання за межі
    /// колекції лишається собою: в індексі під ним нічого немає.
    pub(crate) fn folder(&self, directory: &str) -> Result<String> {
        self.place
            .relative(&self.place.real_path(directory))
            .ok_or_else(|| Error::Outside(directory.to_owned()))
    }

    // ---- Читання ----

    /// Те саме, що [`Collection::read`], але бачить і щойно пораховані `p_hash`.
    pub(crate) fn read_current<T>(
        &self,
        read: impl FnOnce(&Connection) -> rusqlite::Result<T>,
    ) -> Result<T> {
        self.flush_scan_results();
        self.read(read)
    }

    fn read<T>(&self, read: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T> {
        let database = lock(&self.database);
        let database = database.as_ref().ok_or(Error::Closed)?;
        Ok(read(database.connection())?)
    }

    /// Шукає в індексі. Диск не перевіряється.
    ///
    /// # Errors
    ///
    /// Колекцію закрито або помилка `SQLite`.
    pub fn search(&self, search: &Search<'_>) -> Result<Vec<Element>> {
        self.read_current(|connection| search.run(connection))
    }

    /// Елемент за його справжнім шляхом у колекції.
    ///
    /// # Errors
    ///
    /// Колекцію закрито або помилка `SQLite`.
    pub fn find(&self, path: &str) -> Result<Option<Element>> {
        let Some(relative) = self.place.relative_element(path) else {
            return Ok(None);
        };
        let mut writer = lock(&self.writer);
        if writer.p_hashes.iter().any(|(path, _)| *path == relative) {
            self.write_scan_results(&mut writer);
        }
        drop(writer);
        self.read(|connection| Element::find(connection, &relative))
    }

    /// Теги, які має хоч один елемент, у порядку [`tags::used_tags`].
    ///
    /// # Errors
    ///
    /// Колекцію закрито або помилка `SQLite`.
    pub fn used_tags(&self) -> Result<Vec<String>> {
        self.read(tags::used_tags)
    }

    /// Користувач призначив ці теги файлам: у підказках вони стануть першими.
    ///
    /// # Errors
    ///
    /// Колекцію закрито або помилка `SQLite`.
    pub fn mark_tags_used(&self, names: &[&str]) -> Result<()> {
        self.transaction(|database| tags::mark_tags_used(database, names))
    }

    // ---- Запис ----

    /// Записи, які не міняють індекс, однією транзакцією.
    fn transaction<T>(&self, change: impl FnOnce(&Connection) -> rusqlite::Result<T>) -> Result<T> {
        let mut database = lock(&self.database);
        let database = database.as_mut().ok_or(Error::Closed)?;
        let transaction = database.connection_mut().transaction()?;
        let result = change(&transaction)?;
        transaction.commit()?;
        Ok(result)
    }

    /// Зміна індексу однією транзакцією, а після неї — файлів кешу.
    ///
    /// Пораховане раніше записується перед нею: воно прив'язане до шляхів, які зміна може
    /// перенести.
    fn write<T>(&self, change: impl FnOnce(&mut Indexer<'_>) -> Result<T>) -> Result<T> {
        let mut writer = lock(&self.writer);
        self.write_scan_results(&mut writer);

        let disk = Disk::new(self.place.root(), self.with_hidden.load(Ordering::Relaxed));
        let (result, changes) = {
            let mut database = lock(&self.database);
            let database = database.as_mut().ok_or(Error::Closed)?;
            let mut indexer = Indexer::begin(database.connection_mut(), &disk)?;
            let result = change(&mut indexer)?;
            (result, indexer.commit()?)
        };
        self.cache.apply(&changes);
        Ok(result)
    }

    /// Окремою транзакцією, щоб невдала зміна не забрала з собою пораховане для інших файлів.
    /// Чого записати не вдалося, те порахується знову: лишати його не можна, бо шляхи далі
    /// можуть дістатися іншим файлам.
    fn write_scan_results(&self, writer: &mut Writer) {
        if writer.p_hashes.is_empty() {
            return;
        }
        let p_hashes = std::mem::take(&mut writer.p_hashes);
        let written = self.transaction(|database| element::set_p_hashes(database, &p_hashes));
        if let Err(error) = written {
            log::error!("Failed to write the pending p_hash values: {error}");
        }
    }

    /// Записує все пораховане, що ще чекає.
    pub fn flush_scan_results(&self) {
        self.write_scan_results(&mut lock(&self.writer));
    }

    /// Кладе готову мініатюру в кеш, а `p_hash` в індекс, лише якщо за шляхом досі той самий
    /// файл, з якого їх рахували. Файл, перейменований чи видалений посеред роботи, не лишить
    /// мініатюру за старим шляхом і не віддасть її іншому, що зайняв його назву.
    ///
    /// `thumbnail` — вміст файла мініатюри. Каже, чи прийнято результат.
    ///
    /// # Errors
    ///
    /// Мініатюру не вдалося записати; тоді й `p_hash` не записується.
    pub fn commit_media(
        self: &Arc<Self>,
        path: &str,
        stamp: FileStamp,
        thumbnail: Option<&[u8]>,
        p_hash: Option<i64>,
    ) -> io::Result<bool> {
        // До замка: запис на диск не має затримувати решту змін.
        let thumbnail = thumbnail
            .map(|thumbnail| self.cache.write_temporary(thumbnail))
            .transpose()?;
        let mut writer = lock(&self.writer);
        if writer.is_closed || FileStamp::of(Path::new(path)) != Some(stamp) {
            return Ok(false);
        }
        let Some(relative) = self.place.relative_element(path) else {
            return Ok(false);
        };

        if let Some(thumbnail) = thumbnail {
            self.cache.put_thumbnail(thumbnail, &relative)?;
        }
        if let Some(p_hash) = p_hash {
            writer.p_hashes.push((relative, p_hash));
            self.schedule_flush(&mut writer);
        }
        Ok(true)
    }

    fn schedule_flush(self: &Arc<Self>, writer: &mut Writer) {
        if writer.is_flush_scheduled {
            return;
        }
        // Закритої колекції цей потік не тримає.
        let collection = Arc::downgrade(self);
        let spawned = thread::Builder::new()
            .name("scan-results".to_owned())
            .spawn(move || {
                thread::sleep(FLUSH_DELAY);
                if let Some(collection) = collection.upgrade() {
                    let mut writer = lock(&collection.writer);
                    writer.is_flush_scheduled = false;
                    collection.write_scan_results(&mut writer);
                }
            });
        match spawned {
            Ok(_) => writer.is_flush_scheduled = true,
            // Запише наступна зміна, пошук або закриття колекції.
            Err(error) => log::error!("Failed to schedule writing p_hash values: {error}"),
        }
    }

    // ---- Звіти про зміни на диску ----
    //
    // Диск уже змінено, тож помилка тут нічого не скасовує: зачеплені шляхи звіряються з
    // диском, а вона йде в журнал програми. Шляхи — від кореня колекції. Кожен звіт каже, чи
    // індекс тепер відповідає диску; якщо ні, рядки операції мають лишитися в журналі.

    /// Елементи з'явилися на диску.
    pub(crate) fn created(&self, relatives: &[String]) -> bool {
        self.reconcile_all(relatives, Step::Created)
    }

    /// Елементи зникли з диска. Їхні мініатюри й обличчя видаляються назавжди.
    pub(crate) fn deleted(&self, relatives: &[String]) -> bool {
        if relatives.is_empty() {
            return true;
        }
        match self.write(|indexer| indexer.delete(relatives)) {
            Ok(()) => true,
            Err(error) => {
                log::error!("Failed to record deleted files: {error}");
                self.reconcile_all(relatives, Step::Whole)
            }
        }
    }

    /// Елемент скопійовано; `from` — `None`, якщо оригінал поза колекцією.
    pub(crate) fn copied(&self, from: Option<&str>, to: &str) -> bool {
        let written = self.write(|indexer| {
            let unreadable = indexer.reconcile(to, Step::Created)?;
            if let Some(from) = from
                && indexer.kind_on_disk(to).is_some()
            {
                indexer.copy_media_data(from, to)?;
            }
            Ok(unreadable.is_empty())
        });
        written.unwrap_or_else(|error| {
            log::error!("Failed to record a copy: {error}");
            self.created(&[to.to_owned()])
        })
    }

    /// Елемент перейменовано або перенесено; `None` — місце поза колекцією.
    pub(crate) fn moved(&self, from: Option<&str>, to: Option<&str>) -> bool {
        let (from, to) = match (from, to) {
            (Some(from), Some(to)) => (from, to),
            (None, Some(to)) => return self.created(&[to.to_owned()]),
            (Some(from), None) => return self.deleted(&[from.to_owned()]),
            (None, None) => return true,
        };
        // Двічі: перенесений запис лишає обличчя, людей і рішення користувача, а видалений і
        // доданий знову — ні.
        for _ in 0..2 {
            match self.write(|indexer| record_move(indexer, from, to)) {
                Ok(is_recorded) => return is_recorded,
                Err(error) => log::error!("Failed to record a move: {error}"),
            }
        }
        let is_gone = self.reconcile_all(&[from.to_owned()], Step::Whole);
        self.created(&[to.to_owned()]) && is_gone
    }

    /// Звіряє з диском шляхи кроків, про які невідомо, чи вони щось устигли. Каже, чи вдалося
    /// звірити все.
    pub(crate) fn reconcile(&self, changes: &[Pending]) -> bool {
        let mut is_complete = true;
        for (partly, step) in [(false, Step::Whole), (true, Step::Partly)] {
            let relatives: Vec<String> = changes
                .iter()
                .filter(|change| change.partly == partly)
                .map(|change| change.path.clone())
                .collect();
            is_complete &= self.reconcile_all(&relatives, step);
        }
        is_complete
    }

    fn reconcile_all(&self, relatives: &[String], step: Step) -> bool {
        if relatives.is_empty() {
            return true;
        }
        match self.write(|indexer| indexer.reconcile_all(relatives, step)) {
            Ok(unreadable) => unreadable.is_empty(),
            Err(error) if relatives.len() == 1 => {
                log::error!("Failed to reconcile \"{}\": {error}", relatives[0]);
                false
            }
            Err(error) => {
                // Один шлях, що не записується, не має забрати з собою решту.
                log::error!("Failed to reconcile files, trying them one by one: {error}");
                let mut is_complete = true;
                for relative in relatives {
                    is_complete &= self.reconcile_all(std::slice::from_ref(relative), step);
                }
                is_complete
            }
        }
    }

    /// Звіряє теку з диском на всю глибину; повертає шляхи тек, які не вдалося прочитати.
    pub(crate) fn sync(
        &self,
        directory: &str,
        cancel: &Cancel,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Vec<String>> {
        let relative = self.folder(directory)?;
        let unreadable = self.write(|indexer| indexer.sync(&relative, cancel, progress))?;
        Ok(unreadable
            .iter()
            .map(|relative| self.place.absolute(relative))
            .collect())
    }

    // ---- Журнал незавершених змін ----

    pub(crate) fn journal(&self) -> &Journal {
        &self.journal
    }

    /// Записує кроки, які операція ось-ось зробить. Не вдалося — операція однаково йде далі, а
    /// користувач дізнається про це через [`Collection::take_journal_failure`].
    pub(crate) fn record_pending(&self, operation: i64, changes: &[Pending]) {
        let finished = self.journal.take_finished();
        let written = self.transaction(|database| {
            journal::forget(database, &finished)?;
            journal::record(database, operation, changes)
        });
        if let Err(error) = written {
            log::error!("Failed to write the journal of the collection: {error}");
            self.journal.fail(finished);
        }
    }

    /// Чи не вдалося від часу попереднього запитання записати журнал. Тоді після збою треба
    /// самому звірити корінь колекції з диском (Ctrl+R), і про це варто сказати.
    pub fn take_journal_failure(&self) -> bool {
        self.journal.take_failure()
    }

    /// Звіряє з диском те, що лишилося від операцій, посеред яких програма закрилась.
    pub(crate) fn reconcile_pending(&self) -> Result<()> {
        let pending = self.read(journal::pending)?;
        // Чого звірити не вдалося, те лишається в журналі до наступного відкриття.
        if !pending.is_empty() && self.reconcile(&pending) {
            self.transaction(journal::clear)?;
        }
        Ok(())
    }
}

/// Каже, чи вдалося дізнатися, що тепер на диску.
fn record_move(indexer: &mut Indexer<'_>, from: &str, to: &str) -> Result<bool> {
    if let Some(kind) = indexer.kind_on_disk(to) {
        indexer.rename(from, to, kind)?;
        return Ok(true);
    }
    // На новому місці він не індексується, як-от прихований, або його не перевірити.
    let from = indexer.reconcile(from, Step::Whole)?;
    let to = indexer.reconcile(to, Step::Whole)?;
    Ok(from.is_empty() && to.is_empty())
}

/// Будує індекс нової колекції в тимчасовому файлі й лише після успіху дає йому робочу назву:
/// перервана побудова не лишає по собі бази.
fn build(path: &Path, disk: &Disk, cancel: &Cancel, progress: &mut dyn FnMut(u64)) -> Result<()> {
    let building = with_suffix(path, ".building");
    // Лишки перерваної побудови, а з журналу видаленої бази SQLite відновив би в новій старе.
    delete_database(&building)?;
    delete_database(path)?;

    let built = fill(&building, disk, cancel, progress)
        .and_then(|()| fs::rename(&building, path).map_err(Error::from));
    if built.is_err()
        && let Err(error) = delete_database(&building)
    {
        log::error!("Failed to delete an unfinished collection database: {error}");
    }
    built
}

fn fill(path: &Path, disk: &Disk, cancel: &Cancel, progress: &mut dyn FnMut(u64)) -> Result<()> {
    let mut database = BulkDatabase::create(path)?;
    let mut indexer = Indexer::begin(database.connection(), disk)?;
    let count = indexer.insert_all(cancel, progress)?;
    indexer.commit()?;
    progress(count);
    database.finish()
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    name.into()
}

fn delete_database(path: &Path) -> io::Result<()> {
    for suffix in ["", "-journal", "-wal", "-shm"] {
        match fs::remove_file(with_suffix(path, suffix)) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;

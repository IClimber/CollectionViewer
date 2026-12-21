//! Зміни індексу колекції: таблиць `elements`, `elements_tags` та облич на елементах.

mod disk;

use std::collections::HashMap;

use cv_core::cancel::{Cancel, Cancelled};
use cv_core::name::tags::remove_tags;
use cv_core::path;
use rusqlite::{Connection, Transaction, params};

use disk::State;
pub use disk::{Disk, SERVICE_DIRECTORY};

use crate::database::{resume_name_trigger, suspend_name_trigger};
use crate::element::{Element, ElementKind, IN_SUBTREE};
use crate::tags::TagIds;

/// Через скільки елементів казати про поступ.
const PROGRESS_STEP: u64 = 500;

/// Чому індекс не змінено.
#[derive(Debug)]
pub enum IndexError {
    /// Попросили зупинитися.
    Cancelled,
    /// Не вдалося прочитати саму теку нової колекції.
    UnreadableRoot,
    /// Помилка `SQLite`.
    Sqlite(rusqlite::Error),
}

impl std::fmt::Display for IndexError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => Cancelled.fmt(formatter),
            Self::UnreadableRoot => formatter.write_str("The collection folder cannot be read."),
            Self::Sqlite(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for IndexError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Cancelled | Self::UnreadableRoot => None,
            Self::Sqlite(error) => Some(error),
        }
    }
}

impl From<Cancelled> for IndexError {
    fn from(_: Cancelled) -> Self {
        Self::Cancelled
    }
}

impl From<rusqlite::Error> for IndexError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}

/// Результат зміни індексу.
pub type Result<T> = std::result::Result<T, IndexError>;

/// Що зробити з аватарками облич, коли транзакцію записано.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FaceChanges {
    /// Обличчя, яких уже немає.
    pub deleted: Vec<i64>,
    /// Обличчя й нові їхні копії.
    pub copied: Vec<(i64, i64)>,
    /// У фото з обличчями тепер інші шляхи.
    pub moved: bool,
}

/// Що дало звіряння з диском.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Synced {
    /// Видалені чи замінені елементи верхнього рівня: їхні мініатюри вже нічиї.
    pub removed: Vec<String>,
    /// Теки, які не вдалося прочитати: їхній вміст в індексі лишився, як був. Теки, під якими
    /// в індексі нічого немає (як-от `lost+found`), тут не згадуються.
    pub unreadable: Vec<String>,
}

/// Що крок файлової операції зробив із шляхом.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Переніс чи видалив цілком: вміст теки або весь на місці, або його немає.
    Whole,
    /// Міг змінити вміст теки частково.
    Partly,
    /// Створив, тож наявний запис застарів.
    Created,
}

/// Зміни індексу однією транзакцією: без [`Indexer::commit`] усе повертається, як було.
///
/// Шляхи — від кореня колекції; порожній — сам корінь.
#[derive(Debug)]
pub struct Indexer<'a> {
    transaction: Transaction<'a>,
    disk: &'a Disk,
    tags: TagIds,
    faces: FaceChanges,
    /// Чи триває [`Indexer::in_batch`].
    in_batch: bool,
    /// Тригер індексу назв знято, коли останнім був цей елемент.
    suspended_after: Option<i64>,
}

/// Поступ одного обходу диска й прохання його зупинити.
struct Watch<'a> {
    cancel: &'a Cancel,
    progress: &'a mut dyn FnMut(u64),
    count: u64,
}

impl<'a> Watch<'a> {
    fn new(cancel: &'a Cancel, progress: &'a mut dyn FnMut(u64)) -> Self {
        Self {
            cancel,
            progress,
            count: 0,
        }
    }

    fn next_element(&mut self) -> Result<()> {
        self.count += 1;
        if self.count.is_multiple_of(PROGRESS_STEP) {
            (self.progress)(self.count);
            self.cancel.check()?;
        }
        Ok(())
    }
}

impl<'a> Indexer<'a> {
    /// Починає транзакцію.
    pub fn begin(connection: &'a mut Connection, disk: &'a Disk) -> Result<Self> {
        let transaction = connection.transaction()?;
        Ok(Self {
            tags: TagIds::load(&transaction)?,
            transaction,
            disk,
            faces: FaceChanges::default(),
            in_batch: false,
            suspended_after: None,
        })
    }

    /// Записує всі зміни й каже, що сталося з обличчями.
    pub fn commit(mut self) -> Result<FaceChanges> {
        self.resume_name_index()?;
        self.transaction.commit()?;
        Ok(self.faces)
    }

    /// Наповнює порожній індекс нової колекції ([`crate::database::BulkDatabase`]) усім, що
    /// є на диску. Повертає кількість елементів.
    pub fn insert_all(&mut self, cancel: &Cancel, progress: &mut dyn FnMut(u64)) -> Result<u64> {
        let mut watch = Watch::new(cancel, progress);
        self.insert_tree("", None, &mut watch)?;
        Ok(watch.count)
    }

    /// Додає елемент (теку — з усім вмістом) замість усього, що було за цим шляхом.
    pub fn add(&mut self, relative: &str, kind: ElementKind) -> Result<()> {
        self.add_watched(relative, kind, &mut Watch::new(&Cancel::new(), &mut |_| ()))
    }

    fn add_watched(
        &mut self,
        relative: &str,
        kind: ElementKind,
        watch: &mut Watch<'_>,
    ) -> Result<()> {
        self.delete(&[relative])?;
        let parent = self.ensure_directories(path::parent(relative))?;
        let id = self.insert(relative, kind, parent)?;
        if kind == ElementKind::Directory {
            self.in_batch(|indexer| indexer.insert_tree(relative, Some(id), watch))?;
        }
        Ok(())
    }

    /// Видаляє елементи з усім, що під ними; каже, чи було що видаляти. Одним запитом на
    /// всі: кожен окремий ще й окремо оновлював би індекс назв.
    pub fn delete(&mut self, relatives: &[impl AsRef<str>]) -> Result<bool> {
        let mut ids: Vec<i64> = Vec::new();
        {
            let mut statement = self
                .transaction
                .prepare_cached(&format!("SELECT id FROM elements WHERE {IN_SUBTREE}"))?;
            for relative in relatives {
                for id in statement.query_map([relative.as_ref()], |row| row.get(0))? {
                    ids.push(id?);
                }
            }
        }
        if ids.is_empty() {
            return Ok(false);
        }
        self.resume_name_index()?;

        // Обличчя підуть разом з елементами (ON DELETE CASCADE), а аватарки й люди, в яких
        // не лишилось облич, — окремо.
        let ids = json(&ids);
        let faces: Vec<(i64, Option<i64>)> = self
            .transaction
            .prepare_cached(
                "SELECT id, person_id FROM faces
                 WHERE element_id IN (SELECT value FROM json_each(?))",
            )?
            .query_map([&ids], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        self.transaction.execute(
            "DELETE FROM elements WHERE id IN (SELECT value FROM json_each(?))",
            [&ids],
        )?;
        let persons: Vec<i64> = faces.iter().filter_map(|(_, person)| *person).collect();
        self.transaction.execute(
            "DELETE FROM persons WHERE id IN (SELECT value FROM json_each(?))
             AND NOT EXISTS (SELECT 1 FROM faces WHERE person_id = persons.id)",
            [json(&persons)],
        )?;
        self.faces.deleted.extend(faces.iter().map(|(id, _)| id));
        Ok(true)
    }

    /// Перейменування або перенесення в межах колекції.
    pub fn rename(&mut self, from: &str, to: &str, kind: ElementKind) -> Result<()> {
        if from == to {
            return Ok(());
        }
        // Застаріле на новому місці. Зі старим місцем разом, якщо воно було всередині нового.
        self.delete(&[to])?;
        let Some(element) = Element::find(&self.transaction, from)? else {
            // Старого запису немає: індексується те, що лежить на новому місці.
            return self.add(to, kind);
        };

        let parent = self.ensure_directories(path::parent(to))?;
        self.transaction
            .prepare_cached("UPDATE elements SET parent_id = ? WHERE id = ?")?
            .execute(params![parent, element.id])?;
        self.transaction
            .prepare_cached(&format!(
                "UPDATE elements SET full_path = ?2 || substr(full_path, length(?1) + 1)
                 WHERE {IN_SUBTREE}"
            ))?
            .execute([from, to])?;

        // Назва без тегів часто та сама, а кожен її запис оновлює індекс назв.
        let file_name = path::file_name(to);
        let name = remove_tags(file_name);
        if name != element.name {
            self.resume_name_index()?;
            self.transaction
                .prepare_cached("UPDATE elements SET name = ? WHERE id = ?")?
                .execute(params![name, element.id])?;
        }
        self.transaction
            .prepare_cached("DELETE FROM elements_tags WHERE element_id = ?")?
            .execute([element.id])?;
        self.tags.attach(&self.transaction, element.id, file_name)?;

        self.faces.moved |= self
            .transaction
            .prepare_cached(&format!(
                "SELECT 1 FROM elements e JOIN faces f ON f.element_id = e.id WHERE {IN_SUBTREE}"
            ))?
            .exists([to])?;
        Ok(())
    }

    /// Переносить на щойно додану копію те, що пораховано для оригіналу і його піддерева:
    /// `p_hash`, обличчя, людей на них і рішення користувача. Файли ті самі, тож рахувати
    /// заново нічого.
    pub fn copy_media_data(&mut self, from: &str, to: &str) -> Result<()> {
        if from.is_empty() || to.is_empty() || from == to {
            return Ok(());
        }

        // Шлях оригіналу — `from` і хвіст шляху копії після `to`.
        self.transaction.execute(
            &format!(
                "UPDATE elements SET (p_hash, faces_version) =
                     (SELECT s.p_hash, s.faces_version FROM elements s
                      WHERE s.full_path = ?2 || substr(elements.full_path, length(?1) + 1))
                 WHERE {IN_SUBTREE}"
            ),
            [to, from],
        )?;

        let copies: Vec<(i64, i64)> = self
            .transaction
            .prepare(&format!(
                "SELECT f.id, d.id FROM (SELECT id, full_path FROM elements WHERE {IN_SUBTREE}) d
                 JOIN elements s ON s.full_path = ?2 || substr(d.full_path, length(?1) + 1)
                 JOIN faces f ON f.element_id = s.id
                 ORDER BY f.id"
            ))?
            .query_map([to, from], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        for (face, element) in copies {
            let copy = self
                .transaction
                .prepare_cached(
                    "INSERT INTO faces (element_id, x, y, width, height, landmarks, score, size,
                                        vector, person_id, assigned_by)
                     SELECT ?, x, y, width, height, landmarks, score, size,
                            vector, person_id, assigned_by
                     FROM faces WHERE id = ?",
                )?
                .insert([element, face])?;
            self.transaction
                .prepare_cached(
                    "INSERT INTO face_rejections (face_id, person_id)
                     SELECT ?, person_id FROM face_rejections WHERE face_id = ?",
                )?
                .execute([copy, face])?;
            // Якщо обличчя чекає групування, то й копія чекає.
            self.transaction
                .prepare_cached(
                    "INSERT INTO faces_to_group (face_id)
                     SELECT ? WHERE EXISTS (SELECT 1 FROM faces_to_group WHERE face_id = ?)",
                )?
                .execute([copy, face])?;
            self.faces.copied.push((face, copy));
        }
        Ok(())
    }

    /// Звіряє з диском один шлях, який змінила операція, що не вдалася чи не записалась.
    ///
    /// Не вдалося перевірити — нічого не міняється. Немає або не індексується — записи
    /// видаляються. Є, а запису того самого типу немає або він застарів — додається з усім
    /// вмістом. Інакше запис лишається, а вміст теки звіряється, лише якщо крок міг змінити
    /// його частково.
    pub fn reconcile(&mut self, relative: &str, step: Step) -> Result<Synced> {
        let mut synced = Synced::default();
        if relative.is_empty() {
            return Ok(synced);
        }

        let on_disk = match self.disk.state(relative) {
            State::Unknown => return Ok(synced),
            State::Absent => None,
            State::Indexed(kind) => Some(kind),
        };
        if let Some(kind) = on_disk
            && step != Step::Created
            && Element::find(&self.transaction, relative)?.is_some_and(|known| known.kind == kind)
        {
            return if step == Step::Partly && kind == ElementKind::Directory {
                self.sync(relative, &Cancel::new(), &mut |_| ())
            } else {
                Ok(synced)
            };
        }

        if self.delete(&[relative])? {
            synced.removed.push(relative.to_owned());
        }
        if let Some(kind) = on_disk {
            self.add(relative, kind)?;
        }
        Ok(synced)
    }

    /// Звіряє індекс теки з диском на всю глибину.
    pub fn sync(
        &mut self,
        directory: &str,
        cancel: &Cancel,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Synced> {
        let mut synced = Synced::default();
        let state = self.disk.state(directory);
        if state == State::Unknown {
            if self.has_subtree(directory)? {
                synced.unreadable.push(directory.to_owned());
            }
            return Ok(synced);
        }

        let is_directory = state == State::Indexed(ElementKind::Directory);
        let known = Element::find(&self.transaction, directory)?
            .filter(|known| known.kind == ElementKind::Directory);
        let mut watch = Watch::new(cancel, progress);
        if is_directory && (directory.is_empty() || known.is_some()) {
            // Зниклі видаляються разом наприкінці, а не кожен окремо.
            let mut vanished = Vec::new();
            self.in_batch(|indexer| {
                let id = known.map(|known| known.id);
                indexer.sync_tree(directory, id, &mut watch, &mut synced, &mut vanished)
            })?;
            self.delete(&vanished)?;
            synced.removed.append(&mut vanished);
            return Ok(synced);
        }

        if self.delete(&[directory])? {
            synced.removed.push(directory.to_owned());
        }
        if is_directory {
            self.add_watched(directory, ElementKind::Directory, &mut watch)?;
        }
        Ok(synced)
    }

    fn sync_tree(
        &mut self,
        directory: &str,
        id: Option<i64>,
        watch: &mut Watch<'_>,
        synced: &mut Synced,
        vanished: &mut Vec<String>,
    ) -> Result<()> {
        let mut pending = vec![(directory.to_owned(), id)];
        while let Some((directory, id)) = pending.pop() {
            watch.cancel.check()?;
            let mut indexed = self.children(id)?;
            let Some(entries) = self.disk.list(&directory) else {
                if !indexed.is_empty() {
                    synced.unreadable.push(directory);
                }
                continue;
            };

            for (relative, kind) in entries {
                watch.next_element()?;
                match indexed.remove(&relative) {
                    Some((child, known)) if known == kind => {
                        if kind == ElementKind::Directory {
                            pending.push((relative, Some(child)));
                        }
                        continue;
                    }
                    Some(_) => {
                        // Файл став текою або навпаки.
                        self.delete(&[&relative])?;
                        synced.removed.push(relative.clone());
                    }
                    None => {}
                }
                let child = self.insert(&relative, kind, id)?;
                if kind == ElementKind::Directory {
                    self.insert_tree(&relative, Some(child), watch)?;
                }
            }
            vanished.extend(indexed.into_keys());
        }
        Ok(())
    }

    /// Додає вміст теки, яка сама вже в індексі. Вміст теки, що не прочиталася, невідомий,
    /// тож вона лишається порожньою; а непрочитаний корінь — помилка, а не порожня колекція.
    fn insert_tree(
        &mut self,
        directory: &str,
        id: Option<i64>,
        watch: &mut Watch<'_>,
    ) -> Result<()> {
        let mut pending = vec![(directory.to_owned(), id)];
        while let Some((directory, id)) = pending.pop() {
            watch.cancel.check()?;
            let Some(entries) = self.disk.list(&directory) else {
                if directory.is_empty() {
                    return Err(IndexError::UnreadableRoot);
                }
                continue;
            };
            for (relative, kind) in entries {
                let child = self.insert(&relative, kind, id)?;
                if kind == ElementKind::Directory {
                    pending.push((relative, Some(child)));
                }
                watch.next_element()?;
            }
        }
        Ok(())
    }

    /// Багато вставок поспіль: назви потрапляють в індекс назв одним запитом у кінці. Якщо
    /// вставок не було, база не міняється.
    fn in_batch(&mut self, change: impl FnOnce(&mut Self) -> Result<()>) -> Result<()> {
        self.in_batch = true;
        let result = change(self);
        self.in_batch = false;
        result?;
        self.resume_name_index()
    }

    /// Доводить індекс назв до таблиці. Обов'язково перед видаленням і зміною назви: їхні
    /// тригери прибирають з індексу назв старе, а воно вже має там бути.
    fn resume_name_index(&mut self) -> Result<()> {
        if let Some(last) = self.suspended_after.take() {
            resume_name_trigger(&self.transaction, last)?;
        }
        Ok(())
    }

    fn insert(&mut self, relative: &str, kind: ElementKind, parent: Option<i64>) -> Result<i64> {
        if self.in_batch && self.suspended_after.is_none() {
            self.suspended_after = Some(suspend_name_trigger(&self.transaction)?);
        }
        let file_name = path::file_name(relative);
        let id = self
            .transaction
            .prepare_cached(
                "INSERT INTO elements (parent_id, full_path, name, type) VALUES (?, ?, ?, ?)",
            )?
            .insert(params![parent, relative, remove_tags(file_name), kind])?;
        self.tags.attach(&self.transaction, id, file_name)?;
        Ok(id)
    }

    /// Id теки (`None` — корінь); відсутні теки ланцюжка додаються.
    fn ensure_directories(&mut self, directory: &str) -> Result<Option<i64>> {
        if directory.is_empty() {
            return Ok(None);
        }
        if let Some(element) = Element::find(&self.transaction, directory)? {
            return Ok(Some(element.id));
        }
        let parent = self.ensure_directories(path::parent(directory))?;
        self.insert(directory, ElementKind::Directory, parent)
            .map(Some)
    }

    fn children(&self, id: Option<i64>) -> Result<HashMap<String, (i64, ElementKind)>> {
        let children = self
            .transaction
            .prepare_cached("SELECT full_path, id, type FROM elements WHERE parent_id IS ?")?
            .query_map([id], |row| Ok((row.get(0)?, (row.get(1)?, row.get(2)?))))?
            .collect::<rusqlite::Result<_>>()?;
        Ok(children)
    }

    fn has_subtree(&self, relative: &str) -> Result<bool> {
        let exists = self
            .transaction
            .prepare_cached(&format!("SELECT 1 FROM elements WHERE {IN_SUBTREE}"))?
            .exists([relative])?;
        Ok(exists)
    }
}

/// Числа як масив JSON для `json_each`: так їх кількість у запиті не обмежена.
fn json(ids: &[i64]) -> String {
    serde_json::Value::from(ids).to_string()
}

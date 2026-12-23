//! Зміни індексу колекції: таблиць `elements`, `elements_tags` та облич на елементах.

mod disk;

use std::collections::HashMap;

use cv_core::cancel::Cancel;
use cv_core::name::tags::remove_tags;
use cv_core::path;
use rusqlite::{Connection, Transaction, params};

use disk::State;
pub use disk::{Disk, SERVICE_DIRECTORY};

use crate::database::{json, resume_name_trigger, suspend_name_trigger};
use crate::element::{Element, ElementKind, IN_SUBTREE};
use crate::error::{Error, Result};
use crate::tags::TagIds;

/// Через скільки елементів казати про поступ.
const PROGRESS_STEP: u64 = 500;

/// Що зробити з аватарками облич, коли транзакцію записано.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct FaceChanges {
    /// Обличчя, яких уже немає.
    pub deleted: Vec<i64>,
    /// Обличчя й нові їхні копії.
    pub copied: Vec<(i64, i64)>,
    /// У фото з обличчями тепер інші шляхи.
    pub moved: bool,
    /// Обличчя, знайдені скануванням, і їхні аватарки.
    pub written: Vec<(i64, Vec<u8>)>,
}

impl FaceChanges {
    pub(crate) fn is_empty(&self) -> bool {
        self.deleted.is_empty() && self.copied.is_empty() && !self.moved && self.written.is_empty()
    }
}

/// Що зробити з мініатюрами, коли транзакцію записано. Шлях теки означає мініатюри всього, що
/// в ній. Мініатюри за цим шляхом може й не бути.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ThumbnailChange {
    /// Елемента за цим шляхом немає або він інший.
    Delete(String),
    /// Елемент перенесено.
    Move(String, String),
    /// Елемент скопійовано.
    Copy(String, String),
}

/// Що зробити з файлами кешу, коли транзакцію записано.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CacheChanges {
    /// Мініатюри, у тому порядку, в якому мінявся індекс.
    pub thumbnails: Vec<ThumbnailChange>,
    /// Обличчя.
    pub faces: FaceChanges,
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
    /// Поставив на місце файла з цим записом інший. Якщо запис уже не той, його оновлено.
    Replaced(i64),
}

impl Step {
    /// Чи застарів цей запис, хоч на диску лежить елемент того самого типу.
    fn outdates(self, known: &Element) -> bool {
        match self {
            Self::Whole | Self::Partly => false,
            Self::Created => true,
            Self::Replaced(old) => known.id == old,
        }
    }
}

/// Зміни індексу однією транзакцією: без [`Indexer::commit`] усе повертається, як було.
///
/// Шляхи — від кореня колекції; порожній — сам корінь.
#[derive(Debug)]
pub struct Indexer<'a> {
    transaction: Transaction<'a>,
    disk: &'a Disk,
    tags: TagIds,
    changes: CacheChanges,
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
            transaction,
            disk,
            tags: TagIds::default(),
            changes: CacheChanges::default(),
            in_batch: false,
            suspended_after: None,
        })
    }

    /// Записує всі зміни й каже, що тепер зробити з файлами кешу.
    pub fn commit(mut self) -> Result<CacheChanges> {
        self.resume_name_index()?;
        self.transaction.commit()?;
        Ok(self.changes)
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
        self.delete(&[relative])?;
        self.insert_whole(relative, kind, &mut Watch::new(&Cancel::new(), &mut |_| ()))
    }

    /// Додає елемент з усім вмістом; за цим шляхом в індексі вже має нічого не бути.
    fn insert_whole(
        &mut self,
        relative: &str,
        kind: ElementKind,
        watch: &mut Watch<'_>,
    ) -> Result<()> {
        let parent = self.ensure_directories(path::parent(relative))?;
        let id = self.insert(relative, kind, parent)?;
        if kind == ElementKind::Directory {
            self.in_batch(|indexer| indexer.insert_tree(relative, Some(id), watch))?;
        }
        Ok(())
    }

    /// Видаляє елементи з усім, що під ними. Одним запитом на всі: кожен окремий ще й окремо
    /// оновлював би індекс назв.
    ///
    /// Мініатюри за цими шляхами вже нічиї, навіть якщо запису про елемент не було.
    pub fn delete(&mut self, relatives: &[impl AsRef<str>]) -> Result<()> {
        self.changes.thumbnails.extend(
            relatives
                .iter()
                .map(|relative| ThumbnailChange::Delete(relative.as_ref().to_owned())),
        );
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
            return Ok(());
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
        self.changes
            .faces
            .deleted
            .extend(faces.iter().map(|(id, _)| id));
        Ok(())
    }

    /// Перейменування або перенесення в межах колекції.
    pub fn rename(&mut self, from: &str, to: &str, kind: ElementKind) -> Result<()> {
        if from == to {
            return Ok(());
        }
        // Застаріле на новому місці. Зі старим місцем разом, якщо воно було всередині нового.
        self.delete(&[to])?;
        self.changes
            .thumbnails
            .push(ThumbnailChange::Move(from.to_owned(), to.to_owned()));
        let Some(element) = Element::find(&self.transaction, from)? else {
            // Старого запису немає: індексується те, що лежить на новому місці.
            return self.insert_whole(to, kind, &mut Watch::new(&Cancel::new(), &mut |_| ()));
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

        self.changes.faces.moved |= self
            .transaction
            .prepare_cached(&format!(
                "SELECT 1 FROM elements e JOIN faces f ON f.element_id = e.id WHERE {IN_SUBTREE}"
            ))?
            .exists([to])?;
        Ok(())
    }

    /// Дописує перенесення, яке на диску вже сталося, а в індекс не потрапило: елемента на
    /// старому місці немає, а на новому є. `false` — що на новому, дізнатися не вдалося.
    pub fn finish_move(&mut self, from: &str, to: &str) -> Result<bool> {
        let Some(element) = Element::find(&self.transaction, from)? else {
            return Ok(true);
        };
        if self.disk.state(from) != State::Absent {
            return Ok(true);
        }
        let state = self.disk.state(to);
        if state == State::Indexed(element.kind) {
            self.rename(from, to, element.kind)?;
        }
        Ok(state != State::Unknown)
    }

    /// Переносить на щойно додану копію те, що пораховано для оригіналу і його піддерева:
    /// `p_hash`, мініатюри, обличчя, людей на них і рішення користувача. Файли ті самі, тож
    /// рахувати заново нічого.
    pub fn copy_media_data(&mut self, from: &str, to: &str) -> Result<()> {
        if from.is_empty() || to.is_empty() || from == to {
            return Ok(());
        }
        self.changes
            .thumbnails
            .push(ThumbnailChange::Copy(from.to_owned(), to.to_owned()));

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
            self.changes.faces.copied.push((face, copy));
        }
        Ok(())
    }

    /// Звіряє з диском один шлях, який змінила операція, що не вдалася чи не записалась.
    /// Повертає шляхи, про які не вдалося дізнатися: їхні записи лишаються, як були.
    ///
    /// Немає або не індексується — записи видаляються. Є, а запису того самого типу немає або
    /// він застарів — додається з усім вмістом. Інакше запис лишається, а вміст теки
    /// звіряється, лише якщо крок міг змінити його частково.
    pub fn reconcile(&mut self, relative: &str, step: Step) -> Result<Vec<String>> {
        if relative.is_empty() {
            return Ok(Vec::new());
        }

        let on_disk = match self.disk.state(relative) {
            State::Unknown => return Ok(vec![relative.to_owned()]),
            State::Absent => None,
            State::Indexed(kind) => Some(kind),
        };
        if let Some(kind) = on_disk
            && Element::find(&self.transaction, relative)?
                .is_some_and(|known| known.kind == kind && !step.outdates(&known))
        {
            return if step == Step::Partly && kind == ElementKind::Directory {
                self.sync(relative, &Cancel::new(), &mut |_| ())
            } else {
                Ok(Vec::new())
            };
        }

        match on_disk {
            Some(kind) => self.add(relative, kind)?,
            None => self.delete(&[relative])?,
        }
        Ok(Vec::new())
    }

    /// [`Indexer::reconcile`] багатьох шляхів.
    pub fn reconcile_all(&mut self, changes: &[(&str, Step)]) -> Result<Vec<String>> {
        // Застарілі записи — разом і наперед: видалення посеред пачки закінчило б її.
        let mut stale = Vec::new();
        for &(relative, step) in changes {
            if Element::find(&self.transaction, relative)?
                .is_some_and(|known| step.outdates(&known))
                && self.disk.state(relative) != State::Unknown
            {
                stale.push(relative);
            }
        }
        self.delete(&stale)?;
        self.in_batch(|indexer| {
            let mut unreadable = Vec::new();
            for &(relative, step) in changes {
                unreadable.append(&mut indexer.reconcile(relative, step)?);
            }
            Ok(unreadable)
        })
    }

    /// Звіряє індекс теки з диском на всю глибину. Повертає теки, які не вдалося прочитати:
    /// їхній вміст в індексі лишився, як був. Теки, під якими в індексі нічого немає (як-от
    /// `lost+found`), не згадуються.
    pub fn sync(
        &mut self,
        directory: &str,
        cancel: &Cancel,
        progress: &mut dyn FnMut(u64),
    ) -> Result<Vec<String>> {
        let mut unreadable = Vec::new();
        let state = self.disk.state(directory);
        if state == State::Unknown {
            if self.has_subtree(directory)? {
                unreadable.push(directory.to_owned());
            }
            return Ok(unreadable);
        }

        let is_directory = state == State::Indexed(ElementKind::Directory);
        let known = Element::find(&self.transaction, directory)?
            .filter(|known| known.kind == ElementKind::Directory);
        let mut watch = Watch::new(cancel, progress);
        if is_directory && (directory.is_empty() || known.is_some()) {
            let id = known.map(|known| known.id);
            // Зниклі видаляються разом наприкінці, а не кожен окремо.
            let vanished = self.in_batch(|indexer| {
                indexer.sync_tree(directory, id, &mut watch, &mut unreadable)
            })?;
            self.delete(&vanished)?;
            return Ok(unreadable);
        }

        self.delete(&[directory])?;
        if is_directory {
            self.insert_whole(directory, ElementKind::Directory, &mut watch)?;
        }
        Ok(unreadable)
    }

    /// Повертає зниклі елементи: їх іще треба видалити.
    fn sync_tree(
        &mut self,
        directory: &str,
        id: Option<i64>,
        watch: &mut Watch<'_>,
        unreadable: &mut Vec<String>,
    ) -> Result<Vec<String>> {
        let mut vanished = Vec::new();
        let mut pending = vec![(directory.to_owned(), id)];
        while let Some((directory, id)) = pending.pop() {
            watch.cancel.check()?;
            let mut indexed = self.children(id)?;
            let Some(entries) = self.disk.list(&directory) else {
                if !indexed.is_empty() {
                    unreadable.push(directory);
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
        Ok(vanished)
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
                    return Err(Error::UnreadableRoot);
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
    fn in_batch<T>(&mut self, change: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        // Пачка всередині пачки закінчується разом із зовнішньою.
        let is_nested = std::mem::replace(&mut self.in_batch, true);
        let result = change(self);
        self.in_batch = is_nested;
        let result = result?;
        if !is_nested {
            self.resume_name_index()?;
        }
        Ok(result)
    }

    /// Що лежить на диску за цим шляхом; `None` — нічого, воно не індексується або про нього
    /// не вдалося дізнатися.
    #[must_use]
    pub fn kind_on_disk(&self, relative: &str) -> Option<ElementKind> {
        match self.disk.state(relative) {
            State::Indexed(kind) => Some(kind),
            State::Absent | State::Unknown => None,
        }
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

//! Люди на фото: групування облич, імена, рішення користувача.
//!
//! Людина в базі має ім'я або не має: тоді це група схожих облич. Кожна зміна разом із
//! пропозиціями, на які вона вплинула, — одна транзакція.

mod changes;
pub(crate) mod faces;
mod grouping;
pub(crate) mod read;
mod settings;
mod similarity;
mod snapshot;

use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use cv_core::cancel::Cancel;
use cv_media::faces::{Bounds, SCAN_VERSION, avatar_of};
use cv_media::still::Still;
use rusqlite::Connection;

pub use settings::GroupingSettings;
pub(crate) use settings::threshold;

use crate::cache::is_ready;
use crate::collection::Collection;
use crate::error::Result;
use crate::lock;
use crate::progress::Progress;
use grouping::Scope;
use snapshot::{Moved, Snapshot};

/// Нових облич більше за цю частку всіх — групуються всі: самі вони коштували б не набагато
/// менше.
const MAX_NEW_SHARE: f64 = 0.05;

/// Людина з іменем або група без нього.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Person {
    /// Незмінний, доки людина є.
    pub id: i64,
    /// `None` — група без імені.
    pub name: Option<String>,
    /// Користувач її приховав.
    pub is_hidden: bool,
    /// Обличчя на обкладинці: обране користувачем або найбільше.
    pub cover: i64,
    /// На скількох фото й відео вона є.
    pub photos: usize,
    /// Людині з іменем — скільки облич і груп пропонується їй додати, групі — скільком людям
    /// її пропонують.
    pub suggestions: usize,
}

/// Обличчя, які нічиї.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ungrouped {
    /// Перше з [`Collection::ungrouped_faces`].
    pub cover: i64,
    /// На скількох фото й відео вони є.
    pub photos: usize,
}

/// Обличчя людини.
#[derive(Debug, Clone, PartialEq)]
pub struct PersonFace {
    /// Id обличчя.
    pub face: i64,
    /// Повний шлях фото чи відео.
    pub photo: String,
    /// Схожість на людину загалом: найменш схожі найімовірніше чужі.
    pub similarity: f32,
    /// Віднесене до людини користувачем, а не групуванням.
    pub is_confirmed: bool,
}

/// «Чи це теж він?»: обличчя без людини або вся група без імені.
#[derive(Debug, Clone, PartialEq)]
pub struct PersonSuggestion {
    /// Обличчя, найсхоже на людину.
    pub face: i64,
    /// Група, з якої воно.
    pub group: Option<i64>,
    /// Повний шлях фото чи відео.
    pub photo: String,
    /// Наскільки воно схоже.
    pub similarity: f32,
    /// Скільки облич додасться.
    pub faces: usize,
}

/// «Хто це?»: людина з іменем, якій пропонують групу.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NameSuggestion {
    /// Id людини.
    pub person: i64,
    /// Найбільша схожість обличчя групи з її обличчями.
    pub similarity: f32,
}

/// Обличчя на фото.
#[derive(Debug, Clone, PartialEq)]
pub struct PhotoFace {
    /// Id обличчя.
    pub face: i64,
    /// Частками від розмірів фото.
    pub bounds: Bounds,
    /// Чиє воно.
    pub person: Option<PhotoPerson>,
}

/// Чиє обличчя на фото.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhotoPerson {
    /// Id людини.
    pub id: i64,
    /// `None` — група без імені.
    pub name: Option<String>,
    /// Користувач її приховав.
    pub is_hidden: bool,
}

/// Що вийшло з [`Collection::assign_photos`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AssignedPhotos {
    /// Скільки облич перейшло до людини.
    pub assigned: usize,
    /// Скільки вже були її.
    pub already: usize,
    /// Скільки фото пропущено, бо облич на них кілька.
    pub several_faces: usize,
}

/// Що групувати.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Regroup {
    /// Усі обличчя наново.
    All,
    /// Лише знайдені після останнього групування; решта лишаються, де є. Якщо таких багато або
    /// відтоді змінилися налаштування, то всі.
    New,
}

/// Стан, спільний для всіх дій з людьми.
#[derive(Debug, Default)]
pub(crate) struct People {
    /// Групування й зміни людей ідуть по одній: групування рахує за знімком, який не має
    /// застаріти до запису. Береться раніше за решту замків колекції.
    changes: Mutex<()>,
    version: AtomicU64,
}

impl People {
    /// Люди чи обличчя змінилися.
    pub(crate) fn mark_changed(&self) {
        self.version.fetch_add(1, Ordering::Relaxed);
    }
}

/// Читання й зміни людей. Кожна з цих дій не вдається, лише якщо колекцію закрито або сталася
/// помилка `SQLite`.
#[allow(clippy::missing_errors_doc)]
impl Collection {
    /// Росте з кожною зміною людей, облич чи шляхів фото з ними: видно, чи є що перечитувати.
    #[must_use]
    pub fn people_version(&self) -> u64 {
        self.people().version.load(Ordering::Relaxed)
    }

    // ---- Групування ----

    /// Налаштування групування.
    pub fn grouping_settings(&self) -> Result<GroupingSettings> {
        self.read(GroupingSettings::read)
    }

    /// Зберігає налаштування; діють вони з наступного групування.
    pub fn set_grouping_settings(&self, settings: GroupingSettings) -> Result<()> {
        self.transaction(|connection| settings.write(connection))
    }

    /// Чи знайдено обличчя, яких групування ще не бачило.
    pub fn is_grouping_pending(&self) -> Result<bool> {
        self.read_current(|connection| {
            connection
                .prepare("SELECT 1 FROM faces_to_group")?
                .exists([])
        })
    }

    /// Групує обличчя: складає схожі в групи без імені, а людям з іменем лише пропонує схожих
    /// на них. Рішень користувача не міняє. Скасоване не міняє нічого.
    pub fn group_faces(
        &self,
        what: Regroup,
        cancel: &Cancel,
        progress: &(dyn Fn(f64) + Sync),
    ) -> Result<()> {
        let _changes = lock(&self.people().changes);
        let (settings, is_same, snapshot) = self.read_current(|connection| {
            let settings = GroupingSettings::read(connection)?;
            let is_same = settings.is_grouped_with(connection)?;
            Ok((settings, is_same, Snapshot::read(connection)?))
        })?;
        // До появи цієї позначки налаштування зберігалися лише разом із групуванням.
        let is_same = is_same.unwrap_or(snapshot.has_persons());
        let scope = if what == Regroup::All || !is_same || has_many_new(&snapshot) {
            Scope::All
        } else {
            Scope::New(&snapshot.new)
        };

        let grouping = if matches!(scope, Scope::New([])) {
            None
        } else {
            Some(grouping::group(
                &snapshot.faces,
                &snapshot.suggestions,
                settings.options(),
                scope,
                cancel,
                &Progress::new(progress),
            )?)
        };
        self.transaction(|connection| {
            if let Some(grouping) = &grouping {
                snapshot.write_grouping(connection, grouping)?;
            }
            snapshot.forget_new(connection)?;
            settings.set_grouped_with(connection)
        })?;
        if grouping.is_some() {
            self.people().mark_changed();
        }
        Ok(())
    }

    // ---- Читання ----

    /// Усі: спершу люди за абеткою, а тоді групи без імені, найбільші першими.
    pub fn persons(&self) -> Result<Vec<Person>> {
        let mut persons = self.read_current(read::persons)?;
        persons.sort_by_cached_key(|person| {
            let name = person.name.as_deref().map(alphabetical);
            (name.is_none(), name, Reverse(person.photos), person.id)
        });
        Ok(persons)
    }

    /// Id та імена всіх, хто має ім'я, за абеткою. Набагато швидше за [`Collection::persons`]:
    /// облич для цього не читають.
    pub fn named_persons(&self) -> Result<Vec<(i64, String)>> {
        let mut persons = self.read_current(read::named_persons)?;
        persons.sort_by_cached_key(|(id, name)| (alphabetical(name), *id));
        Ok(persons)
    }

    /// Обличчя, які нічиї; `None` — таких немає.
    pub fn ungrouped(&self) -> Result<Option<Ungrouped>> {
        self.read_current(read::ungrouped)
    }

    /// Обличчя, які нічиї: щойно прибрані з людей першими, далі — знайдені останніми.
    pub fn ungrouped_faces(&self) -> Result<Vec<PersonFace>> {
        let faces = self.read_current(read::ungrouped_faces)?;
        Ok(self.with_full_paths(faces))
    }

    /// Обличчя людини, найменш схожі на неї першими.
    pub fn person_faces(&self, person: i64) -> Result<Vec<PersonFace>> {
        let faces = self.read_current(|connection| read::faces_of(connection, person))?;
        Ok(self.with_full_paths(faces))
    }

    fn with_full_paths(&self, mut faces: Vec<PersonFace>) -> Vec<PersonFace> {
        for face in &mut faces {
            face.photo = self.place().absolute(&face.photo);
        }
        faces
    }

    /// Що можна додати людині, найсхожіші першими.
    pub fn person_suggestions(&self, person: i64) -> Result<Vec<PersonSuggestion>> {
        let mut suggestions =
            self.read_current(|connection| read::suggestions_to(connection, person))?;
        for suggestion in &mut suggestions {
            suggestion.photo = self.place().absolute(&suggestion.photo);
        }
        Ok(suggestions)
    }

    /// Хто з людей з іменем може бути цією групою, найсхожіші першими.
    pub fn name_suggestions(&self, group: i64) -> Result<Vec<NameSuggestion>> {
        self.read_current(|connection| read::names_for(connection, group))
    }

    /// Обличчя на фото чи відео, зліва направо.
    pub fn photo_faces(&self, path: &str) -> Result<Vec<PhotoFace>> {
        let relative = self.folder(path)?;
        self.read_current(|connection| read::faces_on_photo(connection, &relative))
    }

    /// Чи шукали у файлі обличчя.
    pub fn has_scanned_faces(&self, path: &str) -> Result<bool> {
        let element = self.find(&self.place().real_path(path))?;
        Ok(element.is_some_and(|element| element.faces_version == Some(SCAN_VERSION)))
    }

    /// Файл аватарки обличчя; якого немає, той створюється з фото. `None` — обличчя вже немає.
    ///
    /// # Errors
    ///
    /// Фото не прочитати, аватарку не записати, колекцію закрито або помилка `SQLite`.
    pub fn ensure_avatar(&self, face: i64) -> Result<Option<PathBuf>> {
        let path = self.avatar(face);
        if is_ready(&path) {
            return Ok(Some(path));
        }
        let Some((photo, bounds)) = self.read(|connection| faces::place_of(connection, face))?
        else {
            return Ok(None);
        };
        let photo = self.place().absolute(&photo);
        let avatar = avatar_of(&Still::of(Path::new(&photo))?, bounds)?;
        Ok(self.write_avatar(face, &avatar)?.then_some(path))
    }

    // ---- Рішення користувача ----

    /// Дає людині ім'я; порожнє прибирає його. Якщо так уже звуть іншу, нічого не міняє й
    /// повертає її: їх, мабуть, варто об'єднати.
    pub fn rename_person(&self, person: i64, name: &str) -> Result<Option<i64>> {
        let name = Some(name.trim()).filter(|name| !name.is_empty());
        self.change_people(|connection| {
            if let Some(name) = name
                && let Some(other) = changes::find_by_name(connection, name)?
                && other != person
            {
                return Ok((Some(other), None));
            }
            Ok((None, changes::rename(connection, person, name)?))
        })
    }

    /// Об'єднує людей `sources` з `target`; її ім'я лишається.
    pub fn merge_persons(&self, target: i64, sources: &[i64]) -> Result<()> {
        self.change_people(|connection| Ok(((), changes::merge(connection, target, sources)?)))
    }

    /// Ставить на обкладинку людини одне з її облич.
    pub fn set_person_cover(&self, person: i64, face: i64) -> Result<()> {
        self.change_people(|connection| Ok((changes::set_cover(connection, person, face)?, None)))
    }

    /// Ховає людей або показує знову. Прихованим нічого не пропонується, і їх нікому.
    pub fn set_persons_hidden(&self, persons: &[i64], is_hidden: bool) -> Result<()> {
        self.change_people(|connection| {
            Ok((
                (),
                Some(changes::set_hidden(connection, persons, is_hidden)?),
            ))
        })
    }

    /// Віддає обличчя людині.
    pub fn assign_faces(&self, faces: &[i64], person: i64) -> Result<()> {
        self.change_people(|connection| Ok(((), changes::assign(connection, faces, person)?)))
    }

    /// Віддає обличчя людині з таким ім'ям, а якщо її немає — новій; без імені це буде нова група.
    /// Повертає її id.
    pub fn assign_faces_to_name(&self, faces: &[i64], name: &str) -> Result<i64> {
        let name = name.trim();
        self.change_people(|connection| {
            let person = if name.is_empty() {
                changes::create(connection, None)?
            } else {
                changes::named(connection, name)?
            };
            Ok((person, changes::assign(connection, faces, person)?))
        })
    }

    /// «Це…»: на кожному з цих фото й відео, а в теках і на всіх у них, де знайдено рівно одне
    /// обличчя, воно стає людини `name`, чиє б не було досі. Немає такої — створюється.
    pub fn assign_photos(&self, paths: &[&str], name: &str) -> Result<AssignedPhotos> {
        let name = name.trim();
        let relatives = self.relatives(paths)?;
        self.change_people(|connection| {
            let (faces, several_faces) = changes::single_faces(connection, &relatives)?;
            let mut result = AssignedPhotos {
                several_faces,
                ..AssignedPhotos::default()
            };
            if faces.is_empty() {
                return Ok((result, None));
            }
            let person = changes::named(connection, name)?;
            result.already = changes::count_of(connection, &faces, person)?;
            result.assigned = faces.len() - result.already;
            Ok((result, changes::assign(connection, &faces, person)?))
        })
    }

    /// «Це не він»: обличчя йдуть від людини, якщо були її, і більше їй не пропонуються.
    pub fn reject_faces(&self, faces: &[i64], person: i64) -> Result<()> {
        self.change_people(|connection| Ok(((), changes::reject(connection, faces, person)?)))
    }

    /// Те саме для всіх облич групи.
    pub fn reject_group(&self, group: i64, person: i64) -> Result<()> {
        self.change_people(|connection| {
            let faces = changes::faces_of(connection, group)?;
            Ok(((), changes::reject(connection, &faces, person)?))
        })
    }

    /// Прибирає з людини всі її обличчя на цих фото й відео.
    pub fn remove_photos_from_person(&self, paths: &[&str], person: i64) -> Result<()> {
        let relatives = self.relatives(paths)?;
        self.change_people(|connection| {
            let mut faces = Vec::new();
            for relative in &relatives {
                faces.append(&mut changes::faces_on(connection, relative, person)?);
            }
            Ok(((), changes::reject(connection, &faces, person)?))
        })
    }

    fn relatives(&self, paths: &[&str]) -> Result<Vec<String>> {
        paths.iter().map(|path| self.folder(path)).collect()
    }

    /// Зміна людей і пропозиції, на які вона вплинула, однією транзакцією. `None` від `change` —
    /// на них вона не впливає.
    fn change_people<T>(
        &self,
        change: impl FnOnce(&Connection) -> rusqlite::Result<(T, Option<Moved>)>,
    ) -> Result<T> {
        let _changes = lock(&self.people().changes);
        self.flush_scan_results();
        let result = self.transaction(|connection| {
            let (result, moved) = change(connection)?;
            let Some(moved) = moved else {
                return Ok(result);
            };
            let threshold = GroupingSettings::read(connection)?
                .options()
                .suggestion_threshold;
            let snapshot = Snapshot::read(connection)?;
            let updated = grouping::update_suggestions(
                &snapshot.faces,
                threshold,
                &snapshot.suggestions,
                &snapshot.changes(&moved),
            );
            snapshot.write_suggestions(connection, &updated)?;
            Ok(result)
        })?;
        self.people().mark_changed();
        Ok(result)
    }
}

/// Ключ, за яким імена стають за абеткою мови системи. Мову задає `setlocale`, яке робить GTK.
fn alphabetical(name: &str) -> glib::CollationKey {
    name.to_lowercase().into()
}

#[allow(clippy::cast_precision_loss)]
fn has_many_new(snapshot: &Snapshot) -> bool {
    // Знайдені наново обличчя людей з іменем не групуються, хоч би скільки їх було.
    let new = snapshot
        .new
        .iter()
        .filter(|&&face| snapshot.faces.is_movable(face))
        .count();
    new as f64 > MAX_NEW_SHARE * snapshot.faces.len() as f64
}

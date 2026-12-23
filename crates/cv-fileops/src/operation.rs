//! Файлова операція, яку можна скасувати й повторити.

use std::collections::HashSet;
use std::fs::File;
use std::io::Write;
use std::path::Path;

use cv_collection::host::Host;
use cv_collection::operation::{Change, Operation, Outcome, StepPlan, WAITING_MESSAGE};
use cv_core::cancel::Cancel;
use cv_core::fs::LocalEntryLookup;
use cv_core::name::generate::{PlacedNames, available_name, with_suffix};
use cv_core::path;

use crate::contents::Contents;
use crate::disk;
use crate::error::{Error, Result};
use crate::progress::Meter;
use crate::step::{Prepared, Step, Tools};
use crate::trash::Trash;

/// Кому показувати поступ: частка від 0 до 1 (`None` — невідома) і що зараз відбувається.
pub type Report<'a> = dyn Fn(Option<f64>, &str) + 'a;

/// Кому казати, що елемента більше немає там, де він був: звідки й куди його перенесено
/// (`None` — видалено).
pub type Gone<'a> = dyn Fn(&str, Option<&str>) + 'a;

/// Усе, що потрібно операції від програми.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    /// Відкрита колекція: кожен крок потрапляє і в неї.
    pub host: &'a Host,
    /// Системний кошик.
    pub trash: &'a dyn Trash,
    /// Кнопка Cancel.
    pub cancel: &'a Cancel,
    /// Кому показувати поступ.
    pub report: &'a Report<'a>,
    /// Кому казати про видалене й перенесене.
    pub gone: &'a Gone<'a>,
}

impl Context<'_> {
    /// Показує, що крок чекає на іншу операцію. Коли дочекається, він покаже себе сам.
    pub(crate) fn show_waiting(&self, is_waiting: bool) {
        if is_waiting {
            (self.report)(None, WAITING_MESSAGE);
        }
    }
}

impl std::fmt::Debug for Context<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Context")
            .field("host", &self.host)
            .field("cancel", &self.cancel)
            .finish_non_exhaustive()
    }
}

/// Файлова операція: низка кроків.
///
/// Невдалий крок не спиняє решти. Скасування (undo) робить обернені кроки лише для того, що
/// вдалося, з кінця; повтор (redo) — лише для того, що скасовано. Замінених файлів скасування
/// не повертає.
#[derive(Debug)]
pub struct FileOperation {
    /// Що каже поступ: «Copying».
    verb: &'static str,
    undo_verb: &'static str,
    /// Ще не зроблене або скасоване.
    pending: Vec<Step>,
    done: Vec<DoneStep>,
}

/// Зроблений крок.
#[derive(Debug)]
struct DoneStep {
    step: Step,
    /// Яким крок лишив те, що створив; `None` — він нічого не створює або це не прочиталося.
    left: Option<Contents>,
}

impl DoneStep {
    fn new(step: &Step, cancel: &Cancel) -> Self {
        let left = step.created().and_then(|path| {
            let contents = Contents::of(Path::new(path), cancel);
            contents.ok().flatten()
        });
        Self {
            step: step.clone(),
            left,
        }
    }

    /// Чого після скасування не лишилося б ніде: у створене відтоді щось поклали чи записали
    /// або зник оригінал копії.
    fn lost_by_undo(&self, cancel: &Cancel) -> Result<Option<&str>> {
        let Some(path) = self.step.created() else {
            return Ok(None);
        };
        let has_original = match &self.step {
            Step::Copy { from, .. } => Path::new(from).exists(),
            _ => true,
        };
        let is_same = self.left.is_some() && self.left == Contents::of(Path::new(path), cancel)?;
        let is_lost = disk::is_taken(Path::new(path)) && !(has_original && is_same);
        Ok(is_lost.then_some(path))
    }
}

impl FileOperation {
    pub(crate) fn new(verb: &'static str, undo_verb: &'static str, steps: Vec<Step>) -> Self {
        Self {
            verb,
            undo_verb,
            pending: steps,
            done: Vec::new(),
        }
    }

    /// Створює порожній файл `name` у теці `directory`.
    ///
    /// # Errors
    ///
    /// Так назвати не можна.
    pub fn create_file(directory: &str, name: &str) -> Result<Self> {
        let path = disk::new_path(directory, name)?;
        Ok(Self::new(
            "Creating",
            "Deleting",
            vec![Step::CreateFile(path)],
        ))
    }

    /// Створює порожню теку `name` у теці `directory`.
    ///
    /// # Errors
    ///
    /// Так назвати не можна.
    pub fn create_directory(directory: &str, name: &str) -> Result<Self> {
        let path = disk::new_path(directory, name)?;
        Ok(Self::new(
            "Creating",
            "Deleting",
            vec![Step::CreateDirectory(path)],
        ))
    }

    /// Дає кожному елементу нову назву; елементи можуть бути з різних тек.
    ///
    /// # Errors
    ///
    /// Так назвати не можна.
    pub fn rename(names: Vec<(String, String)>) -> Result<Self> {
        let mut steps = Vec::with_capacity(names.len());
        for (from, name) in names {
            let to = disk::new_path(path::parent(&from), &name)?;
            if name != path::file_name(&from) {
                steps.push(Step::Move {
                    from,
                    to,
                    replaces: false,
                });
            }
        }
        Ok(Self::new("Renaming", "Renaming", steps))
    }

    /// Переносить елементи в кошик.
    #[must_use]
    pub fn trash(paths: Vec<String>) -> Self {
        let steps = paths.into_iter().map(Step::Trash).collect();
        Self::new("Trashing", "Restoring", steps)
    }

    /// Видаляє елементи назавжди; скасувати це не можна.
    #[must_use]
    pub fn delete(paths: Vec<String>) -> Self {
        let steps = paths.into_iter().map(|path| Step::Delete {
            is_directory: disk::is_directory(Path::new(&path)),
            path,
        });
        Self::new("Deleting", "", steps.collect())
    }

    /// Створює в теці `directory` посилання на ці елементи: з тими самими назвами або, якщо
    /// вони зайняті, з номером. Скасування видаляє самі посилання, а не те, куди вони ведуть.
    #[must_use]
    pub fn link(targets: Vec<String>, directory: &str) -> Self {
        let mut placed = PlacedNames::default();
        let mut steps = Vec::with_capacity(targets.len());
        for target in targets {
            let mut name = path::file_name(&target).to_owned();
            if placed.contains(&name) || disk::is_taken(&Path::new(directory).join(&name)) {
                let is_directory = Path::new(&target).is_dir();
                let directory = Path::new(directory);
                name = placed.number(&LocalEntryLookup, directory, &name, is_directory);
            }
            steps.push(Step::Link {
                link: path::combine(directory, &name),
                target,
            });
            placed.insert(name);
        }
        Self::new("Linking", "Deleting", steps)
    }

    /// Створює поруч із елементом посилання на нього: `photo - link.jpg`.
    #[must_use]
    pub fn shortcut(target: String) -> Self {
        let is_directory = Path::new(&target).is_dir();
        let directory = path::parent(&target);
        let name = with_suffix(path::file_name(&target), " - link", is_directory);
        let name = available_name(&LocalEntryLookup, Path::new(directory), &name, is_directory);
        let link = path::combine(directory, &name);
        Self::new("Linking", "Deleting", vec![Step::Link { target, link }])
    }

    /// Чи є що скасовувати.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        self.done.iter().any(|done| done.step.is_reversible())
    }

    /// Робить усе, що ще не зроблено чи скасовано. Повертає помилки кроків, які не вдалися;
    /// про скасування каже одна, остання.
    pub fn run(&mut self, context: &Context<'_>) -> Vec<Error> {
        let steps = std::mem::take(&mut self.pending);
        let (performed, errors) = perform(&steps, self.verb, context);
        self.done.extend(performed.into_iter().flatten());
        errors
    }

    /// Що скасування видалило б назавжди, хоча цього більше немає ніде.
    ///
    /// # Errors
    ///
    /// Попросили зупинитися.
    pub(crate) fn lost_by_undo(&self, cancel: &Cancel) -> Result<Vec<String>> {
        let mut lost = Vec::new();
        for done in &self.done {
            lost.extend(done.lost_by_undo(cancel)?.map(ToOwned::to_owned));
        }
        Ok(lost)
    }

    /// Файли, на чиє місце стало б те, що повторюється.
    pub(crate) fn replaced_by_redo(&self) -> Vec<String> {
        // Місце може звільнити й сама операція: `b` → `c`, а тоді `a` → `b`.
        let mut vacated = HashSet::new();
        let mut replaced = Vec::new();
        for step in &self.pending {
            if let Some(path) = step.in_the_way()
                && !path::ancestors(path).any(|above| vacated.contains(above))
            {
                replaced.push(path.to_owned());
            }
            vacated.extend(step.moved().map(|(from, _)| from));
        }
        replaced
    }

    /// Дозволяє повторові замінити ці файли, і лише їх.
    pub(crate) fn allow_replacing(&mut self, files: &[String]) {
        let files = files.iter().map(String::as_str).collect();
        for step in &mut self.pending {
            step.allow_replacing(&files);
        }
    }

    /// Скасовує все зроблене. Що скасувати не вдалося, лишається зробленим.
    pub fn undo(&mut self, context: &Context<'_>) -> Vec<Error> {
        // З кінця: останній зроблений крок скасовується першим.
        let (mut steps, mut reversed) = (Vec::new(), Vec::new());
        for done in std::mem::take(&mut self.done).into_iter().rev() {
            if let Some(back) = done.step.reversed() {
                steps.push(done);
                reversed.push(back);
            }
        }
        let (performed, errors) = perform(&reversed, self.undo_verb, context);
        // Скасоване раніше, до зупинки, робилося пізніше: повторити його треба після цього.
        let later = std::mem::take(&mut self.pending);
        for (done, undone) in steps.into_iter().zip(performed).rev() {
            if undone.is_some() {
                self.pending.push(done.step);
            } else {
                self.done.push(done);
            }
        }
        self.pending.extend(later);
        errors
    }
}

/// Зберігає ці дані новим файлом у теці `directory`; якщо назва `name` зайнята, додає номер.
/// Повертає шлях. Так зберігаються вставлені з буфера обміну зображення й текст.
///
/// # Errors
///
/// Так назвати не можна, попросили зупинитися або помилка диска; файла тоді немає.
pub fn save_new_file(
    directory: &str,
    name: &str,
    data: &[u8],
    context: &Context<'_>,
) -> Result<String> {
    let name = available_name(&LocalEntryLookup, Path::new(directory), name, false);
    let path = disk::new_path(directory, &name)?;
    create(&path, false, context, || {
        let path = Path::new(&path);
        let mut file = File::create_new(path).map_err(|error| disk::taken_or_io(path, error))?;
        file.write_all(data).map_err(Error::io(path))
    })?;
    Ok(path)
}

/// Створює новий елемент одним кроком колекції; недороблений прибирає.
pub(crate) fn create(
    path: &str,
    is_directory: bool,
    context: &Context<'_>,
    work: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let plan = StepPlan {
        change: Change::Created(path.to_owned()),
        partly: is_directory,
    };
    Operation::run(
        context.host,
        plan,
        &mut |is_waiting| context.show_waiting(is_waiting),
        context.cancel,
        |_| match work() {
            Ok(()) => Ok(Outcome::Done),
            // Чужого тут немає: шлях був вільний, а якщо його щойно зайняли, то не нами.
            Err(error @ Error::AlreadyExists(_)) => Err(error),
            Err(error) => {
                let _ = disk::delete(Path::new(path), is_directory);
                Err(error)
            }
        },
    )
}

/// Виконує кроки. `None` — крок нічого не зробив.
fn perform(
    steps: &[Step],
    verb: &'static str,
    context: &Context<'_>,
) -> (Vec<Option<DoneStep>>, Vec<Error>) {
    let mut plans = Vec::with_capacity(steps.len());
    let steps: Vec<Prepared<'_>> = steps
        .iter()
        .map(|step| step.prepare(context, &mut plans))
        .collect();
    let mut operation = Operation::new(context.host, plans);
    let meter = Meter::new(
        context.report,
        verb,
        steps.len(),
        steps.iter().map(|step| step.size).sum(),
    );
    let mut tools = Tools {
        context,
        meter,
        trashed: None,
    };

    let mut performed: Vec<Option<DoneStep>> = steps.iter().map(|_| None).collect();
    let mut errors = Vec::new();
    for (index, step) in steps.iter().enumerate() {
        let outcome = context.cancel.check().map_err(Error::from).and_then(|()| {
            tools.meter.step_started(step.step.path(), step.size);
            step.perform(&mut operation, &mut tools)
        });
        match outcome {
            Ok(Outcome::Done) => {
                performed[index] = Some(DoneStep::new(step.step, context.cancel));
                if let Some((from, to)) = step.step.moved() {
                    (context.gone)(from, to);
                }
            }
            Ok(Outcome::Nothing) => {}
            // Перерваний крок прибрав за собою.
            Err(error) if error.is_cancelled() => {
                errors.push(Error::Stopped {
                    verb,
                    done: performed.iter().flatten().count(),
                    total: performed.len(),
                });
                break;
            }
            Err(error) => errors.push(error),
        }
        tools.meter.step_finished();
    }
    (performed, errors)
}

//! Один крок файлової операції: що він робить із диском, що про це знає колекція і який крок
//! його скасовує.

use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use cv_collection::operation::{Change, Operation, Outcome, Running, StepPlan};
use cv_core::cancel::Cancel;
use cv_core::fs::{EntryLookup, LocalEntryLookup};
use cv_core::path;

use crate::contents::{Copied, is_whole_in};
use crate::copy::{self, delete_original};
use crate::disk;
use crate::error::{Error, Result};
use crate::operation::Context;
use crate::progress::Meter;
use crate::transfer::{contains, leads_to};
use crate::trash::TrashContents;

/// Один крок. Повні шляхи.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    /// Копіює елемент на нове місце.
    Copy {
        from: String,
        to: String,
        is_directory: bool,
        /// Замінити файл, що лежить на новому місці.
        replaces: bool,
    },
    /// Переносить або перейменовує елемент.
    Move {
        from: String,
        to: String,
        replaces: bool,
    },
    /// Створює порожній файл.
    CreateFile(String),
    /// Створює порожню теку.
    CreateDirectory(String),
    /// Створює посилання `link` на `target`.
    Link { link: String, target: String },
    /// Видаляє посилання `link`, якщо воно досі веде до `target`.
    Unlink { link: String, target: String },
    /// Видаляє назавжди.
    Delete { path: String, is_directory: bool },
    /// Видаляє теку, якщо вона вже порожня: її вміст перенесено в іншу.
    DeleteEmptied(String),
    /// Переносить у кошик.
    Trash(String),
    /// Повертає з кошика.
    Restore(String),
}

/// Крок, готовий до виконання.
pub(crate) struct Prepared<'a> {
    pub(crate) step: &'a Step,
    /// Скільки байтів він скопіює.
    pub(crate) size: u64,
    way: Way,
    /// З якого номера починається для колекції.
    first: usize,
}

/// Чи копіює крок дані. Вирішується один раз, до початку операції.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// Ні: диск змінюється відразу.
    AtOnce,
    /// Копіює.
    Copying,
    /// Переносить з колекції на інший том. Для колекції це два кроки: доки файли копіюються,
    /// вона вільна й чекає лише на видалення оригіналу.
    CopyingOut,
}

/// Чим кроки користуються, крім самої колекції.
pub(crate) struct Tools<'a> {
    pub(crate) context: &'a Context<'a>,
    pub(crate) meter: Meter<'a>,
    /// Вміст кошика: читається для першого кроку, який щось із нього повертає.
    pub(crate) trashed: Option<Box<dyn TrashContents + 'a>>,
}

impl Step {
    /// Крок, що його скасовує; видалене назавжди не повернути, а замінений файл не
    /// повертається.
    pub(crate) fn reversed(&self) -> Option<Self> {
        Some(match self.clone() {
            Self::Copy {
                to: path,
                is_directory,
                ..
            } => Self::Delete { path, is_directory },
            Self::Move { from, to, .. } => Self::Move {
                from: to,
                to: from,
                replaces: false,
            },
            Self::CreateFile(path) => Self::Delete {
                path,
                is_directory: false,
            },
            Self::CreateDirectory(path) => Self::Delete {
                path,
                is_directory: true,
            },
            Self::Link { link, target } => Self::Unlink { link, target },
            Self::Unlink { link, target } => Self::Link { link, target },
            Self::DeleteEmptied(path) => Self::CreateDirectory(path),
            Self::Trash(path) => Self::Restore(path),
            Self::Restore(path) => Self::Trash(path),
            Self::Delete { .. } => return None,
        })
    }

    /// Елемент, назву якого показує поступ.
    pub(crate) fn path(&self) -> &str {
        match self {
            Self::Copy { from, .. } | Self::Move { from, .. } => from,
            Self::CreateFile(path)
            | Self::CreateDirectory(path)
            | Self::Link { link: path, .. }
            | Self::Unlink { link: path, .. }
            | Self::Delete { path, .. }
            | Self::DeleteEmptied(path)
            | Self::Trash(path)
            | Self::Restore(path) => path,
        }
    }

    /// Якщо після цього кроку елемента на старому місці немає — звідки він зник і де тепер.
    pub(crate) fn moved(&self) -> Option<(&str, Option<&str>)> {
        match self {
            Self::Move { from, to, .. } => Some((from, Some(to))),
            Self::Unlink { link: path, .. }
            | Self::Delete { path, .. }
            | Self::DeleteEmptied(path)
            | Self::Trash(path) => Some((path, None)),
            Self::Copy { .. }
            | Self::CreateFile(_)
            | Self::CreateDirectory(_)
            | Self::Link { .. }
            | Self::Restore(_) => None,
        }
    }

    /// Створене цим кроком, чого після скасування не лишилося б ніде: у нову теку чи файл щось
    /// поклали або в копії є те, чого немає в оригіналі.
    pub(crate) fn lost_by_undo(&self, cancel: &Cancel) -> Option<&str> {
        let (path, is_kept) = match self {
            Self::Copy { from, to, .. } => (to, is_whole_in(to.as_ref(), from.as_ref(), cancel)),
            Self::CreateFile(path) | Self::CreateDirectory(path) => {
                (path, disk::is_empty(path.as_ref()))
            }
            Self::Move { .. }
            | Self::Link { .. }
            | Self::Unlink { .. }
            | Self::Delete { .. }
            | Self::DeleteEmptied(_)
            | Self::Trash(_)
            | Self::Restore(_) => return None,
        };
        (!is_kept && disk::is_taken(path.as_ref())).then_some(path)
    }

    /// Файл, що лежить там, куди цей крок поклав би інший.
    pub(crate) fn in_the_way(&self) -> Option<&str> {
        let (Self::Copy { from, to, .. } | Self::Move { from, to, .. }) = self else {
            return None;
        };
        let is_itself = || disk::is_same(from.as_ref(), to.as_ref()) || leads_to(from, to);
        (is_file(to) && is_file(from) && !is_itself()).then_some(to)
    }

    /// Дозволяє замінити файл на новому місці, якщо він серед цих, а інакше забороняє.
    pub(crate) fn allow_replacing(&mut self, files: &HashSet<&str>) {
        if let Self::Copy { to, replaces, .. } | Self::Move { to, replaces, .. } = self {
            *replaces = files.contains(to.as_str());
        }
    }

    /// Чи можна його скасувати.
    pub(crate) fn is_reversible(&self) -> bool {
        !matches!(self, Self::Delete { .. })
    }

    /// Вирішує, чи крок копіюватиме, рахує дані й дописує до `plans`, чим він буде для
    /// колекції.
    pub(crate) fn prepare(&self, context: &Context<'_>, plans: &mut Vec<StepPlan>) -> Prepared<'_> {
        let way = match self {
            Self::Copy { .. } => Way::Copying,
            Self::Move { from, to, .. }
                if disk::is_on_other_volume(Path::new(from), Path::new(path::parent(to))) =>
            {
                match context.host.check(&Change::Created(to.clone())) {
                    Ok(false) => Way::CopyingOut,
                    _ => Way::Copying,
                }
            }
            _ => Way::AtOnce,
        };
        let size = if way == Way::AtOnce {
            0
        } else {
            let name = path::file_name(self.path());
            (context.report)(None, &format!("Preparing: \"{name}\""));
            copy::data_size(Path::new(self.path()), context.cancel)
        };
        let first = plans.len();
        self.plan(way, plans);
        Prepared {
            step: self,
            size,
            way,
            first,
        }
    }

    fn plan(&self, way: Way, plans: &mut Vec<StepPlan>) {
        let (change, partly) = match self.clone() {
            Self::Move { from, to, .. } if way == Way::CopyingOut => {
                let change = Change::Copied {
                    from: from.clone(),
                    to,
                };
                plans.push(StepPlan {
                    change,
                    partly: true,
                });
                (Change::Deleted(from), true)
            }
            Self::Copy { from, to, .. } => (Change::Copied { from, to }, true),
            Self::Move { from, to, .. } => (Change::Moved { from, to }, way == Way::Copying),
            Self::CreateFile(path)
            | Self::CreateDirectory(path)
            | Self::Link { link: path, .. } => (Change::Created(path), false),
            Self::Restore(path) => (Change::Created(path), true),
            Self::Unlink { link: path, .. } | Self::DeleteEmptied(path) => {
                (Change::Deleted(path), false)
            }
            Self::Delete { path, .. } | Self::Trash(path) => (Change::Deleted(path), true),
        };
        plans.push(StepPlan { change, partly });
    }
}

impl<'a> Tools<'a> {
    /// Виконує в колекції крок `index`, коли дочекається своєї черги.
    fn step(
        &mut self,
        operation: &mut Operation<'a>,
        index: usize,
        work: impl FnOnce(&mut Running<'_, 'a>, &mut Self) -> Result<Outcome>,
    ) -> Result<Outcome> {
        let context = self.context;
        operation.step(
            index,
            &mut |is_waiting| context.show_waiting(is_waiting),
            context.cancel,
            |running| {
                // Досі могло бути показано, що крок чекає.
                self.meter.show();
                work(running, self)
            },
        )
    }

    /// Копіює елемент на вільне місце або на місце файла, який треба замінити.
    fn copy(
        &mut self,
        from: &str,
        to: &str,
        replaces: bool,
        running: &mut Running<'_, '_>,
    ) -> Result<Copied> {
        let is_replacing = is_replacing(from, to, replaces)?;
        let (from, to) = (Path::new(from), Path::new(to));
        let (meter, cancel) = (&mut self.meter, self.context.cancel);
        if !is_replacing {
            return copy::copy(from, to, meter, cancel);
        }
        copy::copy_over(from, to, meter, cancel, || running.replaced())
    }
}

impl Prepared<'_> {
    pub(crate) fn perform<'a>(
        &self,
        operation: &mut Operation<'a>,
        tools: &mut Tools<'a>,
    ) -> Result<Outcome> {
        match self.step {
            Step::Move { from, to, replaces } if self.way == Way::CopyingOut => {
                self.move_out(from, to, *replaces, operation, tools)
            }
            step => {
                if matches!(step, Step::Restore(_)) && tools.trashed.is_none() {
                    tools.trashed = Some(tools.context.trash.open());
                }
                tools.step(operation, self.first, |running, tools| {
                    step.change_disk(self.way, running, tools)
                })
            }
        }
    }

    fn move_out<'a>(
        &self,
        from: &str,
        to: &str,
        replaces: bool,
        operation: &mut Operation<'a>,
        tools: &mut Tools<'a>,
    ) -> Result<Outcome> {
        let (original, copy) = (Path::new(from), Path::new(to));
        // Оригінал видаляється аж після копіювання, а чи можна це, краще знати до нього.
        tools
            .context
            .host
            .check(&Change::Deleted(from.to_owned()))?;
        let mut copied = Copied::default();
        let mut has_replaced = false;
        tools.step(operation, self.first, |running, tools| {
            has_replaced = is_replacing(from, to, replaces)?;
            copied = tools.copy(from, to, replaces, running)?;
            Ok(Outcome::Done)
        })?;

        let mut is_entered = false;
        let deleted = tools.step(operation, self.first + 1, |_, _| {
            is_entered = true;
            delete_original(&copied, original, copy).map(|()| Outcome::Done)
        });
        if !is_entered && !has_replaced {
            // Оригінал ще на місці, тож і копії лишатися не має, як після перерваного
            // копіювання. Копія, що замінила інший файл, лишається: його вже не повернути.
            let _ = disk::remove(copy);
        }
        deleted
    }
}

impl Step {
    fn change_disk(
        &self,
        way: Way,
        running: &mut Running<'_, '_>,
        tools: &mut Tools<'_>,
    ) -> Result<Outcome> {
        let context = tools.context;
        match self {
            Self::Copy {
                from, to, replaces, ..
            } => {
                tools.copy(from, to, *replaces, running)?;
            }
            Self::Move { from, to, replaces } if way == Way::AtOnce => {
                let is_replacing = is_replacing(from, to, *replaces)?;
                let (from, to) = (Path::new(from), Path::new(to));
                if is_replacing {
                    running.replaced();
                    disk::replace(from, to)?;
                } else {
                    disk::rename(from, to)?;
                }
            }
            Self::Move { from, to, replaces } => {
                let copied = tools.copy(from, to, *replaces, running)?;
                delete_original(&copied, Path::new(from), Path::new(to))?;
            }
            Self::CreateFile(path) => disk::create_file(Path::new(path))?,
            Self::CreateDirectory(path) => disk::create_directory(Path::new(path))?,
            Self::Link { link, target } => create_link(link, target)?,
            Self::Unlink { link, target } => delete_link(link, target)?,
            Self::Delete { path, is_directory } => disk::delete(Path::new(path), *is_directory)?,
            Self::DeleteEmptied(path) => {
                let is_deleted = disk::remove_if_empty(Path::new(path));
                // Інакше щось із неї не перенеслося.
                if !is_deleted.map_err(Error::io(path.as_ref()))? {
                    return Ok(Outcome::Nothing);
                }
            }
            Self::Trash(path) => context.trash.put(path)?,
            Self::Restore(path) => {
                if disk::is_taken(Path::new(path)) {
                    return Err(Error::AlreadyExists(path.into()));
                }
                if let Some(trashed) = &mut tools.trashed {
                    trashed.restore(path)?;
                }
            }
        }
        Ok(Outcome::Done)
    }
}

fn is_file(path: &str) -> bool {
    LocalEntryLookup.existence(Path::new(path)).as_file
}

/// Чи лежить на новому місці файл, який крок має замінити. Під час повтору його вже може не
/// бути, а якщо немає самого оригіналу чи він веде до цього самого файла, то замінювати нічим.
fn is_replacing(from: &str, to: &str, replaces: bool) -> Result<bool> {
    if !replaces || !is_file(to) {
        return Ok(false);
    }
    Path::new(from)
        .metadata()
        .map_err(Error::io(from.as_ref()))?;
    if leads_to(from, to) {
        return Err(Error::OntoItself(from.into()));
    }
    Ok(true)
}

fn create_link(link: &str, target: &str) -> Result<()> {
    let data = Path::new(target).metadata();
    if data.map_err(Error::io(target.as_ref()))?.is_dir() && contains(target, path::parent(link)) {
        return Err(Error::LinkInsideTarget(target.into()));
    }
    symlink(target, link).map_err(|error| disk::taken_or_io(link.as_ref(), error))
}

fn delete_link(link: &str, target: &str) -> Result<()> {
    if fs::read_link(link).is_ok_and(|leads_to| leads_to == Path::new(target)) {
        disk::delete(Path::new(link), false)
    } else {
        Err(Error::NotTheLink(link.into()))
    }
}

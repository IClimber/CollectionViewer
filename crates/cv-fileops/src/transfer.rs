//! Копіювання й перенесення елементів у теку: перевірка, однойменні елементи й план кроків.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::Path;

use cv_core::cancel::Cancel;
use cv_core::fs::{EntryLookup, LocalEntryLookup, resolve_links};
use cv_core::name::generate::{self, PlacedNames, copy_name};
use cv_core::path;

use crate::disk;
use crate::error::{Error, Result};
use crate::operation::FileOperation;
use crate::step::Step;

/// Що робити з елементом, назва якого в теці призначення вже зайнята.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conflict {
    /// Файл заміняє файл, тека зливається з текою; файл і тека лишаються обоє.
    Replace,
    /// Не чіпати.
    Skip,
    /// Дати назву з номером: `photo (2).jpg`.
    KeepBoth,
}

/// Елементи, які вставляють чи кидають у теку.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    /// Повні шляхи елементів; вони можуть бути з різних тек.
    pub sources: Vec<String>,
    /// Тека призначення.
    pub directory: String,
    /// Перенести, а не скопіювати.
    pub moves: bool,
}

impl Transfer {
    /// Перевіряє, чи це взагалі можливо, і знаходить назви, вже зайняті в теці призначення чи
    /// іншим елементом: що з ними робити, вирішує користувач.
    ///
    /// # Errors
    ///
    /// Нічого переносити, тека потрапила б у саму себе або все вже на місці.
    pub fn conflicts(&self) -> Result<Vec<String>> {
        let are_there = self.check()?;
        let mut placed = HashSet::new();
        let mut conflicts = Vec::new();
        for (source, is_there) in self.sources.iter().zip(are_there) {
            let name = path::file_name(source);
            if is_there {
                continue;
            }
            if !placed.insert(name) || is_taken(&path::combine(&self.directory, name)) {
                conflicts.push(name.to_owned());
            }
        }
        Ok(conflicts)
    }

    /// Планує операцію. Елементи, що вже лежать у теці призначення, копіюються під новою
    /// назвою, а переносити їх нікуди.
    ///
    /// # Errors
    ///
    /// Те саме, що в [`Transfer::conflicts`]; або попросили зупинитися чи не вдалося прочитати
    /// теку, яку треба злити.
    pub fn plan(&self, conflict: Conflict, cancel: &Cancel) -> Result<FileOperation> {
        let are_there = self.check()?;
        let sources = self.sources.iter().zip(are_there);
        let sources = sources.map(|(path, is_there)| Source {
            path: path.clone(),
            is_directory: Path::new(path).is_dir(),
            is_there,
        });
        let mut planner = Planner {
            moves: self.moves,
            cancel,
            steps: Vec::new(),
        };
        planner.place(sources.collect(), &self.directory, conflict)?;
        let (verb, undo_verb) = if self.moves {
            ("Moving", "Moving back")
        } else {
            ("Copying", "Deleting")
        };
        Ok(FileOperation::new(verb, undo_verb, planner.steps))
    }

    /// Перевіряє, чи це взагалі можливо, і каже про кожен елемент, чи він уже лежить просто в
    /// теці призначення.
    pub(crate) fn check(&self) -> Result<Vec<bool>> {
        if self.sources.is_empty() {
            return Err(Error::NothingToTransfer);
        }
        if self.goes_into_itself() {
            return Err(Error::IntoItself);
        }
        let directory = real(&self.directory);
        // Елементів бувають десятки тисяч, а тек, де вони лежать, — одиниці.
        let mut folders = HashMap::new();
        let are_there: Vec<bool> = self
            .sources
            .iter()
            .map(|source| {
                let folder = path::parent(source);
                *folders
                    .entry(folder)
                    .or_insert_with(|| real(folder) == directory)
            })
            .collect();
        if self.moves && are_there.iter().all(|is_there| *is_there) {
            return Err(Error::AlreadyThere);
        }
        Ok(are_there)
    }

    /// Чи потрапила б якась тека в саму себе чи глибше.
    fn goes_into_itself(&self) -> bool {
        self.sources.iter().any(|source| {
            let path = Path::new(source);
            // Посилання в межах тому переноситься саме, а не те, куди воно веде.
            let moves_link = self.moves
                && path.is_symlink()
                && !disk::is_on_other_volume(path, Path::new(&self.directory));
            !moves_link && path.is_dir() && contains(source, &self.directory)
        })
    }
}

/// Чи `path` — це сама тека `directory` або щось у ній, зокрема через посилання.
pub(crate) fn contains(directory: &str, path: &str) -> bool {
    Path::new(path).starts_with(directory) || Path::new(&real(path)).starts_with(real(directory))
}

/// Чи є `path` посиланням, яке саме чи через інші веде до елемента `target`. Обидва існують.
pub(crate) fn leads_to(path: &str, target: &str) -> bool {
    let target = place(target);
    let mut path = path.to_owned();
    while let Ok(next) = fs::read_link(&path) {
        path = path::parent(&path).to_owned();
        path = Path::new(&path).join(next).to_string_lossy().into_owned();
        if place(&path) == target {
            return true;
        }
    }
    false
}

/// Де насправді лежить елемент: посилання розкрито всюди, крім його самого.
fn place(path: &str) -> String {
    path::combine(&real(path::parent(path)), path::file_name(path))
}

/// Шлях із розкритими посиланнями; зациклений лишається як є.
fn real(path: &str) -> String {
    resolve_links(path, "/").unwrap_or_else(|| path.to_owned())
}

fn is_taken(path: &str) -> bool {
    LocalEntryLookup.existence(Path::new(path)).is_taken()
}

/// Елемент, який кладуть у теку.
struct Source {
    path: String,
    is_directory: bool,
    /// Він уже лежить просто в ній.
    is_there: bool,
}

struct Planner<'a> {
    moves: bool,
    cancel: &'a Cancel,
    steps: Vec<Step>,
}

impl Planner<'_> {
    /// Кладе елементи в теку.
    fn place(&mut self, sources: Vec<Source>, directory: &str, conflict: Conflict) -> Result<()> {
        // Назви, які вже зайняла ця сама операція: у результатах пошуку бувають однойменні
        // елементи з різних тек.
        let mut placed = PlacedNames::default();
        for source in sources {
            self.cancel.check()?;
            if source.is_there && self.moves {
                continue;
            }
            let name = path::file_name(&source.path);
            let target = path::combine(directory, name);
            let existence = LocalEntryLookup.existence(Path::new(&target));
            // Те, що поклала сама операція, не заміняється.
            let is_ours = placed.contains(name);
            let mut replaces = false;
            let name = if source.is_there {
                duplicate_name(directory, name, source.is_directory, &mut placed)
            } else if !is_ours && !existence.is_taken() {
                name.to_owned()
            } else {
                match conflict {
                    Conflict::Skip => continue,
                    Conflict::Replace if !is_ours && !source.is_directory && existence.as_file => {
                        replaces = true;
                        name.to_owned()
                    }
                    // Посилання на теки не зливаються: вміст опинився б не там, де його видно.
                    Conflict::Replace
                        if !is_ours
                            && disk::is_directory(Path::new(&source.path))
                            && disk::is_directory(Path::new(&target)) =>
                    {
                        placed.insert(name.to_owned());
                        self.merge(&source.path, &target)?;
                        continue;
                    }
                    Conflict::Replace | Conflict::KeepBoth => {
                        let directory = Path::new(directory);
                        placed.number(&LocalEntryLookup, directory, name, source.is_directory)
                    }
                }
            };

            let to = path::combine(directory, &name);
            placed.insert(name);
            self.steps.push(if self.moves {
                Step::Move {
                    from: source.path,
                    to,
                    replaces,
                }
            } else {
                Step::Copy {
                    from: source.path,
                    to,
                    is_directory: source.is_directory,
                    replaces,
                }
            });
        }
        Ok(())
    }

    /// Зливає теку `source` з текою `target`; файли в них завжди заміняються.
    fn merge(&mut self, source: &str, target: &str) -> Result<()> {
        let (mut directories, mut files) = (Vec::new(), Vec::new());
        for entry in fs::read_dir(source).map_err(Error::io(source.as_ref()))? {
            let entry = entry.map_err(Error::io(source.as_ref()))?;
            let kind = entry.file_type().map_err(Error::io(source.as_ref()))?;
            let is_directory = kind.is_dir() || kind.is_symlink() && entry.path().is_dir();
            let kind = if is_directory {
                &mut directories
            } else {
                &mut files
            };
            kind.push(Source {
                path: path::combine(source, &entry.file_name().to_string_lossy()),
                is_directory,
                is_there: false,
            });
        }
        directories.append(&mut files);
        self.place(directories, target, Conflict::Replace)?;
        if self.moves {
            self.steps.push(Step::DeleteEmptied(source.to_owned()));
        }
        Ok(())
    }
}

/// Назва дубліката в тій самій теці: `photo - Copy.jpg`.
fn duplicate_name(
    directory: &str,
    name: &str,
    is_directory: bool,
    placed: &mut PlacedNames,
) -> String {
    let directory = Path::new(directory);
    let entry = generate::Entry {
        directory,
        name,
        is_directory,
    };
    let copy = copy_name(&LocalEntryLookup, directory, entry);
    if placed.contains(&copy) {
        placed.number(&LocalEntryLookup, directory, &copy, is_directory)
    } else {
        copy
    }
}

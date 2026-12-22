//! Файлові операції: ті самі, що робить програма, з відкритою колекцією чи без неї.

use std::env;
use std::error::Error;
use std::io;

use clap::{Args, Subcommand, ValueEnum};
use cv_collection::host::Host;
use cv_core::cancel::Cancel;
use cv_core::path;
use cv_desktop::trash::SystemTrash;
use cv_fileops::archive;
use cv_fileops::operation::{Context, FileOperation};
use cv_fileops::transfer::{self, Transfer};

#[derive(Debug, Args)]
pub(crate) struct Arguments {
    /// Відкрити на час операції цю колекцію
    #[arg(long, value_name = "ТЕКА")]
    collection: Option<String>,
    /// Що зробити після операції, наприклад `undo,redo`
    #[arg(long, value_enum, value_delimiter = ',', value_name = "ДІЇ")]
    then: Vec<Then>,
    /// Показувати поступ
    #[arg(long)]
    progress: bool,
    #[command(subcommand)]
    operation: Operation,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Then {
    Undo,
    Redo,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum Conflict {
    Replace,
    Skip,
    KeepBoth,
}

#[derive(Debug, Subcommand)]
enum Operation {
    /// Скопіювати
    Copy(Placing),
    /// Перенести
    Move(Placing),
    /// Перейменувати
    Rename { path: String, name: String },
    /// Створити порожній файл
    NewFile { directory: String, name: String },
    /// Створити теку
    NewFolder { directory: String, name: String },
    /// Створити посилання
    Link {
        #[arg(required = true)]
        paths: Vec<String>,
        /// Тека, у якій вони з'являться
        #[arg(long)]
        to: String,
    },
    /// Перенести в кошик
    Trash {
        #[arg(required = true)]
        paths: Vec<String>,
    },
    /// Видалити назавжди
    Delete {
        #[arg(required = true)]
        paths: Vec<String>,
    },
    /// Скласти в архів ZIP
    Pack {
        #[arg(required = true)]
        paths: Vec<String>,
        /// Тека, у якій з'явиться архів
        #[arg(long)]
        to: String,
        /// Назва без розширення
        #[arg(long)]
        name: String,
    },
    /// Розпакувати архів у нову теку
    Unpack {
        archive: String,
        /// Тека, у якій вона з'явиться
        #[arg(long)]
        to: String,
    },
}

#[derive(Debug, Args)]
struct Placing {
    #[arg(required = true)]
    paths: Vec<String>,
    /// Тека призначення
    #[arg(long)]
    to: String,
    /// Що робити з однойменними елементами
    #[arg(long, value_enum, default_value = "keep-both")]
    conflict: Conflict,
}

/// Тека, від якої рахуються шляхи в командному рядку.
pub(crate) struct Here(String);

impl Here {
    pub(crate) fn current() -> io::Result<Self> {
        Ok(Self(env::current_dir()?.to_string_lossy().into_owned()))
    }

    pub(crate) fn full(&self, path: &str) -> String {
        path::normalize(path, &self.0)
    }

    fn all(&self, paths: &[String]) -> Vec<String> {
        paths.iter().map(|path| self.full(path)).collect()
    }
}

/// Виконує операцію й повертає помилки кроків, які не вдалися.
pub(crate) fn run(arguments: Arguments) -> Result<Vec<String>, Box<dyn Error>> {
    let here = Here::current()?;

    let (host, cancel) = (Host::new(), Cancel::new());
    if let Some(root) = arguments.collection {
        host.open(&here.full(&root), false, &cancel, &mut |_| ())?;
    }
    let is_shown = arguments.progress;
    let context = Context {
        host: &host,
        trash: &SystemTrash,
        cancel: &cancel,
        report: &|fraction, item| {
            if is_shown {
                let percent = fraction.unwrap_or_default() * 100.0;
                eprintln!("{percent:5.1}% {item}");
            }
        },
        gone: &|_, _| (),
        size_unit_limit: 4096,
    };

    let mut operation = match arguments.operation {
        Operation::Copy(placing) => plan(&placing, false, &here, &cancel)?,
        Operation::Move(placing) => plan(&placing, true, &here, &cancel)?,
        Operation::Rename { path, name } => FileOperation::rename(vec![(here.full(&path), name)])?,
        Operation::NewFile { directory, name } => {
            FileOperation::create_file(&here.full(&directory), &name)?
        }
        Operation::NewFolder { directory, name } => {
            FileOperation::create_directory(&here.full(&directory), &name)?
        }
        Operation::Link { paths, to } => FileOperation::link(here.all(&paths), &here.full(&to)),
        Operation::Trash { paths } => FileOperation::trash(here.all(&paths)),
        Operation::Delete { paths } => FileOperation::delete(here.all(&paths)),
        Operation::Pack { paths, to, name } => {
            println!(
                "{}",
                archive::pack(&here.all(&paths), &here.full(&to), &name, &context)?
            );
            return finish(&host, &[]);
        }
        Operation::Unpack { archive, to } => {
            println!(
                "{}",
                archive::unpack(&here.full(&archive), &here.full(&to), &context)?
            );
            return finish(&host, &[]);
        }
    };
    let mut errors = operation.run(&context);
    for then in arguments.then {
        errors.extend(match then {
            Then::Undo => operation.undo(&context),
            Then::Redo => operation.run(&context),
        });
    }
    finish(&host, &errors)
}

fn plan(
    placing: &Placing,
    moves: bool,
    here: &Here,
    cancel: &Cancel,
) -> cv_fileops::error::Result<FileOperation> {
    let transfer = Transfer {
        sources: here.all(&placing.paths),
        directory: here.full(&placing.to),
        moves,
    };
    let conflict = match placing.conflict {
        Conflict::Replace => transfer::Conflict::Replace,
        Conflict::Skip => transfer::Conflict::Skip,
        Conflict::KeepBoth => transfer::Conflict::KeepBoth,
    };
    transfer.plan(conflict, cancel)
}

fn finish(host: &Host, errors: &[cv_fileops::error::Error]) -> Result<Vec<String>, Box<dyn Error>> {
    host.close()?;
    Ok(errors.iter().map(ToString::to_string).collect())
}

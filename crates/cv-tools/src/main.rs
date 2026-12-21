//! Командний рядок: перевірка колекції, мініатюри, дублікати й файлові операції без вікон.

mod files;
mod media;
mod verify;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};

/// Інструменти розробника програми
#[derive(Debug, Parser)]
#[command(name = "cv-tools", version)]
struct Arguments {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Перевірити, що база колекції справна й збігається з диском. Нічого не змінює
    Verify {
        /// Тека колекції
        root: PathBuf,
        /// Колекція індексує й приховані файли
        #[arg(long)]
        with_hidden: bool,
        /// Перерахувати ще й кожен `p_hash`: це довго
        #[arg(long)]
        with_hashes: bool,
    },
    /// Створити мініатюри й `p_hash`, яких бракує файлам колекції
    Scan {
        /// Тека колекції
        root: String,
    },
    /// Знайти в колекції дублікати
    Duplicates(media::Duplicates),
    /// Виконати файлову операцію так, як її виконує програма
    Files(files::Arguments),
}

fn main() -> ExitCode {
    let problems = match Arguments::parse().command {
        Command::Verify {
            root,
            with_hidden,
            with_hashes,
        } => verify::verify(&root, with_hidden, with_hashes),
        Command::Scan { root } => media::scan(&root),
        Command::Duplicates(arguments) => media::duplicates(&arguments),
        Command::Files(arguments) => files::run(arguments),
    };
    match problems {
        Ok(problems) if problems.is_empty() => {
            println!("Гаразд.");
            ExitCode::SUCCESS
        }
        Ok(problems) => {
            for problem in problems {
                eprintln!("{problem}");
            }
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("cv-tools: {error}");
            ExitCode::FAILURE
        }
    }
}

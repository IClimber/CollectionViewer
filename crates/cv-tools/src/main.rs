//! Командний рядок: перевірка колекції, мініатюри, дублікати, обличчя й файлові операції без
//! вікон.

mod files;
mod media;
mod people;
mod verify;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use cv_media::faces::disable_telemetry;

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
        /// Шукати ще й обличчя
        #[arg(long, value_enum)]
        faces: Option<media::Faces>,
    },
    /// Знайти в колекції дублікати
    Duplicates(media::Duplicates),
    /// Згрупувати обличчя колекції
    Group {
        /// Тека колекції
        root: String,
        /// Лише знайдені після останнього групування
        #[arg(long)]
        new: bool,
    },
    /// Показати людей колекції
    People {
        /// Тека колекції
        root: String,
    },
    /// Виконати файлову операцію так, як її виконує програма
    Files(files::Arguments),
}

fn main() -> ExitCode {
    if let Err(error) = disable_telemetry() {
        eprintln!("cv-tools: {error}");
        return ExitCode::FAILURE;
    }
    let problems = match Arguments::parse().command {
        Command::Verify {
            root,
            with_hidden,
            with_hashes,
        } => verify::verify(&root, with_hidden, with_hashes),
        Command::Scan { root, faces } => media::scan(&root, faces),
        Command::Duplicates(arguments) => media::duplicates(&arguments),
        Command::Group { root, new } => people::group(&root, new),
        Command::People { root } => people::show(&root),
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

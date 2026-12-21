//! Командний рядок: перевірка колекції й файлові операції ядра без вікон.

mod files;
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
    },
    /// Виконати файлову операцію так, як її виконує програма
    Files(files::Arguments),
}

fn main() -> ExitCode {
    let problems = match Arguments::parse().command {
        Command::Verify { root, with_hidden } => verify::verify(&root, with_hidden),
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

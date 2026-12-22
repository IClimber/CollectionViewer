//! Автоматизація робочого процесу: усе, що інакше було б shell-скриптом.
//!
//! Запуск: `cargo xtask <команда>` (псевдонім із `.cargo/config.toml`).

mod design;
mod dist;
mod libs;
mod settings_sample;

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

/// Коротка довідка, яку друкуємо без команди і на невідому команду.
const USAGE: &str = "\
Використання: cargo xtask <команда>

Команди:
  ci      Повна перевірка: формат, clippy без попереджень, тести всього workspace
  fmt     Відформатувати весь код
  design  Згенерувати стилі й розміри з токенів дизайн-системи
  libs    Покласти в lib/ нативні бібліотеки; чого бракує, те завантажується
  dist    Скласти в dist/ готову програму з усім, що їй потрібно
  settings-sample  Записати fixtures/corpora/settings/50-written-by-the-app.input
";

fn main() -> ExitCode {
    let command = env::args().nth(1);
    let result = match command.as_deref() {
        Some("ci") => ci(),
        Some("fmt") => fmt(),
        Some("design") => design::write(),
        Some("libs") => libs::fetch(),
        Some("dist") => dist::build(),
        Some("settings-sample") => settings_sample::write(),
        Some(other) => {
            eprintln!("Невідома команда: {other}\n\n{USAGE}");
            return ExitCode::FAILURE;
        }
        None => {
            eprintln!("{USAGE}");
            return ExitCode::FAILURE;
        }
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Повна перевірка перед комітом.
fn ci() -> Result<(), String> {
    libs::fetch()?;
    cargo(&["fmt", "--all", "--check"])?;
    cargo(&[
        "clippy",
        "--workspace",
        "--all-targets",
        "--",
        "--deny",
        "warnings",
    ])?;
    cargo(&["test", "--workspace", "--all-targets"])?;
    // `--all-targets` не запускає тести в документації, тому вони окремо.
    cargo(&["test", "--workspace", "--doc"])?;
    Ok(())
}

/// Форматування всього коду.
fn fmt() -> Result<(), String> {
    cargo(&["fmt", "--all"])
}

/// Запускає `cargo` з кореня workspace і перетворює невдачу на помилку.
fn cargo(args: &[&str]) -> Result<(), String> {
    let program = cargo_path();
    println!("    => cargo {}", args.join(" "));

    let status = Command::new(&program)
        .args(args)
        .current_dir(workspace_root())
        .status()
        .map_err(|error| format!("не вдалося запустити {}: {error}", program.display()))?;

    if status.success() {
        Ok(())
    } else {
        Err(format!("`cargo {}` завершився невдало", args.join(" ")))
    }
}

/// Шлях до `cargo`: той самий, що запустив цей xtask.
fn cargo_path() -> PathBuf {
    PathBuf::from(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()))
}

/// Корінь workspace: тека над `crates/xtask`, де лежить цей файл.
pub(crate) fn workspace_root() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .unwrap_or_else(|| Path::new("."))
}

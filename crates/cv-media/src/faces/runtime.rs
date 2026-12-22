//! ONNX Runtime: завантаження бібліотеки й моделей.

#![allow(unsafe_code)]

use std::env;
use std::fs;
use std::io;
use std::sync::OnceLock;

use cv_core::beside;
use ort::environment::Environment;
use ort::logging::LogLevel;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;

use crate::error::{Error, Result};

const FILE_NAME: &str = "libonnxruntime.so";
/// Збірка для Linux сама відправляє Microsoft дані про використання, якщо в середовищі процесу
/// немає цієї змінної; викликом функції цього не вимкнути.
const NO_TELEMETRY: &str = "ORT_DISABLE_TELEMETRY";

/// Вимикає телеметрію ONNX Runtime. Без цього обличчя не шукаються.
///
/// # Errors
///
/// У процесі вже є інші потоки: змінювати середовище пізно. Викликати першим рядком `main`.
pub fn disable_telemetry() -> io::Result<()> {
    if fs::read_dir("/proc/self/task")?.count() != 1 {
        return Err(io::Error::other(
            "The environment can only be changed before other threads start.",
        ));
    }
    // SAFETY: потік у процесі один, тож середовища ніхто інший не читає.
    unsafe { env::set_var(NO_TELEMETRY, "1") };
    Ok(())
}

/// Модель, готова до роботи.
pub(super) fn session(model: &str) -> Result<Session> {
    let path = beside::model(model)?;
    build(environment()?, &path)
        .map_err(|error| Error::Model(format!("{}: {error}", path.display())))
}

fn build(environment: &Environment, model: &std::path::Path) -> ort::Result<Session> {
    // Паралельно обробляються самі файли, як і в libvips.
    Session::builder(environment)?
        .with_intra_threads(1)?
        .with_inter_threads(1)?
        .with_parallel_execution(false)?
        .with_optimization_level(GraphOptimizationLevel::All)?
        .with_log_level(LogLevel::Error)?
        .commit_from_file(model)
}

/// Бібліотека, завантажена один раз на всю програму.
fn environment() -> Result<&'static Environment> {
    static ENVIRONMENT: OnceLock<std::result::Result<Environment, String>> = OnceLock::new();
    ENVIRONMENT
        .get_or_init(load)
        .as_ref()
        .map_err(|message| Error::Library(message.clone()))
}

fn load() -> std::result::Result<Environment, String> {
    if env::var_os(NO_TELEMETRY).is_none_or(|value| value != "1") {
        return Err(format!("{NO_TELEMETRY} is not set"));
    }
    let path = beside::library(FILE_NAME).map_err(|error| error.to_string())?;
    ort::init_from(path)
        .map_err(|error| error.to_string())?
        .with_telemetry(false)
        .build()
        .map_err(|error| error.to_string())
}

impl From<ort::Error> for Error {
    fn from(error: ort::Error) -> Self {
        Self::Model(error.to_string())
    }
}

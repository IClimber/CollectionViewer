//! Вікна програми на GTK4.

pub mod app;
pub mod config;
pub mod dialogs;
pub mod files;
pub mod style;
pub mod text;
pub mod time;
pub mod tokens;
pub mod widgets;
pub mod window;

/// Ідентифікатор програми: назва файла `.desktop` і значка вікон.
pub const APP_ID: &str = "io.github.iclimber.CollectionViewer";

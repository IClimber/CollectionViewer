//! Програма: журнал, налаштування, головне вікно.

use std::backtrace::Backtrace;
use std::panic;
use std::path::Path;

use cv_core::log::{Level, Log};
use cv_core::path;
use gtk::prelude::*;
use gtk::{gio, glib};

use crate::config;
use crate::style::{self, Theme};
use crate::window::{MainWindow, Startup};

const LOG_FILE: &str = "CollectionViewer.log";
const SETTINGS_FILE: &str = "settings.json";

/// Журнал програми як приймач повідомлень крейта `log`.
struct Logger(Log);

impl log::Log for Logger {
    fn enabled(&self, metadata: &log::Metadata<'_>) -> bool {
        metadata.level() <= log::Level::Warn
    }

    fn log(&self, record: &log::Record<'_>) {
        if self.enabled(record.metadata()) {
            let level = match record.level() {
                log::Level::Error => Level::Error,
                log::Level::Warn => Level::Warning,
                _ => Level::Information,
            };
            self.0.write(level, &record.args().to_string());
        }
    }

    fn flush(&self) {}
}

/// Відкриває журнал і спрямовує в нього повідомлення програми, GTK і панік. Без журналу
/// програма теж працює.
fn start_logging(file: &Path) {
    let Ok(log) = Log::open(file) else {
        return;
    };
    if log::set_boxed_logger(Box::new(Logger(log))).is_err() {
        return;
    }
    log::set_max_level(log::LevelFilter::Warn);
    // Шляхи до файлів користувача не мають потрапляти в системний журнал.
    glib::log_set_writer_func(|level, fields| {
        let message = fields
            .iter()
            .find(|field| field.key() == "MESSAGE")
            .and_then(glib::LogField::value_str)
            .unwrap_or_default();
        match level {
            glib::LogLevel::Error | glib::LogLevel::Critical => log::error!("{message}"),
            glib::LogLevel::Warning => log::warn!("{message}"),
            _ => {}
        }
        glib::LogWriterOutput::Handled
    });
    let default_hook = panic::take_hook();
    panic::set_hook(Box::new(move |panic| {
        log::error!("{panic}\n{}", Backtrace::force_capture());
        default_hook(panic);
    }));
}

/// Запускає програму; `directory` — тека, з якої почати, інакше це домашня.
#[must_use]
pub fn run(directory: Option<&str>) -> glib::ExitCode {
    let own = config::directory();
    start_logging(&own.join(LOG_FILE));

    let home = glib::home_dir().to_string_lossy().into_owned();
    let working = std::env::current_dir()
        .map_or_else(|_| home.clone(), |path| path.to_string_lossy().into_owned());
    let directory = directory.map_or(home, |directory| path::normalize(directory, &working));

    let app = gtk::Application::builder()
        .application_id(crate::APP_ID)
        // Кожен запуск — окрема програма зі своїм вікном і своєю колекцією.
        .flags(gio::ApplicationFlags::NON_UNIQUE)
        .build();
    app.connect_activate(move |app| {
        // X11 бере значок із самого вікна, Wayland — із файла .desktop з такою назвою.
        gtk::Window::set_default_icon_name(crate::APP_ID);
        let settings_file = own.join(SETTINGS_FILE);
        let settings = config::load(&settings_file);
        style::init(Theme::of(settings.use_dark_mode));
        let window = MainWindow::new(Startup {
            settings,
            settings_file: Some(settings_file),
        });
        match window {
            Ok(window) => {
                window.set_application(Some(app));
                window.start(&directory);
                window.present();
            }
            Err(error) => log::error!("Failed to open the main window: {error}"),
        }
    });
    // Аргументи вже розібрано.
    app.run_with_args::<&str>(&[])
}

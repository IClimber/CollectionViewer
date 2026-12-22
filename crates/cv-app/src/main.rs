//! Файловий менеджер з колекціями, тегами й обличчями.

use cv_app::app;
use gtk::glib;

fn main() -> glib::ExitCode {
    // Першим: змінити середовище можна, лише доки потік один.
    if let Err(error) = cv_media::faces::disable_telemetry() {
        eprintln!("Faces are unavailable: {error}");
    }
    let mut arguments = std::env::args().skip(1);
    let directory = arguments.next();
    if arguments.next().is_some() {
        eprintln!("Usage: collection-viewer [FOLDER]");
        return glib::ExitCode::FAILURE;
    }
    app::run(directory.as_deref())
}

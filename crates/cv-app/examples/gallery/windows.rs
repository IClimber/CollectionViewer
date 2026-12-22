//! Головне вікно та його діалоги.

use std::path::Path;
use std::time::Duration;

use cv_app::config;
use cv_app::files::FileView;
use cv_app::style;
use cv_app::window::{MainWindow, Startup};
use cv_core::settings::{DisplayMode, Settings, Theme};
use gtk::prelude::*;
use gtk::{gio::prelude::ActionGroupExt, glib};

use crate::render::{save, wait_for_frames};

/// Записує вікно, відкрите в теці `shown`, в обох виглядах і темах, і діалоги з нього.
pub(crate) fn record(directory: &Path, shown: &str) {
    let typical = config::load(Path::new("/nonexistent"));
    for (name, display_mode, theme) in [
        ("WindowIcons-dark", DisplayMode::IconView, Theme::Dark),
        ("WindowIcons-light", DisplayMode::IconView, Theme::Light),
        ("WindowList-dark", DisplayMode::ListView, Theme::Dark),
        ("WindowList-light", DisplayMode::ListView, Theme::Light),
    ] {
        style::set_theme(theme);
        let window = MainWindow::new(Startup {
            settings: Settings {
                display_mode,
                theme,
                quick_access: vec![shown.to_owned()],
                ..typical.clone()
            },
            settings_file: None,
        })
        .unwrap();
        window.start(shown);
        window.present();
        wait(&window, Duration::from_millis(1500));
        window
            .shown_files()
            .select_where(|entry| !entry.is_directory());
        let view = find(window.upcast_ref()).unwrap();
        let first = window.shown_files().selected_positions().minimum();
        view.select_only(first);
        wait(&window, Duration::from_millis(300));
        save(window.upcast_ref(), &directory.join(format!("{name}.png")));

        if display_mode == DisplayMode::ListView {
            let theme = if theme == Theme::Dark {
                "dark"
            } else {
                "light"
            };
            for (action, name) in [("properties", "Properties"), ("settings", "Settings")] {
                ActionGroupExt::activate_action(&window, action, None);
                wait(&window, Duration::from_millis(500));
                let dialog = gtk::Window::list_toplevels()
                    .into_iter()
                    .filter_map(|widget| widget.downcast::<gtk::Window>().ok())
                    .find(|other| other.transient_for().as_ref() == Some(window.upcast_ref()))
                    .unwrap();
                save(
                    dialog.upcast_ref(),
                    &directory.join(format!("{name}-{theme}.png")),
                );
                dialog.close();
            }
            // Закриті налаштування повертають тему свого вікна.
            wait_for_frames(&window);
        }
        window.close();
    }
}

fn wait(window: &MainWindow, time: Duration) {
    glib::MainContext::default().block_on(glib::timeout_future(time));
    wait_for_frames(window);
}

fn find(widget: &gtk::Widget) -> Option<FileView> {
    if let Some(view) = widget.downcast_ref::<FileView>() {
        return Some(view.clone());
    }
    std::iter::successors(widget.first_child(), gtk::Widget::next_sibling)
        .find_map(|child| find(&child))
}

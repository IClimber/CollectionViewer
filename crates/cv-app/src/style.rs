//! Вигляд програми: ресурси, шрифти, стилі дизайн-системи й дві теми.

use cv_core::beside;
use gtk::prelude::*;
use gtk::{gdk, gio};
use pango::prelude::FontMapExt;

/// Де в ресурсах лежить усе, що належить вікнам.
pub const RESOURCES: &str = "/io/github/iclimber/CollectionViewer";

/// Шрифти, з якими постачається програма: у систему вони не встановлюються.
const FONTS: [&str; 3] = [
    "Inter-Regular.ttf",
    "Inter-SemiBold.ttf",
    "FiraCodeNerdFont-Regular.ttf",
];

/// Тема програми.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Theme {
    /// Темна.
    Dark,
    /// Світла.
    Light,
}

impl Theme {
    /// Тема з налаштування «Use dark mode».
    #[must_use]
    pub fn of(use_dark_mode: bool) -> Self {
        if use_dark_mode {
            Self::Dark
        } else {
            Self::Light
        }
    }

    fn file(self) -> &'static str {
        match self {
            Self::Dark => "dark.css",
            Self::Light => "light.css",
        }
    }
}

thread_local! {
    /// Кольори теми, яку зараз показано.
    static COLORS: gtk::CssProvider = gtk::CssProvider::new();
}

/// Готує вигляд вікон. Викликається один раз, після того, як GTK запустився.
///
/// # Panics
///
/// Якщо ресурси, вбудовані в саму програму, зіпсовані.
pub fn init(theme: Theme) {
    #[allow(clippy::expect_used)] // Ресурси лежать у самій програмі.
    gio::resources_register_include!("collection-viewer.gresource").expect("built-in resources");
    let Some(display) = gdk::Display::default() else {
        return;
    };

    // Стандартна тема GTK, а не системна: під стилями програми вона всюди має бути однаковою.
    gtk::Settings::for_display(&display).set_gtk_theme_name(Some("Default"));
    gtk::IconTheme::for_display(&display).add_resource_path(&format!("{RESOURCES}/icons"));
    add_fonts();
    set_theme(theme);
    let (tokens, components) = (gtk::CssProvider::new(), gtk::CssProvider::new());
    load(&tokens, "tokens.css");
    load(&components, "components.css");
    for styles in [tokens, COLORS.with(Clone::clone), components] {
        gtk::style_context_add_provider_for_display(
            &display,
            &styles,
            gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
        );
    }
}

/// Показує іншу тему в усіх відкритих вікнах.
pub fn set_theme(theme: Theme) {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    gtk::Settings::for_display(&display)
        .set_gtk_application_prefer_dark_theme(theme == Theme::Dark);
    COLORS.with(|colors| load(colors, theme.file()));
}

fn load(styles: &gtk::CssProvider, file: &str) {
    styles.load_from_resource(&format!("{RESOURCES}/style/{file}"));
}

/// Без шрифту програма працює далі з тим, що є в системі.
fn add_fonts() {
    let Some(fonts) = font_map() else {
        log::warn!("Fonts were not added: no font map");
        return;
    };
    for name in FONTS {
        let added = beside::font(name)
            .map_err(|error| error.to_string())
            .and_then(|path| {
                fonts
                    .add_font_file(&path)
                    .map_err(|error| format!("{}: {error}", path.display()))
            });
        if let Err(error) = added {
            log::warn!("Font was not added: {error}");
        }
    }
}

/// Шрифти, з яких малюють усі віджети.
fn font_map() -> Option<pango::FontMap> {
    gtk::Label::new(None).pango_context().font_map()
}

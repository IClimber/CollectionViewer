//! Вигляд береться з дизайн-системи, а не з чисел, розкиданих по коду.

use std::path::{Path, PathBuf};

use cv_app::style;
use cv_app::tokens::{
    ICON_MD, ICON_SM, SIZE_AVATAR, SIZE_CONTROL, SIZE_CONTROL_LG, SIZE_CONTROL_SM, SIZE_ICON,
    SIZE_STATUS, SIZE_THUMB_XXL,
};
use cv_app::widgets::entry::{FileRow, FileTile, PersonTile};
use cv_app::widgets::{
    Choice, PathBar, Picture, SearchChip, Size, StatusBar, TagField, TextField, button, icon,
    icon_button, label, primary_button, select, stack,
};
use cv_core::settings::{IconSize, Theme};
use gtk::prelude::*;
use gtk::{gdk, graphene};

use crate::screen::{Screen, drawn, find, settle, with_class};

const THEMES: [(Theme, &str); 2] = [
    (
        Theme::Light,
        include_str!("../../resources/style/light.css"),
    ),
    (Theme::Dark, include_str!("../../resources/style/dark.css")),
];

fn size_of(widget: &impl IsA<gtk::Widget>) -> (i32, i32) {
    let page = stack(gtk::Orientation::Vertical, &[]);
    let row = stack(gtk::Orientation::Horizontal, &[]);
    row.append(widget);
    page.append(&row);
    let window = Screen::get().show(&page);
    settle(&window);
    #[allow(clippy::cast_possible_truncation)]
    let size = {
        let bounds = widget.compute_bounds(&row).unwrap();
        (bounds.width() as i32, bounds.height() as i32)
    };
    window.destroy();
    size
}

#[gtk::test]
fn controls_have_the_heights_of_the_design() {
    for (name, height) in [
        ("button", size_of(&button("Cancel")).1),
        ("primary button", size_of(&primary_button("Save")).1),
        ("text field", size_of(&TextField::default()).1),
        ("path bar", size_of(&PathBar::default()).1),
        (
            "number field",
            size_of(&cv_app::widgets::number_field(0, 9)).1,
        ),
        ("tag field", size_of(&TagField::new("Select tags…")).1),
        ("select", size_of(&select(&["Name", "Date"])).1),
        ("choice", size_of(&Choice::new(&["List", "Icons"])).1),
    ] {
        assert_eq!(height, SIZE_CONTROL, "{name}");
    }

    let small = Choice::small(&[(icon::LIST_VIEW, "List"), (icon::ICON_VIEW, "Icons")]);
    assert_eq!(size_of(&small).1, SIZE_CONTROL_SM);
    for (size, side) in [
        (Size::Small, SIZE_CONTROL_SM),
        (Size::Normal, SIZE_CONTROL),
        (Size::Large, SIZE_CONTROL_LG),
    ] {
        assert_eq!(
            size_of(&icon_button(icon::COPY, size, "Copy")),
            (side, side)
        );
    }
    assert_eq!(size_of(&StatusBar::default()).1, SIZE_STATUS);
}

#[gtk::test]
fn the_link_mark_follows_the_size_of_the_tile_and_is_small_in_a_row() {
    for (picture, mark) in [
        // Зображення, вдвічі ширше за свою висоту, стоїть посередині квадратного місця.
        (
            Picture::thumbnail(IconSize::Largest),
            graphene::Rect::new(160.0, 110.0, 32.0, 32.0),
        ),
        (
            Picture::thumbnail(IconSize::Large),
            graphene::Rect::new(110.0, 73.0, 32.0, 32.0),
        ),
        (
            Picture::thumbnail(IconSize::Small),
            graphene::Rect::new(72.0, 47.0, 24.0, 24.0),
        ),
        (
            Picture::thumbnail(IconSize::ExtraSmall),
            graphene::Rect::new(57.0, 38.5, 16.0, 16.0),
        ),
        (Picture::icon(), graphene::Rect::new(10.0, 10.0, 12.0, 12.0)),
    ] {
        picture.set_link(true);
        picture.set_paintable(Some(gdk::Paintable::new_empty(200, 100)));
        let window = Screen::get().show(&picture);
        settle(&window);
        let emblem = picture.first_child().unwrap();
        assert_eq!(emblem.compute_bounds(&picture), Some(mark));
        window.destroy();
    }
}

#[gtk::test]
fn size_of_an_entry_does_not_depend_on_its_text() {
    let long = "A very long name of a file. ".repeat(20);
    let sizes = ["a", &long].map(|name| {
        let (tile, row, person) = (
            FileTile::default(),
            FileRow::default(),
            PersonTile::default(),
        );
        tile.set_name(name);
        row.set_name(name);
        person.set_person(Some(name), "Unnamed", name);
        assert_eq!(tile.picture().preferred_size().0.width(), SIZE_THUMB_XXL);
        assert_eq!(row.picture().preferred_size().0.width(), SIZE_ICON);
        assert!(size_of(&person).0 > SIZE_AVATAR);
        [size_of(&tile), size_of(&row), size_of(&person)]
    });
    assert_eq!(sizes[0], sizes[1]);
}

/// Чи малює віджет щось кольором `name` із теми `styles`.
fn draws(widget: &impl IsA<gtk::Widget>, styles: &str, name: &str) -> bool {
    let (_, rest) = styles.split_once(&format!("--{name}: ")).unwrap();
    let (value, _) = rest.split_once(';').unwrap();
    let colour = gdk::RGBA::parse(value).unwrap().to_string();
    let drawn = drawn(widget.upcast_ref());
    str::from_utf8(&drawn).unwrap().contains(&colour)
}

/// Значок без файла чи без рядка в `resources.gresource.xml` GTK замінив би знаком помилки.
#[gtk::test]
fn every_icon_is_in_the_program() {
    let source = include_str!("../../src/widgets/icon.rs");
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/icons/scalable/actions");
    for file in files(&folder, "svg") {
        let name = file.file_stem().unwrap().to_str().unwrap();
        let drawing = std::fs::read_to_string(&file).unwrap();
        let size = if drawing.contains(&format!("width=\"{ICON_SM}\"")) {
            "small"
        } else {
            "large"
        };
        assert!(
            source.contains(&format!("Icon::{size}(\"{name}\")")),
            "{name}"
        );
    }

    let window = Screen::get().show(&label("Text", &[]));
    let theme = gtk::IconTheme::for_display(&gtk::prelude::WidgetExt::display(&window));
    let styles = include_str!("../../resources/style/components.css");
    let used =
        [source, styles].map(|text| text.split('"').filter(|part| part.ends_with("-symbolic")));
    for name in used.into_iter().flatten() {
        assert!(theme.has_icon(name), "{name}");
    }
    window.destroy();
}

#[gtk::test]
fn icons_have_the_size_of_the_design_and_the_colour_of_the_text() {
    let page = stack(gtk::Orientation::Vertical, &[]);
    let (large, small) = (
        icon_button(icon::COPY, Size::Large, "Copy"),
        icon_button(icon::CLOSE, Size::Small, "Close"),
    );
    page.append(&large);
    page.append(&small);
    let window = Screen::get().show(&page);

    for (theme, styles) in THEMES {
        style::set_theme(theme);
        settle(&window);
        for (button, side) in [(&large, ICON_MD), (&small, ICON_SM)] {
            let image: gtk::Image = find(button);
            assert_eq!(image.height(), side);
            assert!(draws(&image, styles, "text"), "{theme:?} {side}");
        }
    }
    window.destroy();
}

/// Під курсором усе: увімкнене лишається кольором увімкненого, решта — кольором наведення.
#[gtk::test]
fn switched_on_keeps_its_grey_under_the_pointer() {
    let choice = Choice::new(&["List", "Icons"]);
    let segments = choice.buttons();
    let on = icon_button(icon::TAGS, Size::Large, "Tags");
    on.add_css_class("on");
    let off = icon_button(icon::TAGS, Size::Large, "Tags");
    let search = SearchChip::default();
    search.set_search("#sea", 3, true);
    let tags = TagField::new("Select tags…");
    tags.set_chosen(["sea".to_owned()]);

    let page = stack(gtk::Orientation::Vertical, &[]);
    page.append(&choice);
    page.append(&on);
    page.append(&off);
    page.append(&search);
    page.append(&tags);
    let window = Screen::get().show(&page);
    let looks: [(gtk::Widget, &str); 6] = [
        (segments[0].clone().upcast(), "bg-active"),
        (on.upcast(), "bg-active"),
        (search.upcast(), "bg-active"),
        (with_class(&tags, "tag"), "bg-active"),
        (segments[1].clone().upcast(), "bg-hover"),
        (off.upcast(), "bg-hover"),
    ];
    for (widget, _) in &looks {
        widget.set_state_flags(gtk::StateFlags::PRELIGHT, false);
    }

    for (theme, styles) in THEMES {
        style::set_theme(theme);
        settle(&window);
        for (widget, colour) in &looks {
            assert!(
                draws(widget, styles, colour),
                "{theme:?} {colour} {widget:?}"
            );
        }
    }
    window.destroy();
}

#[gtk::test]
fn theme_changes_in_open_windows() {
    let text = label("Text", &[]);
    let window = Screen::get().show(&text);
    let dark = text.color();

    style::set_theme(Theme::Light);
    settle(&window);
    let light = text.color();
    style::set_theme(Theme::Dark);
    settle(&window);

    assert!(dark.red() > 0.5 && light.red() < 0.5, "{dark} {light}");
    assert_eq!(text.color(), dark);
    window.destroy();
}

#[gtk::test]
fn windows_use_the_fonts_of_the_program() {
    let text = label("Text", &[]);
    let window = Screen::get().show(&text);
    let font = text
        .pango_context()
        .load_font(&text.pango_context().font_description().unwrap());

    assert_eq!(font.unwrap().describe().family().unwrap(), "Inter");
    window.destroy();
}

fn files(directory: &Path, extension: &str) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(files(&path, extension));
        } else if path.extension().is_some_and(|own| own == extension) {
            found.push(path);
        }
    }
    found
}

/// Кольори й розміри — лише змінні: власні розміри вікон оголошено на початку файла.
#[test]
fn styles_use_only_variables() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("resources/style/components.css");
    let styles = std::fs::read_to_string(path).unwrap();
    let (_, rules) = styles.split_once("\n}\n").unwrap();
    let raw: Vec<&str> = rules
        .lines()
        .filter(|line| line.contains(':'))
        .filter(|line| {
            let has_number = line
                .split(|character: char| !character.is_ascii_alphanumeric())
                .any(|word| {
                    word.strip_suffix("px")
                        .is_some_and(|number| number.parse::<u32>().is_ok())
                });
            has_number || line.contains(": #") || line.contains("rgb")
        })
        .collect();
    assert_eq!(raw, [""; 0]);
}

/// Код бере розміри з токенів, а кольорів не знає зовсім.
#[test]
fn code_has_no_colours() {
    let sources = files(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), "rs");
    assert!(sources.len() > 10);
    for path in sources {
        let source = std::fs::read_to_string(&path).unwrap();
        assert!(!source.contains("RGBA::new"), "{}", path.display());
        assert!(!source.contains("RGBA::parse"), "{}", path.display());
    }
}

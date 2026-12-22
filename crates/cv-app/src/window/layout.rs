//! З чого складається вікно: панелі, місця збоку, список, рядок стану.

use std::rc::Rc;

use cv_core::settings::DisplayMode;
use gtk::prelude::*;

use super::commands;
use crate::files::{FileView, Pictures};
use crate::tokens::SIZE_SIDEBAR;
use crate::widgets::choice::index_in;
use crate::widgets::{
    Glyph, SearchChip, Size, StatusBar, TextField, bar_separator, floating_hint, hide_hints_behind,
    icon, icon_button, label, set_class, stack,
};

/// Найменші розміри вікна й списку.
const MIN_WIDTH: i32 = 920;
const MIN_HEIGHT: i32 = 400;
const MIN_LIST_WIDTH: i32 = 200;

/// Віджети вікна, до яких звертаються команди.
#[derive(Debug)]
pub(super) struct Layout {
    pub(super) root: gtk::Overlay,
    pub(super) back_history: gtk::Button,
    pub(super) forward_history: gtk::Button,
    pub(super) path: TextField,
    pub(super) search: TextField,
    pub(super) close_search: gtk::Button,
    pub(super) chip: SearchChip,
    pub(super) sort: gtk::MenuButton,
    sort_arrow: Glyph,
    pub(super) more: gtk::MenuButton,
    collection: CollectionTools,
    pub(super) sidebar: gtk::Box,
    pub(super) sidebar_place: gtk::ScrolledWindow,
    pub(super) files: FileView,
    pub(super) rename_bar: gtk::Box,
    pub(super) new_name: TextField,
    pub(super) status: StatusBar,
    /// Що зробить кидання: біля вказівника, поверх усього вікна.
    pub(super) drop_hint: gtk::Label,
}

impl Layout {
    pub(super) fn new(pictures: &Rc<Pictures>) -> Self {
        let root = gtk::Overlay::new();
        let column = stack(gtk::Orientation::Vertical, &[]);
        column.set_size_request(MIN_WIDTH, MIN_HEIGHT);

        let back_history = arrow_button(Size::Normal, "Recent locations");
        let forward_history = arrow_button(Size::Normal, "Recent locations");
        let path = TextField::default();
        path.set_hexpand(true);
        path.set_valign(gtk::Align::Center);
        let search = TextField::new("Search");
        search.add_css_class("search");
        search.set_leading_icon(icon::SEARCH);
        search.set_valign(gtk::Align::Center);
        let close_search = icon_button(icon::CLOSE, Size::Small, "Close search results");
        close_search.set_action_name(Some("win.close-search"));
        close_search.set_visible(false);
        search.add_button(&close_search);
        let navigation = navigation(&back_history, &forward_history, &path, &search);

        let chip = SearchChip::default();
        chip.set_visible(false);
        chip.set_valign(gtk::Align::Center);
        let chip_end = bar_separator();
        chip.bind_property("visible", &chip_end, "visible")
            .sync_create()
            .build();
        let sort_arrow = Glyph::small(icon::ASCENDING);
        let sort = menu_button("Sort by", &sort_arrow, Some("Sort"));
        let more = menu_button("More", &Glyph::new(icon::MORE), None);
        let right = stack(gtk::Orientation::Horizontal, &["gap-1"]);
        right.set_halign(gtk::Align::End);
        right.set_hexpand(true);
        right.append(&chip);
        right.append(&chip_end);
        right.append(&sort);
        right.append(&more);
        let collection = CollectionTools::new();
        let tools = tools(&collection);
        tools.append(&right);

        let sidebar = stack(gtk::Orientation::Vertical, &["sidebar"]);
        let sidebar_place = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .child(&sidebar)
            .build();
        let files = FileView::new(pictures);
        files.set_vexpand(true);
        let new_name = TextField::default();
        new_name.set_hexpand(true);
        let rename_bar = stack(gtk::Orientation::Horizontal, &["rename-bar", "gap-3"]);
        rename_bar.append(&label("New name", &["text-small", "muted"]));
        rename_bar.append(&new_name);
        rename_bar.set_visible(false);
        let list = stack(gtk::Orientation::Vertical, &[]);
        list.set_size_request(MIN_LIST_WIDTH, -1);
        list.append(&files);
        list.append(&rename_bar);
        let panes = gtk::Paned::builder()
            .start_child(&sidebar_place)
            .end_child(&list)
            .resize_start_child(false)
            .shrink_start_child(false)
            .shrink_end_child(false)
            // Останній піксель бічної панелі — лінія, якою її тягнуть.
            .position(SIZE_SIDEBAR - 1)
            .vexpand(true)
            .build();

        let status = StatusBar::default();
        for part in [
            navigation.upcast_ref::<gtk::Widget>(),
            tools.upcast_ref(),
            panes.upcast_ref(),
            status.upcast_ref(),
        ] {
            column.append(part);
        }
        root.set_child(Some(&column));
        let drop_hint = floating_hint("", gtk::Align::Center);
        drop_hint.set_visible(false);
        root.add_overlay(&drop_hint);

        Self {
            root,
            back_history,
            forward_history,
            path,
            search,
            close_search,
            chip,
            sort,
            sort_arrow,
            more,
            collection,
            sidebar,
            sidebar_place,
            files,
            rename_bar,
            new_name,
            status,
            drop_hint,
        }
    }

    /// Кнопки колекції: без неї — лише та, що відкриває.
    pub(super) fn show_collection(&self, is_open: bool, with_tags: bool) {
        self.collection.open.set_visible(!is_open);
        for tool in &self.collection.opened {
            tool.set_visible(is_open);
        }
        set_class(&self.collection.tags, "on", with_tags);
    }

    /// Стрілка, під якою решта способів створити мініатюри.
    pub(super) fn more_scans(&self) -> &gtk::Button {
        &self.collection.more_scans
    }

    /// Стрілка на кнопці Sort.
    pub(super) fn show_sorting(&self, is_reversed: bool) {
        self.sort_arrow.set_text(if is_reversed {
            icon::DESCENDING
        } else {
            icon::ASCENDING
        });
    }

    /// Перемикач вигляду в рядку стану.
    pub(super) fn show_display_mode(&self, mode: DisplayMode) {
        self.status
            .view()
            .set_selected(index_in(&DisplayMode::ALL, &mode));
    }
}

/// Кнопки панелі інструментів для роботи з колекцією.
#[derive(Debug)]
struct CollectionTools {
    open: gtk::Button,
    /// Видно, доки колекція відкрита.
    opened: Vec<gtk::Widget>,
    more_scans: gtk::Button,
    tags: gtk::Button,
}

impl CollectionTools {
    fn new() -> Self {
        // Та сама кнопка, тільки ввімкнена: клік по ній колекцію закриває.
        let close = command_button(icon::COLLECTION, Size::Large, "close-collection");
        close.add_css_class("on");
        let more_scans = arrow_button(
            Size::Large,
            "More ways to generate (current folder and subfolders)",
        );
        let scan = split(
            &command_button(icon::THUMBNAILS, Size::Large, "generate"),
            &more_scans,
        );
        let duplicates = command_button(icon::DUPLICATES, Size::Large, "find-duplicates");
        let people = command_button(icon::PEOPLE, Size::Large, "people");
        let tags = command_button(icon::TAGS, Size::Large, "show-tags");
        Self {
            open: command_button(icon::COLLECTION, Size::Large, "open-collection"),
            opened: vec![
                close.upcast(),
                scan.upcast(),
                duplicates.upcast(),
                people.upcast(),
                tags.clone().upcast(),
            ],
            more_scans,
            tags,
        }
    }
}

/// Панель переходів.
fn navigation(
    back_history: &gtk::Button,
    forward_history: &gtk::Button,
    path: &TextField,
    search: &TextField,
) -> gtk::Box {
    let navigation = stack(gtk::Orientation::Horizontal, &["bar"]);
    for (glyph, command, history) in [
        (icon::BACK, "go-back", back_history),
        (icon::FORWARD, "go-forward", forward_history),
    ] {
        let button = command_button(glyph, Size::Normal, command);
        navigation.append(&split(&button, history));
    }
    navigation.append(&command_button(icon::RELOAD, Size::Normal, "reload"));
    navigation.append(&command_button(
        icon::TERMINAL,
        Size::Normal,
        "open-terminal",
    ));
    navigation.append(&bar_separator());
    navigation.append(path);
    navigation.append(search);
    navigation
}

/// Панель інструментів: її лівий край, з командами над файлами.
fn tools(collection: &CollectionTools) -> gtk::Box {
    let tools = stack(gtk::Orientation::Horizontal, &["bar"]);
    tools.append(&collection.open);
    for tool in &collection.opened {
        tools.append(tool);
    }
    for group in [
        &[
            (icon::NEW_FILE, "new-file"),
            (icon::NEW_FOLDER, "new-folder"),
        ][..],
        &[
            (icon::CUT, "cut"),
            (icon::COPY, "copy"),
            (icon::PASTE, "paste"),
            (icon::RENAME, "rename"),
            (icon::TRASH, "trash"),
        ],
    ] {
        tools.append(&bar_separator());
        for (glyph, command) in group {
            tools.append(&command_button(glyph, Size::Large, command));
        }
    }
    tools
}

/// Кнопка команди; підказка каже й про її клавіші.
fn command_button(glyph: &str, size: Size, command: &str) -> gtk::Button {
    let button = icon_button(glyph, size, &commands::tip(command));
    button.set_action_name(Some(&format!("win.{command}")));
    button
}

/// Кнопка зі стрілкою збоку, під якою меню.
fn split(main: &gtk::Button, arrow: &gtk::Button) -> gtk::Box {
    let split = stack(gtk::Orientation::Horizontal, &["split"]);
    main.add_css_class("main");
    split.append(main);
    split.append(arrow);
    split
}

fn arrow_button(size: Size, tip: &str) -> gtk::Button {
    let button = icon_button(icon::DROP_DOWN, size, tip);
    button.add_css_class("arrow");
    button
}

/// Кнопка з меню: значок або значок із написом.
fn menu_button(tip: &str, glyph: &Glyph, text: Option<&str>) -> gtk::MenuButton {
    let content = stack(gtk::Orientation::Horizontal, &["gap-2"]);
    content.set_halign(gtk::Align::Center);
    content.append(glyph);
    if let Some(text) = text {
        content.append(&gtk::Label::new(Some(text)));
    }
    let button = gtk::MenuButton::builder()
        .child(&content)
        .valign(gtk::Align::Center)
        .build();
    // Вигляд має кнопка всередині: вузли `menubutton > button.toggle`.
    if let Some(inner) = button.first_child() {
        inner.set_css_classes(if text.is_some() {
            &["btn", "ghost", "lg"]
        } else {
            &["icon-btn", "lg"]
        });
    }
    crate::widgets::button::describe(&button, tip);
    // Меню тут створює GTK, щоразу нове, коли змінилися пункти.
    button.connect_popover_notify(|button| {
        if let Some(popover) = button.popover() {
            hide_hints_behind(&popover);
        }
    });
    button
}

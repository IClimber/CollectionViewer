//! З чого складається вікно: панелі, місця збоку, список, рядок стану.

use std::rc::Rc;

use cv_core::settings::DisplayMode;
use gtk::prelude::*;

use super::commands;
use crate::files::{FileView, Pictures};
use crate::tokens::SIZE_SIDEBAR;
use crate::widgets::choice::index_in;
use crate::widgets::{
    Glyph, SearchChip, Size, StatusBar, TextField, bar_separator, floating_hint, icon, icon_button,
    label, stack,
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

        let back_history = history_button();
        let forward_history = history_button();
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
        let tools = tools();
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
        let drop_hint = floating_hint("");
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
            sidebar,
            sidebar_place,
            files,
            rename_bar,
            new_name,
            status,
            drop_hint,
        }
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

/// Панель переходів.
fn navigation(
    back_history: &gtk::Button,
    forward_history: &gtk::Button,
    path: &TextField,
    search: &TextField,
) -> gtk::Box {
    let navigation = stack(gtk::Orientation::Horizontal, &["bar"]);
    navigation.append(&split(icon::BACK, "go-back", back_history));
    navigation.append(&split(icon::FORWARD, "go-forward", forward_history));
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
fn tools() -> gtk::Box {
    let tools = stack(gtk::Orientation::Horizontal, &["bar"]);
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
        if tools.first_child().is_some() {
            tools.append(&bar_separator());
        }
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

/// Кнопка переходу з історією збоку.
fn split(glyph: &str, command: &str, history: &gtk::Button) -> gtk::Box {
    let split = stack(gtk::Orientation::Horizontal, &["split"]);
    let main = command_button(glyph, Size::Normal, command);
    main.add_css_class("main");
    split.append(&main);
    split.append(history);
    split
}

fn history_button() -> gtk::Button {
    let button = icon_button(icon::DROP_DOWN, Size::Normal, "Recent locations");
    button.add_css_class("history");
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
    button
}

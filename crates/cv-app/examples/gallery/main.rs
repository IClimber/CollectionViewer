//! Галерея компонентів: звірка вигляду з прев'ю дизайн-системи.
//!
//! `cargo run --example gallery -- <тека>` записує кожен компонент картинкою в обох темах, на
//! окремому екрані, а з другою текою — ще й головне вікно, відкрите в ній, і його діалоги.
//! `CV_SHOW=1 cargo run --example gallery` відкриває вікно з компонентами на своєму.

#![allow(clippy::unwrap_used)]

mod render;
mod windows;

use std::path::{Path, PathBuf};

use cv_app::style;
use cv_app::tokens::SIZE_AVATAR_SM;
use cv_app::widgets::entry::{
    FileHeader, FileRow, FileTile, PersonTile, Place, place_heading, set_drop_target,
    set_hidden_item,
};
use cv_app::widgets::face_photo::{Selecting, face_avatar};
use cv_app::widgets::form::{Form, card};
use cv_app::widgets::icon::Icon;
use cv_app::widgets::{
    Choice, FacePhoto, PathBar, Picture, SearchChip, Size, SliderField, StatusBar, TagField,
    TextField, bar_separator, button, check_button, floating_hint, ghost_button, icon, icon_button,
    label, labelled, line, message, number_field, primary_button, select, stack,
};
use cv_core::settings::{IconSize, Settings, SortBy, Theme};
use cv_desktop::places;
use gtk::prelude::*;
use gtk::{Orientation, StateFlags, gdk, gio, glib, graphene, pango};

use render::{save, wait_for_frames};

fn main() {
    gtk::init().unwrap();
    style::init(Theme::Dark);
    let window = gtk::Window::builder()
        .title("Components")
        .default_width(960)
        .default_height(720)
        .build();

    match std::env::args_os().nth(1) {
        Some(directory) => {
            let directory = PathBuf::from(directory);
            record(&window, &directory);
            if let Some(shown) = std::env::args().nth(2) {
                windows::record(&directory, &shown);
            }
        }
        None => show(&window),
    }
}

/// Усі компоненти один під одним.
fn show(window: &gtk::Window) {
    let theme = Choice::new(&["Dark", "Light"]);
    theme.connect_selected_notify(|theme| {
        style::set_theme([Theme::Dark, Theme::Light][theme.selected() as usize]);
    });
    let all = stack(Orientation::Vertical, &["pad-4", "gap-4"]);
    all.append(&theme);
    for (name, page) in pages() {
        all.append(&label(name, &["text-heading"]));
        all.append(&page());
    }
    window.set_child(Some(&gtk::ScrolledWindow::builder().child(&all).build()));

    let main_loop = glib::MainLoop::new(None, false);
    window.connect_close_request(glib::clone!(
        #[strong]
        main_loop,
        move |_| {
            main_loop.quit();
            glib::Propagation::Proceed
        }
    ));
    window.present();
    main_loop.run();
}

/// Кожен компонент окремою картинкою.
fn record(window: &gtk::Window, directory: &Path) {
    std::fs::create_dir_all(directory).unwrap();
    for (theme, suffix) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        style::set_theme(theme);
        for (name, page) in pages() {
            let page = page();
            page.set_valign(gtk::Align::Start);
            window.set_child(Some(&page));
            window.present();
            wait_for_frames(window);
            let file = directory.join(format!("{name}-{suffix}.png"));
            save(window.upcast_ref(), &file);
        }
    }
    window.destroy();
}

type Page = (&'static str, fn() -> gtk::Box);

fn pages() -> Vec<Page> {
    vec![
        ("Button", buttons),
        ("IconButton", icon_buttons),
        ("Checkbox", checkboxes),
        ("ChoiceButtons", choices),
        ("TextField", text_fields),
        ("Select", selects),
        ("TagField", tag_fields),
        ("Slider", sliders),
        ("PathBar", path_bars),
        ("Toolbar", toolbar),
        ("StatusBar", status_bars),
        ("SearchChip", search_chips),
        ("ContextMenu", menu),
        ("FloatingHint", hints),
        ("Progress", progress),
        ("SettingsCard", settings_card),
        ("Dialog", dialog_body),
        ("Sidebar", sidebar),
        ("FileRow", file_rows),
        ("FileTile", file_tiles),
        ("PersonTile", person_tiles),
        ("FaceBox", face_boxes),
        ("LinkEmblem", link_emblems),
    ]
}

fn page() -> gtk::Box {
    stack(Orientation::Vertical, &["pad-4", "gap-4"])
}

fn row() -> gtk::Box {
    stack(Orientation::Horizontal, &["gap-6"])
}

fn captioned(text: &str, widget: &impl IsA<gtk::Widget>) -> gtk::Box {
    let group = stack(Orientation::Vertical, &["gap-1"]);
    group.append(&label(text, &["text-caption", "muted"]));
    group.append(widget);
    group
}

fn hovered<W: IsA<gtk::Widget>>(widget: W) -> W {
    widget.set_state_flags(StateFlags::PRELIGHT, false);
    widget
}

fn disabled<W: IsA<gtk::Widget>>(widget: W) -> W {
    widget.set_sensitive(false);
    widget
}

fn buttons() -> gtk::Box {
    let page = page();
    let looks = row();
    looks.append(&captioned("Default", &button("Cancel")));
    looks.append(&captioned("Hover", &hovered(button("Cancel"))));
    looks.append(&captioned("Primary", &primary_button("Save")));
    looks.append(&captioned(
        "Primary, hover",
        &hovered(primary_button("Save")),
    ));
    looks.append(&captioned("Disabled", &disabled(primary_button("Save"))));
    looks.append(&captioned(
        "Ghost (toolbar)",
        &ghost_button(icon::ASCENDING, "Sort"),
    ));
    page.append(&looks);
    page
}

fn icon_buttons() -> gtk::Box {
    let page = page();
    let large = row();
    let group = stack(Orientation::Horizontal, &["gap-1"]);
    for (icon, tip) in [
        (icon::NEW_FILE, "New file"),
        (icon::COPY, "Copy"),
        (icon::TRASH, "Move to trash"),
    ] {
        group.append(&icon_button(icon, Size::Large, tip));
    }
    large.append(&captioned("Toolbar (size-control-lg)", &group));
    large.append(&captioned(
        "Hover",
        &hovered(icon_button(icon::COPY, Size::Large, "Copy")),
    ));
    let on = icon_button(icon::TAGS, Size::Large, "Show tags in names");
    on.add_css_class("on");
    large.append(&captioned("On", &on));
    large.append(&captioned(
        "Disabled",
        &disabled(icon_button(icon::PASTE, Size::Large, "Paste")),
    ));
    page.append(&large);

    let small = row();
    small.append(&captioned("Navigation with history", &navigation()));
    let inside = stack(Orientation::Horizontal, &["gap-2"]);
    inside.append(&icon_button(icon::CLOSE, Size::Small, "Clear"));
    inside.append(&icon_button(icon::DROP_DOWN, Size::Small, "History"));
    small.append(&captioned("Inside a field or chip", &inside));
    page.append(&small);
    page
}

fn navigation() -> gtk::Box {
    let group = stack(Orientation::Horizontal, &["gap-1"]);
    for (icon, tip) in [(icon::BACK, "Back"), (icon::FORWARD, "Forward")] {
        let split = stack(Orientation::Horizontal, &["split"]);
        let main = icon_button(icon, Size::Normal, tip);
        main.add_css_class("main");
        let history = icon_button(icon::DROP_DOWN, Size::Normal, "Recent locations");
        history.add_css_class("arrow");
        split.append(&main);
        split.append(&history);
        group.append(&split);
    }
    group.append(&icon_button(icon::RELOAD, Size::Normal, "Reload"));
    group.append(&icon_button(
        icon::TERMINAL,
        Size::Normal,
        "Open terminal here",
    ));
    group
}

fn checkboxes() -> gtk::Box {
    let page = page();
    let dark = check_button("Use dark mode");
    dark.set_active(true);
    page.append(&dark);
    page.append(&check_button("Show hidden files"));
    let index = check_button("Index hidden files in collections");
    index.set_active(true);
    let described = stack(Orientation::Vertical, &[]);
    described.append(&index);
    described.append(&label(
        "Hidden files get tags and thumbnails too. Takes effect on the next Ctrl+R.",
        &["check-description"],
    ));
    page.append(&described);
    page
}

fn choices() -> gtk::Box {
    let page = page();
    page.append(&labelled(
        "Search by",
        &Choice::new(&["Similar picture", "Face"]),
    ));
    let place = Choice::new(&["Current folder and subfolders", "Whole collection"]);
    place.set_selected(1);
    page.append(&labelled("Search in", &place));
    let last = row();
    let groups = Choice::new(&["Each file in one group", "Every similar pair"]);
    hovered(groups.buttons().remove(1));
    last.append(&captioned("Hover", &groups));
    let view = Choice::small(&[(icon::LIST_VIEW, "List"), (icon::ICON_VIEW, "Icons")]);
    view.set_selected(1);
    last.append(&captioned("Small, icons (view switch)", &view));
    page.append(&last);
    page
}

fn wide(field: &impl IsA<gtk::Widget>, width: i32) {
    field.set_size_request(width, -1);
}

fn text_fields() -> gtk::Box {
    let page = page();
    let first = row();
    let path = TextField::default();
    path.set_text("/home/user/Pictures");
    wide(&path, 300);
    first.append(&labelled("Typed path", &path));
    let search = TextField::new("Search Pictures");
    search.set_leading_icon(icon::SEARCH);
    wide(&search, 240);
    first.append(&labelled("Search", &search));
    let focused = TextField::default();
    focused.set_text("IMG_2041");
    wide(&focused, 200);
    focused.set_state_flags(StateFlags::FOCUS_WITHIN, false);
    first.append(&labelled("Focused", &focused));
    page.append(&first);

    let second = row();
    let name = TextField::default();
    name.set_text("New folder");
    wide(&name, 300);
    second.append(&labelled("Folder name", &name));
    let (min_interval, max_interval) = Settings::AUTOMATIC_REFRESH_INTERVAL;
    let interval = number_field(min_interval, max_interval);
    interval.set_value(3000.0);
    wide(&interval, 160);
    second.append(&labelled("Refresh interval", &interval));
    let clear = TextField::default();
    clear.set_text("sunset");
    clear.add_button(&icon_button(icon::CLOSE, Size::Small, "Clear"));
    wide(&clear, 200);
    second.append(&labelled("With a clear button", &clear));
    page.append(&second);
    page
}

fn sort_select() -> gtk::DropDown {
    let select = select(&["Name", "Date", "Type", "Size"]);
    select.set_halign(gtk::Align::Start);
    wide(&select, 200);
    select
}

fn selects() -> gtk::Box {
    let page = page();
    let closed = sort_select();
    closed.set_selected(1);
    page.append(&labelled("Closed", &closed));
    let open = sort_select();
    page.append(&labelled("Open", &open));
    let button = open
        .first_child()
        .and_downcast::<gtk::ToggleButton>()
        .unwrap();
    open.connect_map(move |_| {
        let button = button.clone();
        glib::idle_add_local_once(move || button.set_active(true));
    });
    page
}

/// Поле лишається своєї ширини, а висота рахується саме для неї.
fn beside(field: &gtk::Box) -> gtk::Box {
    let row = row();
    row.append(field);
    row
}

fn tag_fields() -> gtk::Box {
    let page = page();
    let field = TagField::new("Select tags…");
    field.set_options(&["sunset", "sunrise", "summer"].map(String::from));
    field.set_chosen(["family", "2024", "mountains"].map(String::from));
    wide(&field, 388);
    field.connect_map(|field| {
        let field = field.clone();
        glib::idle_add_local_once(move || {
            field.grab_focus();
            field.input().set_text("sun");
        });
    });
    page.append(&beside(&labelled("Tags", &field)));
    let empty = TagField::new("Select tags…");
    wide(&empty, 245);
    page.append(&beside(&labelled("Empty", &empty)));
    let narrow = TagField::new("Select tags…");
    narrow.set_chosen(["family", "2024", "mountains", "sunset"].map(String::from));
    wide(&narrow, 200);
    page.append(&beside(&labelled("Wrapped", &narrow)));
    page
}

fn sliders() -> gtk::Box {
    let page = page();
    let distance = SliderField::new("Max distance", 0, 16);
    distance.set_value(4);
    let grouping = SliderField::new("Grouping", 0, 15);
    grouping.set_ends("Looser", "Stricter");
    grouping.set_value(9);
    for slider in [distance, grouping] {
        slider.set_halign(gtk::Align::Start);
        wide(&slider, 388);
        page.append(&slider);
    }
    page
}

/// Рядок зі шляхом від домашньої теки: Home / Pictures / Trips / 2024 Carpathians.
fn path_bar() -> (PathBar, Vec<gtk::Button>) {
    let path = PathBar::default();
    let home = places::Place {
        path: "/home/user".to_owned(),
        name: "Home".to_owned(),
    };
    let directory = "/home/user/Pictures/Trips/2024 Carpathians";
    let folders = path.show_folder(directory, &[(home, icon::HOME)]);
    path.set_valign(gtk::Align::Center);
    (
        path,
        folders.into_iter().map(|(_, button)| button).collect(),
    )
}

fn path_bars() -> gtk::Box {
    let page = page();
    let (hovered, folders) = path_bar();
    folders[2].set_state_flags(StateFlags::PRELIGHT, false);
    let (focused, folders) = path_bar();
    folders[1].set_state_flags(StateFlags::FOCUSED | StateFlags::FOCUS_VISIBLE, false);
    let (target, folders) = path_bar();
    set_drop_target(&folders[1], true);
    let (typed, _) = path_bar();
    typed.connect_map(|typed| {
        let typed = typed.clone();
        glib::idle_add_local_once(move || typed.edit());
    });
    let (status, _) = path_bar();
    status.show_status("Searching finished");
    for (name, path, width) in [
        ("Folders", path_bar().0, 520),
        ("Folder under the pointer", hovered, 520),
        ("Keyboard focus", focused, 520),
        ("Drop target", target, 520),
        ("Typing", typed, 520),
        ("Search results", status, 520),
        ("Too little room", path_bar().0, 260),
    ] {
        path.set_halign(gtk::Align::Start);
        wide(&path, width);
        page.append(&labelled(name, &path));
    }
    page
}

fn toolbar() -> gtk::Box {
    let bars = stack(Orientation::Vertical, &[]);
    let navigation_bar = stack(Orientation::Horizontal, &["bar"]);
    navigation_bar.append(&navigation());
    navigation_bar.append(&bar_separator());
    navigation_bar.append(&path_bar().0);
    let search = TextField::new("Search 2024 Carpathians");
    search.set_leading_icon(icon::SEARCH);
    search.add_css_class("search");
    search.set_valign(gtk::Align::Center);
    navigation_bar.append(&search);
    bars.append(&navigation_bar);

    let tools = stack(Orientation::Horizontal, &["bar"]);
    let groups: [&[(Icon, &str, bool)]; 3] = [
        &[
            (icon::CLOSE_COLLECTION, "Close collection", true),
            (icon::THUMBNAILS, "Generate thumbnails", false),
            (icon::DUPLICATES, "Find duplicates", false),
            (icon::PEOPLE, "People", false),
            (icon::TAGS, "Show tags in names", true),
        ],
        &[
            (icon::NEW_FILE, "New file", false),
            (icon::NEW_FOLDER, "New folder", false),
        ],
        &[
            (icon::CUT, "Cut", false),
            (icon::COPY, "Copy", false),
            (icon::PASTE, "Paste", false),
            (icon::RENAME, "Rename", false),
            (icon::TRASH, "Move to trash", false),
        ],
    ];
    for (index, group) in groups.into_iter().enumerate() {
        if index > 0 {
            tools.append(&bar_separator());
        }
        for &(icon, tip, on) in group {
            let tool = icon_button(icon, Size::Large, tip);
            if on {
                tool.add_css_class("on");
            }
            tools.append(&tool);
        }
    }
    let sort = ghost_button(icon::ASCENDING, "Sort");
    sort.set_hexpand(true);
    sort.set_halign(gtk::Align::End);
    tools.append(&sort);
    bars.append(&tools);
    bars
}

fn status_bars() -> gtk::Box {
    let bars = stack(Orientation::Vertical, &["gap-4"]);
    let results = StatusBar::default();
    results.set_items("24 items");
    results.set_selection(
        "1 item selected · 3.8 MiB",
        "Trips/2024 Carpathians/IMG_2041 {#mountains #sunset}.jpg",
    );
    results.view().set_selected(1);
    bars.append(&results);
    let folder = StatusBar::default();
    folder.set_items("14 items");
    bars.append(&folder);
    bars
}

fn search_chips() -> gtk::Box {
    let page = page();
    let chips = stack(Orientation::Horizontal, &["gap-2"]);
    for (query, found, current) in [
        ("#mountains #2024", 37, true),
        ("@Anna", 24, false),
        ("sunset", 5, false),
        (
            "a very long query that does not fit into the chip",
            5,
            false,
        ),
    ] {
        let chip = SearchChip::default();
        chip.set_search(query, found, current);
        chips.append(&chip);
    }
    page.append(&chips);
    page
}

fn menu() -> gtk::Box {
    let page = page();
    let menu = gio::Menu::new();
    for section in [
        &["Open", "Open as", "Open in Notepad", "Add to quick access"][..],
        &["Cut", "Copy", "Create shortcut"],
        &["Move to trash", "Delete", "Rename"],
        &["Add tags", "Find duplicates", "People in photo…"],
        &["Properties"],
    ] {
        let items = gio::Menu::new();
        for item in section {
            items.append(Some(item), Some("menu.item"));
        }
        menu.append_section(None, &items);
    }
    let actions = gio::SimpleActionGroup::new();
    actions.add_action(&gio::SimpleAction::new("item", None));
    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    popover.set_has_arrow(false);
    popover.insert_action_group("menu", Some(&actions));
    let anchor = label("Right-click", &[]);
    popover.set_parent(&anchor);
    page.append(&anchor);
    anchor.connect_map(move |_| {
        let popover = popover.clone();
        glib::idle_add_local_once(move || popover.popup());
    });
    page
}

fn hints() -> gtk::Box {
    let page = page();
    let hints = row();
    hints.append(&captioned(
        "Drop hint",
        &floating_hint("Move to “Pictures”", gtk::Align::Start),
    ));
    hints.append(&captioned(
        "Type-ahead",
        &floating_hint("img_20", gtk::Align::Start),
    ));
    page.append(&hints);
    page
}

fn progress() -> gtk::Box {
    let body = stack(Orientation::Vertical, &["dialog-body"]);
    body.set_halign(gtk::Align::Start);
    wide(&body, 460);
    body.append(&line(
        "/home/user/Pictures/Trips/2024 Carpathians/Day 2/IMG_2041 {#mountains #sunset}.jpg",
        pango::EllipsizeMode::Start,
        &["text-small", "muted"],
    ));
    let bar = gtk::ProgressBar::new();
    bar.set_fraction(0.4);
    body.append(&bar);
    body
}

fn settings_card() -> gtk::Box {
    let page = page();
    let form = Form::new();
    let dark = check_button("Use dark mode");
    dark.set_active(true);
    form.add("", &dark);
    let mode = Choice::new(&["List", "Icons"]);
    mode.set_selected(1);
    form.add("Display mode", &mode);
    form.add("Default sort", &sort_select());
    let card = card(Some("Appearance"));
    card.append(form.widget());
    page.append(&card);
    page
}

fn dialog_body() -> gtk::Box {
    let dialog = stack(Orientation::Vertical, &[]);
    dialog.set_halign(gtk::Align::Start);
    let body = stack(Orientation::Vertical, &["dialog-body"]);
    body.append(&message(
        "3 items with the same names already exist in “2024 Carpathians”:",
        &[],
    ));
    let names = stack(Orientation::Vertical, &["names", "gap-1"]);
    names.append(&label("IMG_2031 {#mountains #2024}.jpg", &[]));
    names.append(&label("IMG_2034 {#mountains}.jpg", &[]));
    body.append(&names);
    dialog.append(&body);
    let footer = stack(Orientation::Horizontal, &["dialog-footer"]);
    let cancel = button("Cancel");
    cancel.set_hexpand(true);
    cancel.set_halign(gtk::Align::Start);
    footer.append(&cancel);
    footer.append(&button("Replace"));
    footer.append(&button("Skip"));
    footer.append(&primary_button("Keep both"));
    dialog.append(&footer);
    dialog
}

fn themed_icon(name: &str, size: i32) -> gdk::Paintable {
    gtk::IconTheme::for_display(&gdk::Display::default().unwrap())
        .lookup_icon(
            name,
            &[],
            size,
            1,
            gtk::TextDirection::Ltr,
            gtk::IconLookupFlags::empty(),
        )
        .upcast()
}

fn sidebar() -> gtk::Box {
    let sidebar = stack(Orientation::Vertical, &["sidebar"]);
    sidebar.set_halign(gtk::Align::Start);
    for (heading, places) in [
        ("Quick Access", &["Trips", "Camera"][..]),
        (
            "Special Folders",
            &["Home", "Documents", "Pictures", "Videos"],
        ),
        ("System Drives", &["Root", "Data"]),
    ] {
        sidebar.append(&place_heading(heading));
        for name in places {
            let place = Place::default();
            place
                .picture()
                .set_paintable(Some(themed_icon("folder", 20)));
            place.set_place(name, name);
            match *name {
                "Camera" => set_drop_target(place.widget(), true),
                "Pictures" => place.widget().set_state_flags(StateFlags::SELECTED, false),
                "Videos" => {
                    hovered(place.widget().clone());
                }
                _ => {}
            }
            sidebar.append(place.widget());
        }
    }
    sidebar
}

fn picture(width: i32, height: i32, color: [u8; 3]) -> gdk::Paintable {
    let pixels: Vec<u8> = (0..height)
        .flat_map(|y| {
            (0..width).flat_map(move |x| {
                let light = u8::try_from((x + y) * 60 / (width + height)).unwrap();
                color.map(|channel| channel.saturating_add(light))
            })
        })
        .collect();
    gdk::MemoryTexture::new(
        width,
        height,
        gdk::MemoryFormat::R8g8b8,
        &glib::Bytes::from_owned(pixels),
        usize::try_from(width).unwrap() * 3,
    )
    .upcast()
}

fn file_rows() -> gtk::Box {
    let files = stack(Orientation::Vertical, &["files"]);
    let header = FileHeader::default();
    header.set_sorting(SortBy::Name, false);
    files.append(header.widget());
    for (name, kind, size) in [
        ("Day 2 {#hike}", "Directory", ""),
        ("Best shots", "Directory", ""),
        ("IMG_2031 {#mountains #2024}.jpg", "JPG File", "3.4 MiB"),
        ("IMG_2041 {#mountains #sunset}.jpg", "JPG File", "3.8 MiB"),
        (".notes", "File", "2 KiB"),
    ] {
        let row = FileRow::default();
        row.set_name(name);
        row.set_details("8/18/2024 9:12 PM", kind, size);
        row.picture().set_paintable(Some(if kind == "JPG File" {
            picture(200, 133, [120, 90, 70])
        } else {
            themed_icon("folder", 20)
        }));
        row.picture().set_link(name == "Best shots");
        match name {
            "IMG_2031 {#mountains #2024}.jpg" => {
                hovered(row.clone());
            }
            "IMG_2041 {#mountains #sunset}.jpg" => {
                row.set_state_flags(StateFlags::SELECTED, false);
            }
            ".notes" => set_hidden_item(&row, true),
            _ => {}
        }
        files.append(&row);
    }
    files
}

/// Тека, якщо ширина нульова, інакше файл із мініатюрою.
fn file_tile(size: IconSize, name: &str, width: i32, height: i32) -> FileTile {
    let tile = FileTile::default();
    tile.set_size(size);
    tile.set_name(name);
    tile.picture().set_paintable(Some(if width == 0 {
        themed_icon("folder", tile.picture().side())
    } else {
        picture(width, height, [150, 100, 80])
    }));
    tile
}

fn file_tiles() -> gtk::Box {
    let files = stack(Orientation::Vertical, &["files", "gap-2"]);
    let first = stack(Orientation::Horizontal, &["gap-2"]);
    let second = stack(Orientation::Horizontal, &["gap-2"]);
    for (index, (name, width, height)) in [
        ("Day 2 {#hike}", 0, 0),
        ("Best shots", 0, 0),
        ("IMG_2031 {#mountains #2024}.jpg", 200, 133),
        ("IMG_2041 {#mountains #sunset}.jpg", 200, 133),
        ("IMG_2058 {#family}.jpg", 133, 200),
        (".thumbnails-old", 0, 0),
        ("A name that is far too long to fit into the three lines that a tile of this size has for it, whatever the font is.jpg", 100, 60),
    ]
    .into_iter()
    .enumerate()
    {
        let tile = file_tile(IconSize::default(), name, width, height);
        tile.picture().set_link(matches!(index, 1 | 4));
        match index {
            2 => {
                hovered(tile.clone());
            }
            3 => tile.set_state_flags(StateFlags::SELECTED, false),
            4 => set_drop_target(&tile, true),
            5 => set_hidden_item(&tile, true),
            _ => {}
        }
        if index < 4 { &first } else { &second }.append(&tile);
    }
    files.append(&first);
    files.append(&second);
    for size in IconSize::ALL.into_iter().rev() {
        let tiles = row();
        for (name, width, height) in [
            ("Best shots", 0, 0),
            ("IMG_2031 {#mountains #2024}.jpg", 200, 133),
            ("IMG_2047.jpg", 150, 200),
        ] {
            let tile = file_tile(size, name, width, height);
            tile.picture().set_link(width == 0);
            tiles.append(&tile);
        }
        files.append(&captioned(size.name(), &tiles));
    }
    files
}

fn person_tiles() -> gtk::Box {
    let page = page();
    let people = stack(Orientation::Horizontal, &["gap-2"]);
    for (index, (name, count)) in [
        (Some("Anna"), "24 photos"),
        (Some("Bohdan"), "58 photos"),
        (None, "12 photos"),
        (Some("Oksana"), "21 photos"),
        (Some("Sofia with a very long surname"), "37 photos"),
    ]
    .into_iter()
    .enumerate()
    {
        let tile = PersonTile::default();
        tile.set_person(name, "Unnamed", count);
        tile.avatar()
            .set_paintable(Some(picture(96, 96, [100, 130, 160])));
        match index {
            0 => tile.set_state_flags(StateFlags::SELECTED, false),
            1 => {
                hovered(tile.clone());
            }
            3 => set_hidden_item(&tile, true),
            4 => set_drop_target(&tile, true),
            _ => {}
        }
        people.append(&tile);
    }
    page.append(&people);
    page
}

fn face_boxes() -> gtk::Box {
    let page = page();
    let photo = FacePhoto::default();
    photo.set_photo(Some(picture(840, 560, [90, 110, 130])));
    photo.set_halign(gtk::Align::Start);
    photo.set_size_request(420, 280);
    let faces = [
        graphene::Rect::new(0.17, 0.25, 0.14, 0.26),
        graphene::Rect::new(0.45, 0.3, 0.13, 0.23),
        graphene::Rect::new(0.71, 0.28, 0.13, 0.23),
    ];
    photo.set_faces(&faces, Selecting::Many);
    photo.boxes()[0].set_active(true);
    hovered(photo.boxes()[1].clone());
    page.append(&photo);

    let avatars = stack(Orientation::Horizontal, &["gap-2"]);
    for index in 0..3 {
        let avatar = face_avatar(Some(picture(96, 96, [120, 90, 70])));
        avatar.set_active(index == 0);
        avatars.append(&avatar);
    }
    avatars.append(&Picture::avatar(SIZE_AVATAR_SM));
    page.append(&avatars);
    page
}

fn link_emblems() -> gtk::Box {
    let page = page();
    let emblems = row();
    for (text, picture) in [
        ("On a tile", Picture::thumbnail(IconSize::Largest)),
        ("On a small tile", Picture::thumbnail(IconSize::Small)),
        (
            "On the smallest tile",
            Picture::thumbnail(IconSize::ExtraSmall),
        ),
        ("On a list icon", Picture::icon()),
    ] {
        picture.set_paintable(Some(themed_icon("folder", picture.side())));
        picture.set_link(true);
        picture.set_valign(gtk::Align::Start);
        emblems.append(&captioned(text, &picture));
    }
    page.append(&emblems);
    page
}

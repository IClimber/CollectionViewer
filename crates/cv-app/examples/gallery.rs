//! Галерея компонентів: звірка вигляду з прев'ю дизайн-системи.
//!
//! `cargo run --example gallery -- <тека>` записує кожен компонент картинкою в обох темах, на
//! окремому екрані. `CV_SHOW=1 cargo run --example gallery` відкриває вікно на своєму.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};

use cv_app::style::{self, Theme};
use cv_app::tokens::SIZE_AVATAR_SM;
use cv_app::widgets::entry::{
    FileHeader, FileRow, FileTile, PersonTile, Place, place_heading, set_drop_target,
    set_hidden_item,
};
use cv_app::widgets::face_photo::{Selecting, face_avatar};
use cv_app::widgets::{
    Choice, FacePhoto, Picture, SearchChip, Size, SliderField, StatusBar, TagField, TextField,
    bar_separator, button, check_button, floating_hint, ghost_button, icon, icon_button, label,
    labelled, line, message, number_field, primary_button, select, stack,
};
use cv_core::settings::SortBy;
use gtk::prelude::*;
use gtk::{Orientation, StateFlags, gdk, gio, glib, graphene, gsk, pango};

fn main() {
    gtk::init().unwrap();
    style::init(Theme::Dark);
    let window = gtk::Window::builder()
        .title("Components")
        .default_width(960)
        .default_height(720)
        .build();

    match std::env::args_os().nth(1) {
        Some(directory) => record(&window, &PathBuf::from(directory)),
        None => show(&window),
    }
}

/// Усі компоненти один під одним.
fn show(window: &gtk::Window) {
    let dark = check_button("Use dark mode");
    dark.set_active(true);
    dark.connect_toggled(|dark| style::set_theme(Theme::of(dark.is_active())));
    let all = stack(Orientation::Vertical, &["pad-4", "gap-4"]);
    all.append(&dark);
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

fn wait_for_frames(widget: &impl IsA<gtk::Widget>) {
    for _ in 0..4 {
        gtk::test_widget_wait_for_draw(widget);
    }
}

fn save(widget: &gtk::Widget, file: &Path) {
    let paintable = gtk::WidgetPaintable::new(Some(widget));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(
        &snapshot,
        f64::from(widget.width()),
        f64::from(widget.height()),
    );
    add_popups(&snapshot, widget);
    let node = snapshot.to_node().unwrap();
    let renderer = gsk::CairoRenderer::new();
    renderer.realize(None::<&gdk::Surface>).unwrap();
    renderer
        .render_texture(node, None)
        .save_to_png(file)
        .unwrap();
    renderer.unrealize();
}

/// Меню й списки — окремі поверхні: у картинку вікна вони самі не потрапляють.
#[allow(clippy::cast_precision_loss)]
fn add_popups(snapshot: &gtk::Snapshot, widget: &gtk::Widget) {
    for child in std::iter::successors(widget.first_child(), gtk::Widget::next_sibling) {
        if let Some(popover) = child.downcast_ref::<gtk::Popover>()
            && let Some(surface) = popover.surface().and_downcast::<gdk::Popup>()
            && popover.is_mapped()
        {
            let place =
                graphene::Point::new(surface.position_x() as f32, surface.position_y() as f32);
            snapshot.save();
            snapshot.translate(&place);
            let (width, height) = (f64::from(surface.width()), f64::from(surface.height()));
            gtk::WidgetPaintable::new(Some(popover)).snapshot(snapshot, width, height);
            snapshot.restore();
        }
        add_popups(snapshot, &child);
    }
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
    for (glyph, tip) in [
        (icon::NEW_FILE, "New file"),
        (icon::COPY, "Copy"),
        (icon::TRASH, "Move to trash"),
    ] {
        group.append(&icon_button(glyph, Size::Large, tip));
    }
    large.append(&captioned("Toolbar (size-control-lg)", &group));
    large.append(&captioned(
        "Hover",
        &hovered(icon_button(icon::COPY, Size::Large, "Copy")),
    ));
    let on = icon_button(icon::THUMBNAILS, Size::Large, "Show thumbnails");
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
    for (glyph, tip) in [(icon::BACK, "Back"), (icon::FORWARD, "Forward")] {
        let split = stack(Orientation::Horizontal, &["split"]);
        let main = icon_button(glyph, Size::Normal, tip);
        main.add_css_class("main");
        let history = icon_button(icon::DROP_DOWN, Size::Normal, "Recent locations");
        history.add_css_class("history");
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
    last.append(&captioned("Small, glyphs (view switch)", &view));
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
    first.append(&labelled("Path", &path));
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
    let limit = number_field(0, 9999);
    limit.set_value(4096.0);
    wide(&limit, 160);
    second.append(&labelled("File size unit limit", &limit));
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

fn toolbar() -> gtk::Box {
    let bars = stack(Orientation::Vertical, &[]);
    let navigation_bar = stack(Orientation::Horizontal, &["bar"]);
    navigation_bar.append(&navigation());
    navigation_bar.append(&bar_separator());
    let path = TextField::default();
    path.set_text("/home/user/Pictures/Trips/2024 Carpathians");
    path.set_hexpand(true);
    path.set_valign(gtk::Align::Center);
    navigation_bar.append(&path);
    let search = TextField::new("Search 2024 Carpathians");
    search.set_leading_icon(icon::SEARCH);
    search.add_css_class("search");
    search.set_valign(gtk::Align::Center);
    navigation_bar.append(&search);
    bars.append(&navigation_bar);

    let tools = stack(Orientation::Horizontal, &["bar"]);
    for (glyph, tip, on) in [
        (icon::COLLECTION, "Close collection", true),
        (icon::THUMBNAILS, "Show thumbnails", true),
        (icon::DUPLICATES, "Find duplicates", false),
        (icon::PEOPLE, "People", false),
        (icon::TAGS, "Add tags", false),
        ("", "", false),
        (icon::NEW_FILE, "New file", false),
        (icon::NEW_FOLDER, "New folder", false),
        ("", "", false),
        (icon::CUT, "Cut", false),
        (icon::COPY, "Copy", false),
        (icon::PASTE, "Paste", false),
        (icon::RENAME, "Rename", false),
        (icon::TRASH, "Move to trash", false),
    ] {
        if glyph.is_empty() {
            tools.append(&bar_separator());
            continue;
        }
        let tool = icon_button(glyph, Size::Large, tip);
        if on {
            tool.add_css_class("on");
        }
        tools.append(&tool);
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
    results.set_texts(
        "24 items",
        "1 item selected · 3907 KiB",
        "Trips/2024 Carpathians/IMG_2041 {#mountains #sunset}.jpg",
    );
    results.view().set_selected(1);
    bars.append(&results);
    let folder = StatusBar::default();
    folder.set_texts("14 items", "", "");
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
        &["Copy path", "Cut", "Copy", "Create shortcut"],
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
        &floating_hint("Move to “Pictures”"),
    ));
    hints.append(&captioned("Type-ahead", &floating_hint("img_20")));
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
    let card = stack(Orientation::Vertical, &["card", "gap-3"]);
    card.append(&label("Appearance", &["text-heading"]));
    let form = gtk::Grid::builder().css_classes(["form"]).build();
    let dark = check_button("Use dark mode");
    dark.set_active(true);
    form.attach(&dark, 1, 0, 1, 1);
    let limit = number_field(0, 9999);
    limit.set_value(4096.0);
    limit.set_halign(gtk::Align::Start);
    wide(&limit, 160);
    let mode = Choice::new(&["List", "Icons"]);
    mode.set_selected(1);
    let sort = sort_select();
    for (position, (text, field)) in (1..).zip([
        ("File size unit limit", limit.upcast::<gtk::Widget>()),
        ("Display mode", mode.upcast()),
        ("Default sort", sort.upcast()),
    ]) {
        form.attach(&label(text, &["form-label"]), 0, position, 1, 1);
        form.attach(&field, 1, position, 1, 1);
    }
    card.append(&form);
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
        ("IMG_2031 {#mountains #2024}.jpg", "JPG File", "3512 KiB"),
        ("IMG_2041 {#mountains #sunset}.jpg", "JPG File", "3907 KiB"),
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
        let tile = FileTile::default();
        tile.set_name(name);
        tile.picture().set_paintable(Some(if width == 0 {
            themed_icon("folder", 128)
        } else {
            picture(width, height, [150, 100, 80])
        }));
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
    for (text, picture, size) in [
        ("On a tile", Picture::thumbnail(), 128),
        ("On a list icon", Picture::icon(), 20),
    ] {
        picture.set_paintable(Some(themed_icon("folder", size)));
        picture.set_link(true);
        picture.set_valign(gtk::Align::Start);
        emblems.append(&captioned(text, &picture));
    }
    page.append(&emblems);
    page
}

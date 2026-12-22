//! Вікно налаштувань.

use std::rc::Rc;

use cv_core::path::{INVALID_NAME_CHARS, INVALID_PATH_CHARS};
use cv_core::settings::{DisplayMode, Settings, SortBy};
use cv_desktop::programs::platform_defaults;
use gtk::glib;
use gtk::prelude::*;

use super::{Dialog, Reply};
use crate::widgets::choice::index_in;
use crate::widgets::form::{Form, card};
use crate::widgets::{
    Choice, TextField, button, check_button, label, message, number_field, primary_button, select,
    stack,
};

const WIDTH: i32 = 800;
const HEIGHT: i32 = 800;
const MIN_WIDTH: i32 = 640;
const MIN_HEIGHT: i32 = 400;
/// Ширина поля числа й коротких полів.
const NUMBER_WIDTH: i32 = 160;
const SHORT_WIDTH: i32 = 200;

/// Поля вікна.
struct Fields {
    new_image_name: TextField,
    new_text_file_name: TextField,
    new_file_name: TextField,
    new_directory_name: TextField,
    use_dark_mode: gtk::CheckButton,
    file_size_unit_limit: gtk::SpinButton,
    display_mode: Choice,
    sorting_mode: gtk::DropDown,
    sort_reversed: gtk::CheckButton,
    show_special_folders: gtk::CheckButton,
    show_protected_files: gtk::CheckButton,
    show_hidden_files: gtk::CheckButton,
    show_undo_redo_errors: gtk::CheckButton,
    sync_hidden_files: gtk::CheckButton,
    automatic_refresh: gtk::CheckButton,
    refresh_interval: gtk::SpinButton,
    terminal: TextField,
    terminal_args: TextField,
    notepad_app: TextField,
    notepad_app_args: TextField,
}

/// Поле, у яке не вписати заборонених символів.
fn text_field(forbidden: &'static [char]) -> TextField {
    let field = TextField::default();
    field.input().set_activates_default(true);
    field
        .input()
        .connect_insert_text(move |input, text, position| {
            if text.contains(forbidden) {
                input.stop_signal_emission_by_name("insert-text");
                input.insert_text(&text.replace(forbidden, ""), position);
            }
        });
    field
}

fn short_number(min: i32, max: i32) -> gtk::SpinButton {
    let field = number_field(min, max);
    field.set_size_request(NUMBER_WIDTH, -1);
    field.set_halign(gtk::Align::Start);
    field
}

fn add_card(page: &gtk::Box, title: &str, form: &Form) {
    let card = card(Some(title));
    card.append(form.widget());
    page.append(&card);
}

/// Текст поля без пробілів по краях.
fn text(field: &TextField) -> String {
    field.text().trim().to_owned()
}

impl Fields {
    fn new() -> Self {
        let sorts = SortBy::ALL.map(SortBy::name);
        let (min_limit, max_limit) = Settings::FILE_SIZE_UNIT_LIMIT;
        let (min_interval, max_interval) = Settings::AUTOMATIC_REFRESH_INTERVAL;
        Self {
            new_image_name: text_field(INVALID_NAME_CHARS),
            new_text_file_name: text_field(INVALID_NAME_CHARS),
            new_file_name: text_field(INVALID_NAME_CHARS),
            new_directory_name: text_field(INVALID_NAME_CHARS),
            use_dark_mode: check_button("Use dark mode"),
            file_size_unit_limit: short_number(min_limit, max_limit),
            display_mode: Choice::new(&["List", "Icons"]),
            sorting_mode: select(&sorts),
            sort_reversed: check_button("Reversed"),
            show_special_folders: check_button("Show special folders"),
            show_protected_files: check_button("Show protected files"),
            show_hidden_files: check_button("Show hidden files"),
            show_undo_redo_errors: check_button("Show undo and redo errors"),
            sync_hidden_files: check_button("Index hidden files in collections"),
            automatic_refresh: check_button("Automatic refresh"),
            refresh_interval: short_number(min_interval, max_interval),
            terminal: text_field(INVALID_PATH_CHARS),
            terminal_args: text_field(&[]),
            notepad_app: text_field(INVALID_PATH_CHARS),
            notepad_app_args: text_field(&[]),
        }
    }

    /// Картки з полями.
    fn page(&self) -> gtk::Box {
        let page = stack(gtk::Orientation::Vertical, &["settings"]);
        let general = Form::new();
        general.add("New image name", &self.new_image_name);
        general.add("New text file name", &self.new_text_file_name);
        general.add("New file name", &self.new_file_name);
        general.add("New folder name", &self.new_directory_name);
        add_card(&page, "General", &general);

        let appearance = Form::new();
        appearance.add("", &self.use_dark_mode);
        appearance.add("File size unit limit", &self.file_size_unit_limit);
        appearance.add("Display mode", &self.display_mode);
        let sort = stack(gtk::Orientation::Horizontal, &["gap-2"]);
        self.sorting_mode.set_size_request(SHORT_WIDTH, -1);
        sort.append(&self.sorting_mode);
        sort.append(&self.sort_reversed);
        appearance.add("Default sort", &sort);
        add_card(&page, "Appearance", &appearance);

        let display = Form::new();
        display.add("", &self.show_special_folders);
        display.add("", &self.show_protected_files);
        display.add("", &self.show_hidden_files);
        add_card(&page, "File display", &display);

        let features = Form::new();
        features.add("", &self.show_undo_redo_errors);
        let sync = stack(gtk::Orientation::Vertical, &[]);
        sync.append(&self.sync_hidden_files);
        sync.append(&message(
            "Applies to newly opened collections and Ctrl+R synchronization.",
            &["text-small", "muted", "under-check"],
        ));
        features.add("", &sync);
        features.add("", &self.automatic_refresh);
        let interval = stack(gtk::Orientation::Horizontal, &["gap-2"]);
        interval.append(&self.refresh_interval);
        interval.append(&label("ms", &["muted"]));
        features.add("Refresh interval", &interval);
        add_card(&page, "Features", &features);

        let advanced = Form::new();
        for (name, program, arguments, description) in [
            (
                "Terminal",
                &self.terminal,
                &self.terminal_args,
                "Specify arguments so the target directory can be appended \
                 (e.g. `wezterm`, `start --cwd`).",
            ),
            (
                "Text editor",
                &self.notepad_app,
                &self.notepad_app_args,
                "The file path is appended to this command. For terminal-based editors, \
                 specify the full launch command (e.g. `konsole` `-e vim`).",
            ),
        ] {
            let command = stack(gtk::Orientation::Horizontal, &["gap-2"]);
            program.set_hexpand(true);
            arguments.input().set_placeholder_text(Some("Arguments"));
            arguments.set_size_request(SHORT_WIDTH, -1);
            command.append(program);
            command.append(arguments);
            advanced.add(name, &command);
            advanced.describe(description);
        }
        add_card(&page, "Advanced", &advanced);
        page
    }

    fn show(&self, settings: &Settings) {
        self.new_image_name.set_text(&settings.new_image_name);
        self.new_text_file_name
            .set_text(&settings.new_text_file_name);
        self.new_file_name.set_text(&settings.new_file_name);
        self.new_directory_name
            .set_text(&settings.new_directory_name);
        self.use_dark_mode.set_active(settings.use_dark_mode);
        self.file_size_unit_limit
            .set_value(f64::from(settings.file_size_unit_limit));
        self.display_mode
            .set_selected(index_in(&DisplayMode::ALL, &settings.display_mode));
        self.sorting_mode
            .set_selected(index_in(&SortBy::ALL, &settings.sorting_mode));
        self.sort_reversed.set_active(settings.sort_reversed);
        self.show_special_folders
            .set_active(settings.show_special_folders);
        self.show_protected_files
            .set_active(settings.show_protected_files);
        self.show_hidden_files
            .set_active(settings.show_hidden_files);
        self.show_undo_redo_errors
            .set_active(settings.show_undo_redo_error_dialogs);
        self.sync_hidden_files
            .set_active(settings.sync_hidden_files);
        self.automatic_refresh
            .set_active(settings.automatic_refresh);
        self.refresh_interval
            .set_value(f64::from(settings.automatic_refresh_interval));
        self.terminal.set_text(&settings.terminal);
        self.terminal_args.set_text(&settings.terminal_args);
        self.notepad_app.set_text(&settings.notepad_app);
        self.notepad_app_args.set_text(&settings.notepad_app_args);
    }

    /// Налаштування з полів; чого у вікні немає, лишається з `current`.
    fn read(&self, current: &Settings) -> Settings {
        for number in [&self.file_size_unit_limit, &self.refresh_interval] {
            // Набране, але ще не підтверджене число.
            number.update();
        }
        Settings {
            new_image_name: text(&self.new_image_name),
            new_text_file_name: text(&self.new_text_file_name),
            new_file_name: text(&self.new_file_name),
            new_directory_name: text(&self.new_directory_name),
            use_dark_mode: self.use_dark_mode.is_active(),
            file_size_unit_limit: self.file_size_unit_limit.value_as_int(),
            display_mode: DisplayMode::ALL
                .get(self.display_mode.selected() as usize)
                .copied()
                .unwrap_or_default(),
            sorting_mode: SortBy::ALL
                .get(self.sorting_mode.selected() as usize)
                .copied()
                .unwrap_or_default(),
            sort_reversed: self.sort_reversed.is_active(),
            show_special_folders: self.show_special_folders.is_active(),
            show_protected_files: self.show_protected_files.is_active(),
            show_hidden_files: self.show_hidden_files.is_active(),
            show_undo_redo_error_dialogs: self.show_undo_redo_errors.is_active(),
            sync_hidden_files: self.sync_hidden_files.is_active(),
            automatic_refresh: self.automatic_refresh.is_active(),
            automatic_refresh_interval: self.refresh_interval.value_as_int(),
            terminal: text(&self.terminal),
            terminal_args: text(&self.terminal_args),
            notepad_app: text(&self.notepad_app),
            notepad_app_args: text(&self.notepad_app_args),
            ..current.clone()
        }
        .normalized(&platform_defaults())
    }
}

/// Дає змінити налаштування. `None` — передумали.
pub async fn edit(parent: &gtk::Window, current: &Settings) -> Option<Settings> {
    let dialog = Dialog::new(parent, "Settings");
    dialog.window().set_default_size(WIDTH, HEIGHT);
    dialog.body().add_css_class("whole");
    let fields = Rc::new(Fields::new());
    fields.show(current);
    let page = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .width_request(MIN_WIDTH)
        .height_request(MIN_HEIGHT)
        .vexpand(true)
        .child(&fields.page())
        .build();
    dialog.body().append(&page);
    let reset = button("Reset to defaults");
    reset.connect_clicked(glib::clone!(
        #[strong]
        fields,
        move |_| fields.show(&Settings::defaults(&platform_defaults()))
    ));
    dialog.add_start_button(&reset);
    dialog.add_cancel("Cancel");
    let save = primary_button("Save");
    dialog.add_default(&save);
    dialog
        .ask(|reply: Reply<()>| {
            save.connect_clicked(move |_| reply.send(()));
        })
        .await?;
    Some(fields.read(current))
}

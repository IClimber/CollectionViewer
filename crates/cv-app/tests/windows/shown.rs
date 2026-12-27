//! Головне вікно для тестів.

use std::cell::Cell;
use std::fs;
use std::path::Path;
use std::rc::Rc;
use std::time::Duration;

use cv_app::files::FileView;
use cv_app::widgets::entry::{FileRow, FileTile};
use cv_app::widgets::{PathBar, RenameField, StatusBar, TextField, has_keyboard};
use cv_app::window::{MainWindow, Startup};
use cv_core::settings::{PlatformDefaults, Settings};
use gtk::gio::prelude::*;
use gtk::prelude::*;

use crate::screen::{
    Screen, all, button, descendants, dialog_of, find, key, pause, settle, text_of, wait_until,
};

/// Вікно, відкрите в тимчасовій теці.
pub(crate) struct Shown {
    pub(crate) screen: Rc<Screen>,
    pub(crate) window: MainWindow,
    pub(crate) folder: tempfile::TempDir,
    /// Тека з файлом налаштувань.
    pub(crate) own: tempfile::TempDir,
}

/// Поле вводу вікна за порядком згори вниз.
#[derive(Clone, Copy)]
pub(crate) enum Field {
    Path = 0,
    Search = 1,
}

pub(crate) fn settings() -> Settings {
    let platform = PlatformDefaults {
        new_directory_name: "New Folder".to_owned(),
        notepad_app: String::new(),
        notepad_app_args: String::new(),
        terminal: String::new(),
        terminal_args: String::new(),
    };
    Settings {
        // Оновлює лише те, про що каже тест.
        automatic_refresh: false,
        show_special_folders: false,
        ..Settings::defaults(&platform)
    }
}

/// Рядки чи плитки файлів, які зараз має список.
pub(crate) fn file_cells(view: &FileView) -> Vec<gtk::Widget> {
    let mut cells = descendants(view.upcast_ref());
    cells.retain(|widget| widget.is::<FileRow>() || widget.is::<FileTile>());
    cells
}

/// Рядок чи плитка файла, назву якого показано саме так.
pub(crate) fn file_cell(view: &FileView, name: &str) -> gtk::Widget {
    file_cells(view)
        .into_iter()
        .find(|cell| text_of(cell, "name") == name)
        .unwrap()
}

impl Shown {
    /// Назви з `/` у кінці — теки.
    pub(crate) fn new(names: &[&str]) -> Self {
        Self::with(names, settings())
    }

    pub(crate) fn with(names: &[&str], settings: Settings) -> Self {
        let (folder, own) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for name in names {
            create(folder.path(), name);
        }
        let screen = Screen::get();
        let window = MainWindow::new(Startup {
            settings,
            settings_file: Some(own.path().join("settings.json")),
        })
        .unwrap();
        let shown = Self {
            screen,
            window,
            folder,
            own,
        };
        shown.window.start(&shown.path(""));
        shown.screen.present(shown.window.upcast_ref());
        shown.wait_folder("");
        shown
    }

    /// Шлях у теці тесту; порожня назва — сама тека.
    pub(crate) fn path(&self, name: &str) -> String {
        let root = self.folder.path().to_str().unwrap();
        if name.is_empty() {
            root.to_owned()
        } else {
            format!("{root}/{name}")
        }
    }

    pub(crate) fn exists(&self, name: &str) -> bool {
        Path::new(&self.path(name)).exists()
    }

    /// Чекає, доки вікно покаже цю теку.
    pub(crate) fn wait_folder(&self, name: &str) {
        let path = self.path(name);
        assert!(
            wait_until(|| self.window.directory() == path && !self.window.is_searching()),
            "тека не відкрилася: {path}, а відкрито {}",
            self.window.directory()
        );
        settle(&self.window);
    }

    /// Назви на екрані через пробіл.
    pub(crate) fn names(&self) -> String {
        let files = self.window.shown_files();
        (0..files.n_items())
            .filter_map(|position| files.entry(position))
            .map(|entry| entry.name().to_owned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub(crate) fn wait_names(&self, names: &str) {
        assert!(
            wait_until(|| self.names() == names),
            "очікувалося «{names}», а є «{}»",
            self.names()
        );
        settle(&self.window);
    }

    pub(crate) fn selected(&self) -> String {
        self.window
            .shown_files()
            .selected_entries()
            .iter()
            .map(|entry| entry.name().to_owned())
            .collect::<Vec<_>>()
            .join(" ")
    }

    pub(crate) fn wait_selected(&self, names: &str) {
        assert!(
            wait_until(|| self.selected() == names),
            "очікувалося виділеним «{names}», а є «{}»",
            self.selected()
        );
        settle(&self.window);
    }

    pub(crate) fn view(&self) -> FileView {
        find(&self.window)
    }

    /// Чи клавіатура в списку файлів.
    pub(crate) fn has_keyboard_in_files(&self) -> bool {
        settle(&self.window);
        has_keyboard(&self.view().list())
    }

    pub(crate) fn cell(&self, name: &str) -> gtk::Widget {
        settle(&self.window);
        file_cell(&self.view(), name)
    }

    pub(crate) fn click(&self, held: &[u32], name: &str) {
        self.screen.click_with(held, 1, &self.cell(name));
    }

    pub(crate) fn open(&self, name: &str) {
        self.screen.click_times(&self.cell(name), 2);
    }

    pub(crate) fn field(&self, field: Field) -> TextField {
        all(&self.window).swap_remove(field as usize)
    }

    /// Поле нової назви, відкрите чи ні.
    pub(crate) fn name_field(&self) -> RenameField {
        self.view().name_field().clone()
    }

    /// Пише в поле нової назви замість того, що там є.
    pub(crate) fn set_new_name(&self, name: &str) {
        self.name_field().input().buffer().set_text(name);
    }

    pub(crate) fn type_into(&self, field: Field, text: &str) {
        match field {
            Field::Path => self.edit_path(),
            Field::Search => self.screen.click(&self.field(field)),
        }
        self.field(field).set_text(text);
        self.screen.press(key::ENTER);
    }

    pub(crate) fn path_bar(&self) -> PathBar {
        find(&self.window)
    }

    /// Клацає в рядку шляху праворуч від тек.
    pub(crate) fn edit_path(&self) {
        let bar = self.path_bar();
        self.screen
            .click_into(1, &bar, bar.width() - 10, bar.height() / 2);
        assert!(bar.is_editing());
    }

    /// Кнопки тек у рядку шляху.
    pub(crate) fn path_folders(&self) -> Vec<gtk::Button> {
        let mut buttons = all::<gtk::Button>(&self.path_bar());
        buttons.retain(|button| button.has_css_class("path-folder"));
        buttons
    }

    /// Дві останні теки на екрані в рядку шляху або стан пошуку, коли він там замість них.
    pub(crate) fn path_text(&self) -> String {
        let mut labels = all::<gtk::Label>(&self.path_bar());
        labels.retain(WidgetExt::is_mapped);
        let shown: Vec<_> = labels.iter().map(gtk::Label::label).collect();
        // Дві назви й риска між ними.
        shown[shown.len().saturating_sub(3)..].join(" ")
    }

    pub(crate) fn search(&self, text: &str) {
        self.type_into(Field::Search, text);
        self.wait_found("Searching finished");
    }

    /// Закріплене, яким його вже записано у файл налаштувань.
    pub(crate) fn saved_places(&self) -> Vec<String> {
        self.saved_settings().quick_access
    }

    /// Налаштування, якими їх уже записано у файл.
    pub(crate) fn saved_settings(&self) -> Settings {
        cv_app::config::load(&self.own.path().join("settings.json"))
    }

    /// Написи рядка стану: скільки, що виділено, де.
    pub(crate) fn status(&self) -> String {
        settle(&self.window);
        let bar: StatusBar = find(&self.window);
        descendants(bar.upcast_ref())
            .into_iter()
            .filter(|widget| widget.parent().as_ref() == Some(bar.upcast_ref()))
            .filter_map(|widget| widget.downcast::<gtk::Label>().ok())
            .filter(gtk::Label::is_visible)
            .map(|label| label.label().to_string())
            .collect::<Vec<_>>()
            .join(" | ")
    }

    pub(crate) fn wait_status(&self, text: &str) {
        assert!(
            wait_until(|| self.status() == text),
            "очікувалося «{text}», а є «{}»",
            self.status()
        );
    }

    /// Виділяє файл без миші: над списком може лежати інше вікно.
    pub(crate) fn select(&self, name: &str) {
        let files = self.window.shown_files();
        files.select_where(|entry| entry.name() == name);
    }

    pub(crate) fn command(&self, name: &str) {
        settle(&self.window);
        let action = self.window.lookup_action(name).unwrap();
        assert!(action.is_enabled(), "команда {name} недоступна");
        action.activate(None);
    }

    pub(crate) fn is_enabled(&self, name: &str) -> bool {
        settle(&self.window);
        self.window.lookup_action(name).unwrap().is_enabled()
    }

    /// Відкритий діалог.
    pub(crate) fn dialog(&self) -> gtk::Window {
        assert!(wait_until(|| self.find_dialog().is_some()), "діалогу немає");
        let dialog = self.find_dialog().unwrap();
        self.screen.focus(&dialog);
        dialog
    }

    pub(crate) fn find_dialog(&self) -> Option<gtk::Window> {
        dialog_of(&self.window)
    }

    /// Натискає кнопку діалогу й чекає, доки він закриється.
    pub(crate) fn answer(&self, text: &str) {
        self.screen.click(&button(&self.dialog(), text));
        assert!(wait_until(|| self.find_dialog().is_none()));
        self.screen.focus(self.window.upcast_ref());
    }

    pub(crate) fn dialog_text(&self) -> String {
        let label: gtk::Label = find(&self.dialog());
        label.label().into()
    }

    pub(crate) fn find_popover(&self) -> Option<gtk::Popover> {
        descendants(self.window.upcast_ref())
            .into_iter()
            .filter_map(|widget| widget.downcast::<gtk::Popover>().ok())
            .find(gtk::Popover::is_visible)
    }

    /// Написи відкритого меню; після цього воно закрите.
    pub(crate) fn menu(&self) -> String {
        assert!(wait_until(|| self.find_popover().is_some()));
        let popover = self.find_popover().unwrap();
        settle(&self.window);
        let texts: Vec<_> = descendants(popover.upcast_ref())
            .into_iter()
            .filter(|widget| widget.css_name() == "modelbutton" && widget.is_mapped())
            .map(|button| find::<gtk::Label>(&button).label().to_string())
            .collect();
        popover.popdown();
        assert!(wait_until(|| self.find_popover().is_none()));
        texts.join(", ")
    }

    /// Тягне лівою кнопкою файл на віджет.
    pub(crate) fn drag(&self, held: &[u32], from: &gtk::Widget, to: &gtk::Widget) {
        self.drag_with(1, held, from, || self.screen.point_at(to));
    }

    /// Тягне лівою кнопкою файл на віджет і вже там натискає Escape.
    pub(crate) fn drag_and_escape(&self, from: &gtk::Widget, to: &gtk::Widget) {
        self.drag_with(1, &[], from, || {
            self.screen.point_at(to);
            // Лише раз: наступний Escape дістався б уже вікну.
            if to.has_css_class("drop-target") {
                self.screen.press(key::ESCAPE);
            }
        });
        pause(Duration::from_millis(100));
    }

    /// Тягне файл цією кнопкою туди, куди веде `point`.
    pub(crate) fn drag_with(&self, button: u8, held: &[u32], from: &gtk::Widget, point: impl Fn()) {
        self.screen.point_at(from);
        self.screen.button_down(button);
        self.screen.key_down(held);
        // Перетягування починається, коли вказівник відійшов.
        self.screen
            .point_into(from, from.width() / 2 + 30, from.height() / 2 + 5);
        for _ in 0..4 {
            point();
            pause(Duration::from_millis(50));
        }
        self.screen.button_up(button);
        self.screen.key_up(held);
    }

    /// Відкриває колекцію в цій теці.
    pub(crate) fn open_collection(&self, name: &str) {
        let (window, root) = (self.window.clone(), self.path(name));
        let opening =
            gtk::glib::spawn_future_local(async move { window.open_collection(&root).await });
        let is_opened = gtk::glib::MainContext::default().block_on(opening);
        assert!(is_opened.unwrap());
        self.wait_folder(name);
    }

    /// Чекає, доки пошук скінчиться таким написом.
    pub(crate) fn wait_found(&self, summary: &str) {
        assert!(
            wait_until(|| self.path_text() == summary),
            "пошук: {}",
            self.path_text()
        );
        settle(&self.window);
    }

    /// Скільки разів змінюються рядки списку, доки йде `action` і ще трохи після.
    pub(crate) fn changes_during(&self, action: impl FnOnce()) -> u32 {
        let changes = Rc::new(Cell::new(0));
        let files = self.window.shown_files();
        let handler = files.connect_items_changed({
            let changes = Rc::clone(&changes);
            move |_, _, _, _| changes.set(changes.get() + 1)
        });
        action();
        pause(Duration::from_millis(200));
        files.disconnect(handler);
        changes.get()
    }
}

impl Drop for Shown {
    fn drop(&mut self) {
        self.window.close();
    }
}

pub(crate) fn create(root: &Path, name: &str) {
    let path = root.join(name);
    if name.ends_with('/') {
        fs::create_dir_all(path).unwrap();
    } else {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, name).unwrap();
    }
}

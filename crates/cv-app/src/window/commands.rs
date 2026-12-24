//! Команди вікна: назва, клавіші, коли доступна й що робить.
//!
//! Усі описано тут: звідси беруться і дії для кнопок та меню, і клавіші, і підказки.

use cv_collection::media::FindFaces;
use cv_core::settings::{Settings, SortBy};
use cv_fileops::archive;
use gtk::prelude::*;
use gtk::{gio, glib};

use super::MainWindow;
use super::work::Kind;
use crate::dialogs::settings::{SHOW_HIDDEN_FILES, SHOW_SPECIAL_FOLDERS};
use crate::files::Pictures;

/// Де діють клавіші команди.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Scope {
    /// Усюди у вікні, якщо їх не взяло поле вводу.
    Window,
    /// Лише коли клавіатура у списку файлів: у полях Ctrl+C чи Delete — про текст.
    Files,
}

/// Без чого команда недоступна.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Need {
    /// На екрані тека, а не результати пошуку.
    Folder,
    /// Щось виділено.
    Selection,
    /// Виділено файл, а не теку.
    File,
    /// Виділено архів.
    Archive,
    /// На екрані результати пошуку.
    Results,
    /// Є куди повернутися.
    WayBack,
    /// Є куди йти вперед.
    WayForward,
    /// У буфері обміну скопійовані файли.
    CopiedFiles,
    /// Відкрита колекція.
    Collection,
    /// Колекції не відкрито.
    NoCollection,
    /// У колекції виділено зображення чи відео.
    Media,
    /// На екрані фото однієї людини.
    PersonResults,
    /// Таку роботу зараз можна почати.
    CanRun(Kind),
}

struct Command {
    name: &'static str,
    /// Напис у підказці кнопки.
    tip: &'static str,
    keys: &'static [&'static str],
    scope: Scope,
    needs: &'static [Need],
    run: fn(&MainWindow),
}

impl Command {
    /// Чи команда має зміст не завжди: тоді й у меню її немає.
    fn is_only_sometimes(&self) -> bool {
        self.needs.iter().any(|need| {
            matches!(
                need,
                Need::File | Need::Archive | Need::Collection | Need::NoCollection
            )
        })
    }
}

const COMMANDS: &[Command] = &[
    Command {
        name: "go-back",
        tip: "Go back",
        keys: &["<Alt>Left"],
        scope: Scope::Window,
        needs: &[Need::WayBack],
        run: |window| window.spawn(async |window| window.go_back().await),
    },
    Command {
        name: "go-forward",
        tip: "Go forward",
        keys: &["<Alt>Right"],
        scope: Scope::Window,
        needs: &[Need::WayForward],
        run: |window| window.spawn(async |window| window.go_forward().await),
    },
    Command {
        name: "go-up",
        tip: "Go up",
        keys: &["<Alt>Up"],
        scope: Scope::Window,
        needs: &[],
        run: |window| window.spawn(async |window| window.go_up().await),
    },
    Command {
        name: "leave",
        tip: "",
        keys: &["BackSpace"],
        scope: Scope::Files,
        needs: &[],
        run: |window| window.spawn(async |window| window.go_up().await),
    },
    Command {
        name: "reload",
        tip: "Reload",
        keys: &["F5"],
        scope: Scope::Window,
        needs: &[Need::Folder],
        run: MainWindow::reload_fully,
    },
    Command {
        name: "open-terminal",
        tip: "Open terminal here",
        keys: &["<Shift>F12"],
        scope: Scope::Window,
        needs: &[Need::Folder],
        run: |window| window.spawn(async |window| window.open_terminal().await),
    },
    Command {
        name: "open-collection",
        tip: "Open collection",
        keys: &["<Control>o"],
        scope: Scope::Window,
        needs: &[Need::NoCollection, Need::CanRun(Kind::Exclusive)],
        run: |window| window.spawn(async |window| window.choose_collection().await),
    },
    Command {
        name: "close-collection",
        tip: "Close collection",
        keys: &["<Alt>q"],
        scope: Scope::Window,
        needs: &[Need::Collection, Need::CanRun(Kind::Closing)],
        run: |window| window.spawn(async |window| window.close_collection().await),
    },
    Command {
        name: "sync",
        tip: "Synchronize with the disk",
        keys: &["<Control>r"],
        scope: Scope::Window,
        needs: &[
            Need::Collection,
            Need::Folder,
            Need::CanRun(Kind::Exclusive),
        ],
        run: |window| window.spawn(async |window| window.sync().await),
    },
    Command {
        name: "generate",
        tip: "Generate thumbnails and hashes (current folder and subfolders)",
        keys: &[],
        scope: Scope::Window,
        needs: &[Need::Collection, Need::Folder, Need::CanRun(Kind::Scan)],
        run: |window| window.spawn(async |window| window.scan(FindFaces::Nowhere).await),
    },
    Command {
        name: "generate-with-faces",
        tip: "",
        keys: &[],
        scope: Scope::Window,
        needs: &[Need::Collection, Need::Folder, Need::CanRun(Kind::Scan)],
        run: |window| window.spawn(async |window| window.scan(FindFaces::WhereMissing).await),
    },
    Command {
        name: "find-faces-again",
        tip: "",
        keys: &[],
        scope: Scope::Window,
        needs: &[Need::Collection, Need::Folder, Need::CanRun(Kind::Scan)],
        run: |window| window.spawn(async |window| window.scan(FindFaces::Everywhere).await),
    },
    Command {
        name: "find-duplicates",
        tip: "Find duplicates in the collection",
        keys: &[],
        scope: Scope::Window,
        needs: &[Need::Collection],
        run: |window| window.spawn(async |window| window.find_duplicates().await),
    },
    Command {
        name: "show-tags",
        tip: "Show tags in names",
        keys: &[],
        scope: Scope::Window,
        needs: &[Need::Collection],
        run: MainWindow::toggle_tags,
    },
    Command {
        name: "edit-tags",
        tip: "Add tags",
        keys: &["<Control>t"],
        scope: Scope::Files,
        needs: &[Need::Collection, Need::Selection],
        run: |window| window.spawn(async |window| window.edit_tags().await),
    },
    Command {
        name: "find-similar",
        tip: "Find duplicates",
        keys: &[],
        scope: Scope::Files,
        needs: &[Need::Collection, Need::Media],
        run: |window| {
            let sample = window.main_path();
            window.spawn(async move |window| window.open_search(Some(sample)).await);
        },
    },
    Command {
        name: "people",
        tip: "People",
        keys: &[],
        scope: Scope::Window,
        needs: &[Need::Collection],
        run: |window| window.open_people(None),
    },
    Command {
        name: "people-in-photo",
        tip: "People in photo…",
        keys: &[],
        scope: Scope::Files,
        needs: &[Need::Collection, Need::Media],
        run: MainWindow::show_people_in_photo,
    },
    Command {
        name: "assign-person",
        tip: "This is…",
        keys: &[],
        scope: Scope::Files,
        needs: &[
            Need::Collection,
            Need::Selection,
            Need::CanRun(Kind::Exclusive),
        ],
        run: |window| window.spawn(async |window| window.assign_person().await),
    },
    Command {
        name: "remove-from-person",
        tip: "",
        keys: &[],
        scope: Scope::Files,
        needs: &[Need::Collection, Need::Selection, Need::PersonResults],
        run: |window| window.spawn(async |window| window.remove_from_person().await),
    },
    Command {
        name: "new-file",
        tip: "New file",
        keys: &["<Control>n"],
        scope: Scope::Window,
        needs: &[Need::Folder],
        run: |window| window.spawn(async |window| window.create_entry(false).await),
    },
    Command {
        name: "new-folder",
        tip: "New folder",
        keys: &["<Control><Shift>n"],
        scope: Scope::Window,
        needs: &[Need::Folder],
        run: |window| window.spawn(async |window| window.create_entry(true).await),
    },
    Command {
        name: "cut",
        tip: "Cut",
        keys: &["<Control>x"],
        scope: Scope::Files,
        needs: &[Need::Selection],
        run: |window| window.copy_selected(true),
    },
    Command {
        name: "copy",
        tip: "Copy",
        keys: &["<Control>c"],
        scope: Scope::Files,
        needs: &[Need::Selection],
        run: |window| window.copy_selected(false),
    },
    Command {
        name: "paste",
        tip: "Paste",
        keys: &["<Control>v"],
        scope: Scope::Files,
        needs: &[Need::Folder],
        run: |window| window.spawn(async |window| window.paste().await),
    },
    Command {
        name: "paste-as-link",
        tip: "Paste as link",
        keys: &["<Control><Shift>v"],
        scope: Scope::Files,
        needs: &[Need::Folder, Need::CopiedFiles],
        run: |window| window.spawn(async |window| window.paste_as_link().await),
    },
    Command {
        name: "rename",
        tip: "Rename",
        keys: &["F2"],
        scope: Scope::Files,
        needs: &[Need::Selection],
        run: |window| window.layout().files.edit_name(),
    },
    Command {
        name: "trash",
        tip: "Move to trash",
        keys: &["Delete"],
        scope: Scope::Files,
        needs: &[Need::Selection],
        run: |window| window.spawn(async |window| window.delete_selected(false).await),
    },
    Command {
        name: "delete",
        tip: "Delete",
        keys: &["<Shift>Delete"],
        scope: Scope::Files,
        needs: &[Need::Selection],
        run: |window| window.spawn(async |window| window.delete_selected(true).await),
    },
    Command {
        name: "undo",
        tip: "Undo",
        keys: &["<Control>z"],
        scope: Scope::Files,
        needs: &[],
        run: |window| window.spawn(async |window| window.undo().await),
    },
    Command {
        name: "redo",
        tip: "Redo",
        keys: &["<Control>y"],
        scope: Scope::Files,
        needs: &[],
        run: |window| window.spawn(async |window| window.redo().await),
    },
    Command {
        name: "select-all",
        tip: "Select all",
        keys: &["<Control>a"],
        scope: Scope::Files,
        needs: &[],
        run: |window| {
            window.shown_files().select_all();
        },
    },
    Command {
        name: "select-none",
        tip: "Select none",
        keys: &["<Control><Shift>l"],
        scope: Scope::Files,
        needs: &[],
        run: |window| window.layout().files.unselect(),
    },
    Command {
        name: "invert-selection",
        tip: "Invert selection",
        keys: &["<Control><Shift>i"],
        scope: Scope::Files,
        needs: &[],
        run: |window| window.shown_files().invert_selection(),
    },
    Command {
        name: "open",
        tip: "Open",
        keys: &["Return", "KP_Enter"],
        scope: Scope::Files,
        needs: &[Need::Selection],
        run: |window| window.spawn(async |window| window.open_selected().await),
    },
    Command {
        name: "open-in-editor",
        tip: "Open in Notepad",
        keys: &[],
        scope: Scope::Files,
        needs: &[Need::File],
        run: |window| window.spawn(async |window| window.open_in_editor().await),
    },
    Command {
        name: "archive",
        tip: "Archive",
        keys: &[],
        scope: Scope::Files,
        needs: &[Need::Folder, Need::Selection],
        run: |window| window.spawn(async |window| window.archive().await),
    },
    Command {
        name: "extract",
        tip: "Extract archive",
        keys: &[],
        scope: Scope::Files,
        needs: &[Need::Folder, Need::Archive],
        run: |window| window.spawn(async |window| window.extract().await),
    },
    Command {
        name: "copy-path",
        tip: "Copy path",
        keys: &[],
        scope: Scope::Files,
        needs: &[],
        run: MainWindow::copy_path,
    },
    Command {
        name: "create-shortcut",
        tip: "Create shortcut",
        keys: &[],
        scope: Scope::Files,
        needs: &[Need::Selection],
        run: |window| window.spawn(async |window| window.create_shortcut().await),
    },
    Command {
        name: "add-to-quick-access",
        tip: "Add to quick access",
        keys: &[],
        scope: Scope::Files,
        needs: &[],
        run: MainWindow::add_to_quick_access,
    },
    Command {
        name: "properties",
        tip: "Properties",
        keys: &["<Alt>Return", "<Control>Return"],
        scope: Scope::Files,
        needs: &[Need::Selection],
        run: MainWindow::show_properties,
    },
    Command {
        name: "open-location",
        tip: "Open entry location",
        keys: &["<Control>p"],
        scope: Scope::Files,
        needs: &[Need::Results, Need::Selection],
        run: |window| window.spawn(async |window| window.open_selected_location().await),
    },
    Command {
        name: "close-search",
        tip: "Close search results",
        keys: &[],
        scope: Scope::Window,
        needs: &[Need::Results],
        run: |window| window.spawn(async |window| window.close_search().await),
    },
    Command {
        name: "escape",
        tip: "",
        keys: &["Escape"],
        scope: Scope::Files,
        needs: &[],
        run: MainWindow::escape,
    },
    Command {
        name: "focus-search",
        tip: "Search",
        keys: &["<Control>f"],
        scope: Scope::Window,
        needs: &[],
        run: MainWindow::focus_search,
    },
    Command {
        name: "show-menu",
        tip: "",
        keys: &["Menu", "<Shift>F10"],
        scope: Scope::Files,
        needs: &[],
        run: |window| {
            let place = window.layout().files.keyboard_menu_place();
            window.show_files_menu(&place);
        },
    },
    Command {
        name: "settings",
        tip: "Settings",
        keys: &["<Control><Alt>s"],
        scope: Scope::Window,
        needs: &[],
        run: |window| window.spawn(async |window| window.edit_settings().await),
    },
];

/// Команда, що вмикає чи вимикає налаштування: у меню біля неї галочка.
struct Switch {
    command: Command,
    is_on: fn(&Settings) -> bool,
}

const SWITCHES: &[Switch] = &[
    Switch {
        command: Command {
            name: "show-special-folders",
            tip: SHOW_SPECIAL_FOLDERS,
            keys: &[],
            scope: Scope::Window,
            // Відкрита колекція займає все вікно: бічної панелі, де ці теки стоять, немає.
            needs: &[Need::NoCollection],
            run: |window| {
                window.switch(|settings| settings.show_special_folders ^= true);
                window.fill_sidebar();
            },
        },
        is_on: |settings| settings.show_special_folders,
    },
    Switch {
        command: Command {
            name: "show-hidden-files",
            tip: SHOW_HIDDEN_FILES,
            keys: &[],
            scope: Scope::Window,
            // Знайдене вже відібрано: показане змінив би лише новий пошук.
            needs: &[Need::Folder],
            run: |window| {
                window.switch(|settings| settings.show_hidden_files ^= true);
                window.reload();
            },
        },
        is_on: |settings| settings.show_hidden_files,
    },
];

/// Усі команди, з галочками й без.
fn commands() -> impl Iterator<Item = &'static Command> {
    COMMANDS
        .iter()
        .chain(SWITCHES.iter().map(|switch| &switch.command))
}

fn command(name: &str) -> Option<&'static Command> {
    commands().find(|command| command.name == name)
}

/// Підказка кнопки: що робить команда й, у дужках, її клавіші.
pub(super) fn tip(name: &str) -> String {
    let Some(command) = command(name) else {
        return String::new();
    };
    match command.keys.first().and_then(|keys| key_text(keys)) {
        Some(keys) => format!("{} ({keys})", command.tip),
        None => command.tip.to_owned(),
    }
}

/// Клавіші так, як їх пишуть у меню.
fn key_text(keys: &str) -> Option<String> {
    let (key, modifiers) = gtk::accelerator_parse(keys)?;
    Some(gtk::accelerator_get_label(key, modifiers).into())
}

/// Пункт меню з цією командою; клавіші в ньому лише написано.
pub(super) fn menu_item(name: &str) -> gio::MenuItem {
    let command = command(name);
    let item = gio::MenuItem::new(
        Some(command.map_or(name, |command| command.tip)),
        Some(&format!("win.{name}")),
    );
    if let Some(keys) = command.and_then(|command| command.keys.first()) {
        item.set_attribute_value("accel", Some(&keys.to_variant()));
    }
    if command.is_some_and(Command::is_only_sometimes) {
        item.set_attribute_value("hidden-when", Some(&"action-disabled".to_variant()));
    }
    item
}

impl MainWindow {
    /// Додає вікну дії й клавіші.
    pub(super) fn connect_commands(&self) {
        let in_window = gtk::ShortcutController::new();
        in_window.set_propagation_phase(gtk::PropagationPhase::Bubble);
        // Раніше за список: Enter чи Escape він узяв би собі.
        let in_files = gtk::ShortcutController::new();
        in_files.set_propagation_phase(gtk::PropagationPhase::Capture);
        let plain = COMMANDS
            .iter()
            .map(|command| (command, gio::SimpleAction::new(command.name, None)));
        // Чи стоїть галочка, скаже `update_commands`.
        let switches = SWITCHES.iter().map(|Switch { command, .. }| {
            let action = gio::SimpleAction::new_stateful(command.name, None, &false.to_variant());
            (command, action)
        });
        for (command, action) in plain.chain(switches) {
            action.connect_activate(glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_, _| (command.run)(&window)
            ));
            self.add_action(&action);
            let shortcuts = match command.scope {
                Scope::Window => &in_window,
                Scope::Files => &in_files,
            };
            for keys in command.keys {
                shortcuts.add_shortcut(gtk::Shortcut::new(
                    gtk::ShortcutTrigger::parse_string(keys),
                    Some(gtk::NamedAction::new(&format!("win.{}", command.name))),
                ));
            }
        }
        self.add_controller(in_window);
        // Не на весь вигляд: у ньому ще й поле нової назви, а там Delete — про текст.
        self.layout().files.area().add_controller(in_files);

        // Який порядок чинний, скаже `apply_settings`.
        let sort = gio::SimpleAction::new_stateful(
            "sort",
            Some(glib::VariantTy::STRING),
            &"".to_variant(),
        );
        sort.connect_activate(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, choice| {
                let chosen = choice.and_then(glib::Variant::str);
                let by = SortBy::ALL.into_iter().find(|by| Some(by.name()) == chosen);
                if let Some(by) = by {
                    window.sort_by(by);
                }
            }
        ));
        self.add_action(&sort);
    }

    /// Вмикає доступні зараз команди, вимикає решту й ставить галочки за налаштуваннями.
    pub(super) fn update_commands(&self) {
        for command in commands() {
            let is_enabled = command.needs.iter().all(|need| self.has(*need));
            enable(self, command.name, is_enabled);
        }
        for Switch { command, is_on } in SWITCHES {
            let state = is_on(&self.settings()).to_variant();
            self.change_action_state(command.name, &state);
        }
        self.layout()
            .back_history
            .set_sensitive(self.has_way_back());
        self.layout()
            .forward_history
            .set_sensitive(self.can_go_forward());
        self.layout().close_search.set_visible(self.is_searching());
    }

    fn has(&self, need: Need) -> bool {
        match need {
            Need::Folder => !self.is_searching(),
            Need::Results => self.is_searching(),
            Need::Selection => self.shown_files().selected_count() > 0,
            Need::File => self
                .main_selected()
                .is_some_and(|entry| !entry.is_directory()),
            Need::Archive => self
                .main_selected()
                .is_some_and(|entry| !entry.is_directory() && archive::is_archive(entry.name())),
            Need::WayBack => self.can_go_back(),
            Need::WayForward => self.can_go_forward(),
            Need::CopiedFiles => self.can_paste_link(),
            Need::Collection => self.collection().is_some(),
            Need::NoCollection => self.collection().is_none(),
            Need::Media => self
                .main_selected()
                .is_some_and(|entry| Pictures::has_thumbnail(&entry)),
            Need::PersonResults => self
                .results_on_screen()
                .is_some_and(|results| results.person().is_some()),
            Need::CanRun(kind) => self.can_run(kind),
        }
    }

    /// Перемикає налаштування й галочку біля нього.
    fn switch(&self, switch: fn(&mut Settings)) {
        self.change_settings(switch);
        self.update_commands();
    }

    /// Упорядковує теку; те саме ще раз — навпаки.
    pub fn sort_by(&self, by: SortBy) {
        self.change_settings(|settings| {
            settings.sort_reversed = settings.sorting_mode == by && !settings.sort_reversed;
            settings.sorting_mode = by;
        });
        self.apply_settings();
        self.reload();
    }
}

/// Вмикає чи вимикає дію вікна.
pub(super) fn enable(actions: &impl IsA<gio::ActionMap>, name: &str, is_enabled: bool) {
    if let Some(action) = actions
        .lookup_action(name)
        .and_downcast::<gio::SimpleAction>()
    {
        action.set_enabled(is_enabled);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn every_command_has_its_own_name_and_keys() {
        let names: HashSet<_> = commands().map(|command| command.name).collect();
        assert_eq!(names.len(), commands().count());
        let keys: Vec<_> = commands().flat_map(|command| command.keys).collect();
        assert_eq!(keys.iter().collect::<HashSet<_>>().len(), keys.len());
    }
}

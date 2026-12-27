//! Бічна панель: закріплене, особливі теки, диски.

use std::cell::{Cell, RefCell};
use std::path::Path;

use cv_desktop::places::{self, Place};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib};

use super::MainWindow;
use super::drag::Target;
use super::menus::popup;
use crate::files::pictures::{DRIVE, FILE, FOLDER};
use crate::tokens::SIZE_ICON;
use crate::widgets::entry::{self, place_heading};
use crate::widgets::spot;

/// Показані місця.
#[derive(Debug, Default)]
pub(super) struct Places {
    /// Шлях і віджет кожного.
    shown: RefCell<Vec<(String, gtk::Box)>>,
    /// Диски, які є на панелі.
    pub(super) drives: RefCell<Vec<Place>>,
    /// Скільки разів панель заповнювали: важить лише останній.
    fillings: Cell<u32>,
}

/// Що показати на панелі.
struct Contents {
    /// Номер серед закріплених, місце й чи це тека.
    pinned: Vec<(u32, Place, bool)>,
    special: Vec<Place>,
    drives: Vec<Place>,
}

impl Contents {
    /// Читає все це з диска й від системи.
    fn read(pinned: &[String], with_special: bool) -> Self {
        // Те, чого вже немає, не показується, але лишається: диск могли ще не під'єднати.
        let pinned = (0..).zip(pinned).filter_map(|(index, pinned)| {
            let data = Path::new(pinned).metadata().ok()?;
            Some((index, Place::folder(pinned), data.is_dir()))
        });
        Self {
            pinned: pinned.collect(),
            special: if with_special {
                places::special_folders()
            } else {
                Vec::new()
            },
            drives: places::drives(),
        }
    }
}

/// Змінює закріплене місце з цим номером.
type ChangePlace = fn(&mut Vec<String>, usize);

/// Дії над закріпленим: назва, напис у меню й сама зміна.
const PLACE_ACTIONS: [(&str, &str, ChangePlace); 3] = [
    ("place-up", "Move up", |places, index| {
        if index > 0 {
            places.swap(index, index - 1);
        }
    }),
    ("place-down", "Move down", |places, index| {
        if index + 1 < places.len() {
            places.swap(index, index + 1);
        }
    }),
    (
        "place-remove",
        "Remove from quick access",
        |places, index| {
            places.remove(index);
        },
    ),
];

impl MainWindow {
    pub(super) fn connect_sidebar(&self) {
        for (name, _, change) in PLACE_ACTIONS {
            let action = gio::SimpleAction::new(name, Some(glib::VariantTy::UINT32));
            action.connect_activate(glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |_, index| {
                    let index = index.and_then(glib::Variant::get::<u32>);
                    window.change_settings(|settings| {
                        if let Some(index) = index.map(|index| index as usize)
                            && index < settings.quick_access.len()
                        {
                            change(&mut settings.quick_access, index);
                        }
                    });
                    window.fill_sidebar();
                }
            ));
            self.add_action(&action);
        }
    }

    /// Закріплює файли й теки, яких серед закріплених ще немає.
    pub(super) fn pin(&self, paths: &[String]) {
        self.change_settings(|settings| {
            for path in paths {
                if !settings.quick_access.contains(path) {
                    settings.quick_access.push(path.clone());
                }
            }
        });
        self.fill_sidebar();
    }

    /// Чи є серед них що закріпити.
    pub(super) fn can_pin(&self, paths: &[String]) -> bool {
        let settings = self.settings();
        paths
            .iter()
            .any(|path| !settings.quick_access.contains(path))
    }

    /// Заповнює панель наново, коли стане відомо чим: мережевий диск може відповідати довго.
    pub(super) fn fill_sidebar(&self) {
        let fillings = &self.imp().places.fillings;
        let filling = fillings.get().wrapping_add(1);
        fillings.set(filling);
        let settings = self.settings();
        let (pinned, with_special) = (settings.quick_access.clone(), settings.show_special_folders);
        drop(settings);
        self.spawn(async move |window| {
            let contents = gio::spawn_blocking(move || Contents::read(&pinned, with_special)).await;
            if let Ok(contents) = contents
                && window.imp().places.fillings.get() == filling
            {
                window.show_places(contents);
            }
        });
    }

    fn show_places(&self, contents: Contents) {
        let sidebar = &self.layout().sidebar;
        while let Some(child) = sidebar.first_child() {
            sidebar.remove(&child);
        }
        self.imp().places.shown.take();
        let heading = place_heading("Quick Access");
        self.accept_drops(&heading, Target::Pin);
        sidebar.append(&heading);
        for (index, place, is_directory) in &contents.pinned {
            let entry = self.add_place(place, if *is_directory { FOLDER } else { FILE });
            Self::add_place_menu(entry.widget(), *index);
        }
        for (heading, places, icon) in [
            ("Special Folders", &contents.special, FOLDER),
            ("System Drives", &contents.drives, DRIVE),
        ] {
            if places.is_empty() {
                continue;
            }
            sidebar.append(&place_heading(heading));
            for place in places {
                self.add_place(place, icon);
            }
        }
        self.imp().places.drives.replace(contents.drives);
        // Із диска може починатися й показаний шлях.
        if !self.directory().is_empty() {
            self.show_location();
        }
    }

    fn add_place(&self, place: &Place, icon: &str) -> entry::Place {
        let entry = entry::Place::default();
        entry.set_place(&place.name, &place.path);
        let picture = self.pictures().named(icon, SIZE_ICON);
        entry.picture().set_paintable(Some(picture));
        let click = gtk::GestureClick::new();
        click.connect_released(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[strong(rename_to = path)]
            place.path,
            move |click, _, x, y| {
                if click.widget().is_some_and(|widget| widget.contains(x, y)) {
                    let path = path.clone();
                    window.spawn(async move |window| window.open_place(&path).await);
                }
            }
        ));
        entry.widget().add_controller(click);
        if icon != FILE {
            self.accept_drops(entry.widget(), Target::Folder(place.path.clone()));
        }
        self.layout().sidebar.append(entry.widget());
        let mut shown = self.imp().places.shown.borrow_mut();
        shown.push((place.path.clone(), entry.widget().clone()));
        entry
    }

    async fn open_place(&self, path: &str) {
        if Path::new(path).is_dir() {
            self.open_directory(path).await;
            self.layout().files.grab_focus();
        } else {
            self.open_file(path).await;
        }
    }

    fn add_place_menu(place: &gtk::Box, index: u32) {
        let click = gtk::GestureClick::builder()
            .button(gdk::BUTTON_SECONDARY)
            .build();
        click.connect_released(glib::clone!(
            #[weak]
            place,
            move |_, _, x, y| {
                let menu = gio::Menu::new();
                for (action, label, _) in PLACE_ACTIONS {
                    let item = gio::MenuItem::new(Some(label), None);
                    item.set_action_and_target_value(
                        Some(&format!("win.{action}")),
                        Some(&index.to_variant()),
                    );
                    menu.append_item(&item);
                }
                popup(&menu, &place, Some(&spot(x, y)));
            }
        ));
        place.add_controller(click);
    }

    /// Позначає місце, яке зараз відкрито.
    pub(super) fn show_open_place(&self) {
        let directory = self.directory();
        for (path, place) in &*self.imp().places.shown.borrow() {
            if *path == directory {
                place.set_state_flags(gtk::StateFlags::SELECTED, false);
            } else {
                place.unset_state_flags(gtk::StateFlags::SELECTED);
            }
        }
    }
}

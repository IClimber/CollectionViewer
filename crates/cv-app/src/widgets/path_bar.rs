//! Рядок шляху: кожна тека в ньому — кнопка, а весь шлях можна набрати.

use cv_core::path;
use cv_desktop::places::Place;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, pango};

use super::icon::Icon;
use super::{TextField, has_keyboard, label, line, show_text, stack};

/// До скількох літер скорочується назва теки, коли бракує місця, і назва поточної.
const MIN_NAME_CHARS: i32 = 7;
const MIN_CURRENT_CHARS: i32 = 28;

mod imp {
    use std::cell::RefCell;
    use std::sync::OnceLock;

    use cv_desktop::places::Place;
    use gtk::glib::subclass::Signal;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{gdk, glib, pango};

    use crate::widgets::icon::{self, Icon};
    use crate::widgets::{Size, TextField, icon_button, line, stack};

    #[derive(Debug)]
    pub struct PathBar {
        /// Рамка: що в неї не вмістилося, прокручується.
        pub(super) frame: gtk::ScrolledWindow,
        pub(super) folders: gtk::Box,
        /// Стан пошуку: стоїть замість тек.
        pub(super) status: gtk::Label,
        /// Стоїть замість рамки, доки шлях набирають.
        pub(super) field: TextField,
        /// Показані теки, від початку шляху до поточної; значок має лише перша.
        pub(super) shown: RefCell<Vec<(Place, Option<Icon>)>>,
    }

    impl Default for PathBar {
        fn default() -> Self {
            Self {
                frame: gtk::ScrolledWindow::builder()
                    .hscrollbar_policy(gtk::PolicyType::External)
                    .vscrollbar_policy(gtk::PolicyType::Never)
                    .build(),
                folders: stack(gtk::Orientation::Horizontal, &["folders"]),
                // Скорочується, бо рамка показує кінець того, що в неї не вмістилося.
                status: line("", pango::EllipsizeMode::End, &["search-status"]),
                field: TextField::default(),
                shown: RefCell::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PathBar {
        const NAME: &'static str = "CvPathBar";
        type Type = super::PathBar;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("path-bar");
            class.set_accessible_role(gtk::AccessibleRole::Group);
        }
    }

    impl ObjectImpl for PathBar {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("open-folder")
                        .param_types([String::static_type()])
                        .build(),
                    Signal::builder("done").build(),
                ]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();
            let bar = self.obj();
            bar.set_hexpand(true);
            bar.update_property(&[gtk::accessible::Property::Label("Path")]);

            let content = stack(gtk::Orientation::Horizontal, &[]);
            content.append(&self.folders);
            self.status.set_visible(false);
            content.append(&self.status);
            self.frame.set_child(Some(&content));
            // Клац тут починає набір, як у полі вводу.
            self.frame.set_cursor_from_name(Some("text"));
            self.frame.set_parent(&*bar);
            self.connect_frame();

            self.field.set_visible(false);
            let cancel = icon_button(icon::CLOSE, Size::Small, "Cancel");
            cancel.connect_clicked(glib::clone!(
                #[weak]
                bar,
                move |_| bar.leave()
            ));
            self.field.add_button(&cancel);
            self.field.set_parent(&*bar);

            let keys = gtk::EventControllerKey::new();
            keys.connect_key_pressed(glib::clone!(
                #[weak]
                bar,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, key, _, _| {
                    if key == gdk::Key::Escape {
                        bar.leave();
                        glib::Propagation::Stop
                    } else {
                        glib::Propagation::Proceed
                    }
                }
            ));
            bar.add_controller(keys);
        }

        fn dispose(&self) {
            self.frame.unparent();
            self.field.unparent();
        }
    }

    impl WidgetImpl for PathBar {
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let (min, natural, ..) = self.shown_child().measure(orientation, for_size);
            (min, natural, -1, -1)
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let shown = self.shown_child();
            let place = self.frame.hadjustment();
            let before = (place.upper(), place.page_size());
            shown.allocate(width, height, baseline, None);
            // Коли змінилися теки чи ширина, на екрані кінець шляху: там поточна тека. Не в сигналі
            // прокрутки: він іде посеред розкладання, і теки лишилися б на старому місці.
            if (place.upper(), place.page_size()) != before {
                place.set_value(place.upper() - place.page_size());
                shown.allocate(width, height, baseline, None);
            }
        }
    }

    impl PathBar {
        /// Рамка з теками або поле, у якому набирають шлях.
        fn shown_child(&self) -> &gtk::Widget {
            if self.field.get_visible() {
                self.field.upcast_ref()
            } else {
                self.frame.upcast_ref()
            }
        }

        fn connect_frame(&self) {
            let click = gtk::GestureClick::new();
            click.connect_pressed(glib::clone!(
                #[weak(rename_to = bar)]
                self.obj(),
                move |click, _, x, y| {
                    // Кнопка теки зробить своє сама.
                    let is_on_folder = click
                        .widget()
                        .and_then(|frame| frame.pick(x, y, gtk::PickFlags::DEFAULT))
                        .and_then(|picked| picked.ancestor(gtk::Button::static_type()))
                        .is_some();
                    if !is_on_folder {
                        bar.edit();
                    }
                }
            ));
            self.frame.add_controller(click);

            let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
            // Раніше за саму прокрутку: вертикальної в неї тут немає.
            wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
            wheel.connect_scroll(glib::clone!(
                #[weak(rename_to = frame)]
                self.frame,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |wheel, _, down| {
                    let place = frame.hadjustment();
                    let step = match wheel.unit() {
                        gdk::ScrollUnit::Surface => 1.0,
                        _ => place.step_increment(),
                    };
                    place.set_value(place.value() + down * step);
                    glib::Propagation::Stop
                }
            ));
            self.frame.add_controller(wheel);
        }
    }
}

glib::wrapper! {
    /// Де ми зараз: теки шляху кнопками або стан пошуку. Клац по поточній теці чи повз теки дає
    /// набрати шлях.
    ///
    /// Сигнали: `open-folder` зі шляхом теки, яку натиснули, і `done`, коли клавіатурі час деінде —
    /// набирати передумали або теки, серед яких вона була, зникають.
    pub struct PathBar(ObjectSubclass<imp::PathBar>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for PathBar {
    fn default() -> Self {
        glib::Object::new()
    }
}

/// Теки шляху `directory` від найближчого до неї з місць `places` до неї самої. Місце має в шляху
/// свою назву й значок.
fn folders(directory: &str, places: &[(Place, Icon)]) -> Vec<(Place, Option<Icon>)> {
    let mut folders = Vec::new();
    for folder in path::ancestors(directory) {
        if let Some((place, icon)) = places.iter().find(|(place, _)| place.path == folder) {
            folders.push((place.clone(), Some(*icon)));
            break;
        }
        folders.push((Place::folder(folder), None));
    }
    folders.reverse();
    folders
}

impl PathBar {
    /// Показує шлях теки `directory` від найближчого до неї з місць `places`. Віддає показані
    /// наново теки з їхніми кнопками: якщо на екрані вже саме цей шлях, нових немає.
    pub fn show_folder(
        &self,
        directory: &str,
        places: &[(Place, Icon)],
    ) -> Vec<(String, gtk::Button)> {
        let imp = self.imp();
        show_text(&imp.status, "");
        imp.folders.set_visible(true);
        let shown = folders(directory, places);
        if *imp.shown.borrow() == shown {
            return Vec::new();
        }
        let is_same_folder = {
            let before = imp.shown.borrow();
            before
                .last()
                .is_some_and(|(folder, _)| folder.path == directory)
        };
        // Шлях тієї самої теки можна набирати далі.
        if has_keyboard(self) && !(is_same_folder && self.is_editing()) {
            self.leave();
        }
        while let Some(child) = imp.folders.first_child() {
            imp.folders.remove(&child);
        }
        let mut buttons = Vec::new();
        for (index, (folder, icon)) in shown.iter().enumerate() {
            if index > 0 {
                imp.folders.append(&label("/", &[]));
            }
            let button = self.folder_button(folder, *icon, index + 1 == shown.len());
            imp.folders.append(&button);
            buttons.push((folder.path.clone(), button));
        }
        imp.shown.replace(shown);
        buttons
    }

    fn folder_button(&self, folder: &Place, icon: Option<Icon>, is_current: bool) -> gtk::Button {
        let content = stack(gtk::Orientation::Horizontal, &["gap-2"]);
        if let Some(icon) = icon {
            content.append(&icon.image());
        }
        content.append(&name_label(&folder.name, is_current));
        let button = gtk::Button::builder()
            .child(&content)
            .valign(gtk::Align::Center)
            .focus_on_click(false)
            .tooltip_text(&folder.path)
            .css_classes(["path-folder"])
            .build();
        if is_current {
            button.add_css_class("current");
        } else {
            button.set_cursor_from_name(Some("default"));
        }
        let folder = folder.path.clone();
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = bar)]
            self,
            move |_| {
                if is_current {
                    bar.edit();
                } else {
                    bar.emit_by_name::<()>("open-folder", &[&folder]);
                }
            }
        ));
        button
    }

    /// Показує стан пошуку замість тек.
    pub fn show_status(&self, status: &str) {
        self.imp().folders.set_visible(false);
        show_text(&self.imp().status, status);
    }

    /// Дає набрати шлях: у полі повний шлях поточної теки. Уже почате лишається.
    pub fn edit(&self) {
        let imp = self.imp();
        let input = imp.field.input();
        if !self.is_editing() {
            let shown = imp.shown.borrow();
            input.set_text(shown.last().map_or("", |(folder, _)| &folder.path));
        }
        imp.field.set_visible(true);
        input.grab_focus_without_selecting();
        input.set_position(-1);
        // Після того, як клавіатура перейшла: зі схованої кнопки GTK повів би її деінде.
        imp.frame.set_visible(false);
    }

    /// Знову показує теки замість поля; набране зникає.
    pub fn stop_editing(&self) {
        self.imp().frame.set_visible(true);
        self.imp().field.set_visible(false);
    }

    /// Клавіатурі тут більше нема чого робити.
    fn leave(&self) {
        self.emit_by_name::<()>("done", &[]);
        self.stop_editing();
    }

    /// Чи шлях зараз набирають.
    #[must_use]
    pub fn is_editing(&self) -> bool {
        self.imp().field.get_visible()
    }

    /// Поле, у якому набирають шлях.
    #[must_use]
    pub fn field(&self) -> &TextField {
        &self.imp().field
    }

    /// Натиснули теку вище за поточну.
    pub fn connect_open_folder(&self, handler: impl Fn(&Self, &str) + 'static) {
        self.connect_closure(
            "open-folder",
            false,
            glib::closure_local!(move |bar: &Self, folder: &str| handler(bar, folder)),
        );
    }

    /// Клавіатурі час деінде.
    pub fn connect_done(&self, handler: impl Fn(&Self) + 'static) {
        self.connect_closure(
            "done",
            false,
            glib::closure_local!(move |bar: &Self| handler(bar)),
        );
    }
}

/// Назва теки. Довга скорочується посередині, коли бракує місця; майже найкоротша — ні.
fn name_label(name: &str, is_current: bool) -> gtk::Label {
    let shortest = if is_current {
        MIN_CURRENT_CHARS
    } else {
        MIN_NAME_CHARS
    };
    let length = i32::try_from(name.chars().count()).unwrap_or(i32::MAX);
    if length > shortest + shortest / 2 {
        let label = line(name, pango::EllipsizeMode::Middle, &[]);
        label.set_width_chars(shortest);
        label
    } else {
        line(name, pango::EllipsizeMode::None, &[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::icon;

    /// Шлях теки, як його показано, коли відомі ці місця.
    fn shown(directory: &str, places: &[(&str, &str, Icon)]) -> Vec<String> {
        let places: Vec<_> = places
            .iter()
            .map(|(path, name, icon)| {
                let place = Place {
                    path: (*path).to_owned(),
                    name: (*name).to_owned(),
                };
                (place, *icon)
            })
            .collect();
        folders(directory, &places)
            .into_iter()
            .map(|(folder, icon)| match icon {
                Some(icon) => format!("[{}] {} {}", icon.name(), folder.name, folder.path),
                None => format!("{} {}", folder.name, folder.path),
            })
            .collect()
    }

    #[test]
    fn a_path_starts_from_the_nearest_place_above_the_folder() {
        let (home, drive) = (icon::HOME, icon::DRIVE);
        let places = [
            ("/home/me", "Home", home),
            ("/home/me/disk", "Photos", drive),
            ("/", "Root", drive),
        ];
        assert_eq!(
            shown("/home/me/a/b", &places),
            [
                "[cv-home-symbolic] Home /home/me",
                "a /home/me/a",
                "b /home/me/a/b"
            ]
        );
        assert_eq!(
            shown("/home/me/disk/a", &places),
            [
                "[cv-drive-symbolic] Photos /home/me/disk",
                "a /home/me/disk/a"
            ]
        );
        assert_eq!(
            shown("/home/me", &places),
            ["[cv-home-symbolic] Home /home/me"]
        );
        // Не місце, а лише схоже на нього початком назви.
        assert_eq!(
            shown("/home/me2", &places),
            ["[cv-drive-symbolic] Root /", "home /home", "me2 /home/me2"]
        );
        assert_eq!(shown("/", &places), ["[cv-drive-symbolic] Root /"]);
    }

    #[test]
    fn of_two_names_of_one_place_the_first_counts() {
        let places = [
            ("/data", "photos", icon::FOLDER),
            ("/data", "Data", icon::DRIVE),
        ];
        assert_eq!(
            shown("/data", &places),
            ["[cv-folder-symbolic] photos /data"]
        );
    }
}

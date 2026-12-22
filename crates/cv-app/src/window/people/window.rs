//! Вікно «People»: люди й групи без імені ліворуч, обличчя вибраної людини — праворуч.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::Arc;

use cv_collection::collection::Collection;
use cv_collection::error::Result;
use cv_collection::people::{GroupingSettings, Person};
use cv_core::cancel::Cancel;
use gtk::prelude::*;
use gtk::{gio, glib};

use super::avatars::{Avatars, Row};
use super::details::{Contents, Details};
use super::fresh::Fresh;
use super::rows::{Owner, PersonRow};
use crate::dialogs::{self, frame::close_with};
use crate::files::tiles::Tiles;
use crate::text::grouped;
use crate::tokens::{SIZE_TILE_SM, SPACE_3};
use crate::widgets::name_field::NameField;
use crate::widgets::{
    Clamp, SliderField, StatusBar, TextField, bar_separator, button, check_button, icon, label,
    message, number_field, stack,
};
use crate::window::MainWindow;
use crate::window::status::shown_path;

const WIDTH: i32 = 1120;
const HEIGHT: i32 = 720;
const DETAILS_WIDTH: i32 = 400;
const FILTER_WIDTH: i32 = 240;
const SLIDER_WIDTH: i32 = 260;
const NUMBER_WIDTH: i32 = 112;
const EMPTY_WIDTH: i32 = 460;

const EMPTY: &str = "No people yet. To find faces, open a folder of the collection in the main \
     window and choose “Thumbnails, hashes and faces” next to the thumbnails button in the toolbar.";

/// Кого виділити, коли людей перечитають.
#[derive(Debug, Clone, Copy)]
pub(super) struct Wanted {
    pub(super) person: i64,
    /// Лише якщо нікого з виділених уже немає. Чи це так, видно з людей не старіших за цей стан
    /// колекції.
    pub(super) if_none_left: Option<u64>,
}

/// Обличчя, які от-от зникнуть зі списку: після цього клавіатура переходить на сусіднє.
#[derive(Debug)]
pub(super) struct Leaving {
    pub(super) position: u32,
    pub(super) faces: HashSet<i64>,
}

#[derive(Debug)]
pub(in crate::window) struct PeopleWindow {
    pub(super) window: gtk::Window,
    pub(super) main: MainWindow,
    pub(super) collection: Arc<Collection>,
    filter: TextField,
    show_hidden: gtk::CheckButton,
    pub(super) strictness: SliderField,
    pub(super) min_group_size: gtk::SpinButton,
    empty: Clamp,
    pub(super) persons: Rc<Avatars<PersonRow>>,
    pub(super) details: Details,
    status: StatusBar,
    /// Усі, хто є, у тому порядку, у якому їх видно.
    pub(super) people: RefCell<Vec<PersonRow>>,
    fresh: Fresh,
    /// Чиї обличчя й пропозиції показано чи читається, і з якого стану колекції.
    detailed: Cell<Option<(Owner, Option<u64>)>>,
    /// Їхнє читання: щойно виберуть іншого, воно стає зайвим.
    reading_details: RefCell<Option<Arc<Cancel>>>,
    pub(super) wanted: Cell<Option<Wanted>>,
    pub(super) leaving: RefCell<Option<Leaving>>,
    pub(super) actions: OnceCell<gio::SimpleActionGroup>,
}

/// Усі, хто є, а насамкінець — обличчя, які нічиї.
fn read_people(collection: &Collection) -> Result<Vec<PersonRow>> {
    let mut people: Vec<_> = collection
        .persons()?
        .into_iter()
        .map(PersonRow::Person)
        .collect();
    people.extend(collection.ungrouped()?.map(PersonRow::Nobody));
    Ok(people)
}

impl PeopleWindow {
    /// Відкриває вікно; людей воно покаже, коли прочитає.
    pub(super) fn open(main: &MainWindow, collection: Arc<Collection>) -> Rc<Self> {
        let window = gtk::Window::builder()
            .title("People")
            .default_width(WIDTH)
            .default_height(HEIGHT)
            .transient_for(main)
            .build();
        close_with(&window, main.upcast_ref());

        let pictures = main.pictures();
        let tiles = Tiles {
            size: SIZE_TILE_SM,
            padding: 2 * SPACE_3,
        };
        let people = Rc::new(Self {
            window,
            main: main.clone(),
            collection,
            filter: TextField::new("Filter by name"),
            show_hidden: check_button("Show hidden"),
            strictness: SliderField::new(
                "Grouping",
                0,
                i32::from(GroupingSettings::MAX_STRICTNESS),
            ),
            min_group_size: number_field(1, i32::from(GroupingSettings::MAX_MIN_GROUP_SIZE)),
            empty: Clamp::new(&empty_message(), EMPTY_WIDTH),
            persons: Avatars::grid(&["files", "tiles"], tiles, pictures),
            details: Details::new(pictures),
            status: StatusBar::default(),
            people: RefCell::default(),
            fresh: Fresh::default(),
            detailed: Cell::new(None),
            reading_details: RefCell::default(),
            wanted: Cell::new(None),
            leaving: RefCell::default(),
            actions: OnceCell::new(),
        });
        people.lay_out();
        people.connect();
        people.connect_actions();
        people.connect_drag();
        people.show_selection();
        people.read_settings();
        people.reload_if_changed();
        people.window.present();
        people.persons.view().grab_focus();
        people
    }

    fn lay_out(&self) {
        let bar = stack(gtk::Orientation::Horizontal, &["bar", "wide"]);
        self.filter.set_leading_icon(icon::SEARCH);
        self.filter.set_width_request(FILTER_WIDTH);
        self.filter.set_valign(gtk::Align::Center);
        bar.append(&self.filter);
        bar.append(&self.show_hidden);
        self.strictness.set_ends("Looser", "Stricter");
        self.strictness.set_width_request(SLIDER_WIDTH);
        self.strictness.set_valign(gtk::Align::Center);
        self.strictness.set_halign(gtk::Align::End);
        self.strictness.set_hexpand(true);
        self.strictness.set_tooltip_text(Some(
            "How similar faces must be to be one person. Looser: bigger groups, but different \
             people are more often together. Stricter: fewer mistakes, but the same person is more \
             often split into several groups.",
        ));
        bar.append(&self.strictness);
        bar.append(&bar_separator());
        let size = stack(gtk::Orientation::Horizontal, &["gap-2"]);
        size.set_tooltip_text(Some("Unnamed groups with fewer faces are not shown"));
        let size_label = label("Min group size", &["muted"]);
        size_label.set_mnemonic_widget(Some(&self.min_group_size));
        self.min_group_size.set_width_request(NUMBER_WIDTH);
        self.min_group_size.set_valign(gtk::Align::Center);
        size.append(&size_label);
        size.append(&self.min_group_size);
        bar.append(&size);
        let regroup = button("Regroup");
        regroup.set_action_name(Some("people.regroup"));
        regroup.set_tooltip_text(Some(
            "Group faces again with these settings: names and your decisions stay",
        ));
        bar.append(&regroup);

        self.empty.set_visible(false);
        self.empty.set_valign(gtk::Align::Center);
        let left = gtk::Overlay::builder().child(self.persons.widget()).build();
        left.add_overlay(&self.empty);
        let halves = gtk::Paned::builder()
            .start_child(&left)
            .end_child(self.details.widget())
            .resize_end_child(false)
            .shrink_start_child(false)
            .shrink_end_child(false)
            .position(WIDTH - DETAILS_WIDTH)
            .vexpand(true)
            .build();

        self.status.view().set_visible(false);
        let content = stack(gtk::Orientation::Vertical, &[]);
        content.append(&bar);
        content.append(&halves);
        content.append(&self.status);
        self.window.set_child(Some(&content));
    }

    fn connect(self: &Rc<Self>) {
        self.filter.input().connect_changed(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |_| people.show_people()
        ));
        self.show_hidden.connect_toggled(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |_| people.show_people()
        ));
        self.persons.connect_selection_changed(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move || people.show_selection()
        ));
        let name = &self.details.name;
        name.connect_closure(
            "name-changed",
            false,
            glib::closure_local!(
                #[weak_allow_none(rename_to = people)]
                self,
                move |_: NameField, name: String| {
                    if let Some(people) = people {
                        people.rename_shown(&name);
                    }
                }
            ),
        );
        name.connect_closure(
            "done",
            false,
            glib::closure_local!(
                #[weak_allow_none(rename_to = people)]
                self,
                move |_: NameField| {
                    if let Some(people) = people {
                        people.focus_selected();
                    }
                }
            ),
        );
        self.details.choice.connect_selected_notify(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |_| {
                people.details.show_tab();
                people.show_status();
            }
        ));
        self.details.faces.connect_selection_changed(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move || people.show_status()
        ));
        self.details
            .suggestions
            .connect_selection_changed(glib::clone!(
                #[weak(rename_to = people)]
                self,
                move || people.show_status()
            ));
        self.window.connect_is_active_notify(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |window| {
                if window.is_active() {
                    people.reload_if_changed();
                }
            }
        ));
    }

    fn read_settings(self: &Rc<Self>) {
        self.spawn(async |people| {
            let read = dialogs::read(
                &people.window,
                &people.collection,
                Collection::grouping_settings,
            );
            if let Some(settings) = read.await {
                people.strictness.set_value(i32::from(settings.strictness));
                people
                    .min_group_size
                    .set_value(settings.min_group_size.into());
            }
        });
    }

    /// Робота вікна; закрите її не продовжує.
    pub(super) fn spawn(self: &Rc<Self>, work: impl AsyncFnOnce(Rc<Self>) + 'static) {
        let people = Rc::clone(self);
        dialogs::spawn(&self.window, async move { work(people).await });
    }

    // ---- Люди ----

    /// Перечитує людей, якщо відтоді в колекції щось змінилося. Інакше кожне перемикання між
    /// вікнами читало б їх усіх.
    pub(in crate::window) fn reload_if_changed(self: &Rc<Self>) {
        if !self.fresh.start_loading(&self.collection) {
            return;
        }
        self.spawn(async |people| {
            let loading = people.fresh.load(
                &people.main,
                &people.window,
                &people.collection,
                read_people,
                |read| people.take_people(read),
            );
            loading.await;
            // Чого не виділено досі, того вже немає.
            people.select_wanted();
        });
    }

    fn take_people(self: &Rc<Self>, people: Vec<PersonRow>) {
        self.empty.set_visible(people.is_empty());
        let names = people.iter().filter_map(PersonRow::name);
        self.details
            .name
            .set_options(names.map(ToOwned::to_owned).collect());
        self.people.replace(people);
        self.show_people();
        self.select_wanted();
    }

    /// Показує тих, кого пропускає фільтр.
    fn show_people(self: &Rc<Self>) {
        let filter = self.filter.text().trim().to_lowercase();
        let with_hidden = self.show_hidden.is_active();
        let shown = {
            let people = self.people.borrow();
            let shown = people.iter().filter(|row| {
                let is_hidden = row.person().is_some_and(|person| person.is_hidden);
                let name = row.name().unwrap_or_default();
                (with_hidden || !is_hidden)
                    && (filter.is_empty() || name.to_lowercase().contains(&filter))
            });
            shown.cloned().collect()
        };
        self.persons.set(shown);
        self.show_selection();
    }

    /// Виділяє людину, щойно її буде видно. Якщо її ховає фільтр, він скидається.
    pub(super) fn select_person(self: &Rc<Self>, person: i64) {
        self.wanted.set(Some(Wanted {
            person,
            if_none_left: None,
        }));
        self.select_wanted();
    }

    fn select_wanted(&self) {
        let Some(wanted) = self.wanted.get() else {
            return;
        };
        if let Some(changed) = wanted.if_none_left {
            if self.fresh.version().is_none_or(|shown| shown < changed) {
                return;
            }
            if self.persons.selected_count() > 0 {
                self.wanted.set(None);
                return;
            }
        }
        // Нових людей ще, може, не прочитано; прочитано всіх, а її немає — шукати нікого.
        let person = self.person(wanted.person);
        if person.is_some() || !self.fresh.is_loading() {
            self.wanted.set(None);
        }
        let Some(person) = person else {
            return;
        };
        let row = Owner::Person(person.id);
        if self.persons.position_of(row).is_none() {
            self.filter.set_text("");
            if person.is_hidden {
                self.show_hidden.set_active(true);
            }
        }
        if let Some(position) = self.persons.position_of(row) {
            self.persons.select_only(position, true);
        }
    }

    pub(super) fn person(&self, id: i64) -> Option<Person> {
        let people = self.people.borrow();
        let mut people = people.iter().filter_map(PersonRow::person);
        people.find(|person| person.id == id).cloned()
    }

    /// Повертає клавіатуру до людини, чиє ім'я щойно правили.
    fn focus_selected(&self) {
        if let Some(&first) = self.persons.selected_positions().first() {
            self.persons.focus(first);
        }
    }

    // ---- Вибране ----

    /// Показує все, що стосується виділених.
    fn show_selection(self: &Rc<Self>) {
        let selected = self.persons.selected();
        self.details.show_selected(&selected, self.main.pictures());
        self.update_actions(&selected);
        self.show_status();

        let detailed = match &selected[..] {
            [row] => Some((row.key(), self.fresh.version())),
            _ => None,
        };
        // Фільтр теж приводить сюди, а обличчя людини від нього не міняються.
        if self.detailed.replace(detailed) == detailed {
            return;
        }
        let reading = if let [row] = &selected[..] {
            Some(self.read_details(row.clone()))
        } else {
            self.details.clear();
            None
        };
        if let Some(previous) = self.reading_details.replace(reading) {
            previous.cancel();
        }
    }

    fn read_details(self: &Rc<Self>, row: PersonRow) -> Arc<Cancel> {
        let reading = Arc::new(Cancel::new());
        let cancel = Arc::clone(&reading);
        // Зайве не обривається, а лише нічого не показує: воно може чекати, доки закриють
        // повідомлення про помилку.
        self.spawn(async move |people| {
            let owner = row.key();
            let shown = people.details.faces_of(owner);
            let read = dialogs::read(&people.window, &people.collection, {
                let cancel = Arc::clone(&cancel);
                move |collection| Contents::read(collection, &row, &shown, &cancel)
            });
            if let Some(contents) = read.await
                && !cancel.is_cancelled()
            {
                people
                    .details
                    .show_contents(owner, contents, &people.people.borrow());
                people.focus_next_face();
                people.show_status();
            }
        });
        reading
    }

    /// Обличчя, з якими щось зробили, зникли: далі — перше з тих, що були за ними.
    fn focus_next_face(&self) {
        let faces = &self.details.faces;
        let is_gone = self
            .leaving
            .borrow()
            .as_ref()
            .is_some_and(|leaving| faces.keys().all(|face| !leaving.faces.contains(&face)));
        if is_gone && let Some(leaving) = self.leaving.take() {
            let last = faces.len().saturating_sub(1);
            faces.select_only(leaving.position.min(last), true);
        }
    }

    /// Скільки людей і де лежать фото вибраних облич.
    fn show_status(&self) {
        let count = self.persons.len();
        let people = if count == 1 { "person" } else { "people" };
        let mut items = format!("{} {people}", grouped(count.into()));
        let selected = self.persons.selected_count();
        if selected > 0 {
            items = format!("{items} · {} selected", grouped(selected));
        }
        self.status.set_items(&items);

        let root = self.collection.place().root();
        let place = self.details.selected_place();
        let place = place.map(|place| shown_path(root, &place));
        self.status.set_selection("", &place.unwrap_or_default());
    }
}

fn empty_message() -> gtk::Label {
    let empty = message(EMPTY, &["muted"]);
    empty.set_justify(gtk::Justification::Center);
    empty
}

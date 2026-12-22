//! Що роблять у вікні «People» з людьми, обличчями й пропозиціями: кнопками, меню, клавішами й
//! перетягуванням.

use std::rc::Rc;
use std::sync::Arc;

use cv_collection::collection::Collection;
use cv_collection::error::Result;
use cv_collection::people::{GroupingSettings, Person, Regroup};
use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use super::avatars::Row;
use super::menus::{Run, actions, move_menu, reject_label};
use super::rows::{
    FaceRow, Owner, PersonRow, Suggested, SuggestedKey, SuggestionRow, display_name,
};
use super::window::{Leaving, PeopleWindow, Wanted};
use crate::dialogs;
use crate::files::search;
use crate::text::grouped;
use crate::widgets::add_shortcut;
use crate::widgets::entry::{PersonTile, set_drop_target};
use crate::window::commands::enable;
use crate::window::menus::popup;
use crate::window::work::Kind;

const ACTIONS: &[(&str, Run<PeopleWindow>)] = &[
    ("show-photos", PeopleWindow::show_photos),
    ("rename", |people| people.details.name.edit()),
    ("remove-name", PeopleWindow::remove_name),
    ("toggle-hidden", PeopleWindow::toggle_hidden),
    ("merge", PeopleWindow::merge_selected),
    ("regroup", |people| {
        people.spawn(async |people| people.regroup().await);
    }),
    ("reject-faces", PeopleWindow::reject_faces),
    ("move-face-to-new", |people| {
        let faces = people.selected_faces();
        people.spawn(async move |people| people.move_to_new(faces).await);
    }),
    ("set-cover", PeopleWindow::set_cover),
    ("show-in-folder", |people| {
        if let Some(face) = people.details.faces.only_selected() {
            people.show_in_folder(face.face.photo);
        }
    }),
];

/// Те, що тягнуть.
#[derive(Debug, Clone)]
enum Dragged {
    Persons(Vec<Person>),
    /// Обличчя й той, чиї вони.
    Faces {
        faces: Vec<i64>,
        owner: Owner,
    },
}

impl Dragged {
    /// Чи є сенс відпустити це на людині.
    fn suits(&self, target: &Person) -> bool {
        match self {
            Self::Persons(persons) => persons.iter().all(|person| person.id != target.id),
            Self::Faces { owner, .. } => *owner != Owner::Person(target.id),
        }
    }
}

fn ids(persons: &[Person]) -> Vec<i64> {
    persons.iter().map(|person| person.id).collect()
}

/// Про що питають перед об'єднанням.
fn merge_question(target: &Person, sources: &[Person]) -> String {
    let what = match sources {
        [person] => format!("“{}”", display_name(person)),
        persons => format!("{} people", grouped(persons.len() as u64)),
    };
    let names = sources.iter().filter_map(|person| person.name.as_ref());
    let names: Vec<_> = names.map(|name| format!("“{name}”")).collect();
    let lost = match &names[..] {
        [] => String::new(),
        [name] => format!(" The name {name} will be removed."),
        names => format!(" The names {} will be removed.", names.join(", ")),
    };
    let target = display_name(target);
    format!("Merge {what} into “{target}”? They will be one person.{lost}")
}

impl PeopleWindow {
    pub(super) fn connect_actions(self: &Rc<Self>) {
        let group = actions(self, ACTIONS, |people, target| {
            people.move_faces(people.selected_faces(), target);
        });
        self.window.insert_action_group("people", Some(&group));
        let _ = self.actions.set(group);

        add_shortcut(&self.window, "F2", "people.rename");
        add_shortcut(self.details.faces.view(), "Delete", "people.reject-faces");
        self.connect_lists();
    }

    fn connect_lists(self: &Rc<Self>) {
        self.persons.connect_activate(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |row| people.show_photos_of(&row)
        ));
        self.persons.connect_menu(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |place| people.open_persons_menu(place)
        ));
        let faces = &self.details.faces;
        faces.connect_activate(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |face| people.show_in_folder(face.face.photo)
        ));
        faces.connect_menu(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |place| people.open_faces_menu(place)
        ));
        let suggestions = &self.details.suggestions;
        suggestions.connect_activate(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |suggestion| people.open_suggestion(suggestion)
        ));
        suggestions.connect_cells(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |cell| {
                people.connect_answer(&cell.accept, Self::accept);
                people.connect_answer(&cell.decline, Self::decline);
            }
        ));
    }

    /// Кнопка в рядку пропозиції.
    fn connect_answer(self: &Rc<Self>, button: &gtk::Button, answer: fn(&Rc<Self>, SuggestedKey)) {
        button.connect_clicked(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |button| {
                let suggestion = people.details.suggestions.row_with(button.upcast_ref());
                if let Some(suggestion) = suggestion {
                    answer(&people, suggestion.key());
                }
            }
        ));
    }

    /// Вмикає те, що можна зробити з виділеними.
    pub(super) fn update_actions(&self, selected: &[PersonRow]) {
        let Some(actions) = self.actions.get() else {
            return;
        };
        let count = selected.iter().filter_map(PersonRow::person).count();
        let is_one = selected.len() == 1 && count == 1;
        enable(actions, "show-photos", is_one);
        enable(actions, "rename", is_one);
        enable(
            actions,
            "remove-name",
            is_one && selected[0].name().is_some(),
        );
        enable(actions, "toggle-hidden", count > 0);
        enable(actions, "merge", count > 1);
    }

    /// Змінює людей. `None` — не вийшло, і чому, вже сказано.
    async fn change<T: Send + 'static>(
        &self,
        change: impl FnOnce(&Collection) -> Result<T> + Send + 'static,
    ) -> Option<T> {
        self.main.change_people(&self.window, change).await
    }

    fn start_change(
        self: &Rc<Self>,
        change: impl FnOnce(&Collection) -> Result<()> + Send + 'static,
    ) {
        self.spawn(async move |people| {
            people.change(change).await;
        });
    }

    // ---- Люди ----

    /// Виділені, крім облич, які нічиї: їх не ховають і ні з ким не об'єднують.
    fn selected_persons(&self) -> Vec<Person> {
        let selected = self.persons.selected().into_iter();
        selected.filter_map(PersonRow::into_person).collect()
    }

    fn show_photos(self: &Rc<Self>) {
        if let Some(row) = self.persons.only_selected() {
            self.show_photos_of(&row);
        }
    }

    fn show_photos_of(&self, row: &PersonRow) {
        if let Some(person) = row.person() {
            self.main.show_photos_of(search::Person {
                id: person.id,
                name: person.name.clone(),
            });
        }
    }

    /// Дає набране ім'я тому, чиє поле показано.
    pub(super) fn rename_shown(self: &Rc<Self>, name: &str) {
        if let Some(person) = self.details.person() {
            self.rename(person, name.to_owned());
        }
    }

    fn remove_name(self: &Rc<Self>) {
        if let Some(person) = self.details.person() {
            self.rename(person, String::new());
        }
    }

    /// Якщо так уже звуть іншого, пропонує їх об'єднати.
    fn rename(self: &Rc<Self>, person: Person, name: String) {
        self.spawn(async move |people| {
            let renamed = people
                .change({
                    let name = name.clone();
                    move |collection| collection.rename_person(person.id, &name)
                })
                .await;
            match renamed {
                Some(None) => return,
                Some(Some(other)) => {
                    let existing = people.person(other).and_then(|other| other.name);
                    let existing = existing.unwrap_or(name);
                    let question = format!(
                        "“{existing}” is already in the collection. Is this the same person? \
                         Their faces will be merged."
                    );
                    if dialogs::confirm(&people.window, "Merge people", &question).await {
                        people.merge_into(other, vec![person.id]).await;
                        return;
                    }
                }
                None => {}
            }
            // Набраного імені він не дістав.
            let shown = people.details.person();
            if shown.is_some_and(|shown| shown.id == person.id) {
                let name = person.name.as_deref().unwrap_or_default();
                people.details.name.set_name(name);
            }
        });
    }

    /// Ховає виділених, а якщо всі вже сховані — показує.
    fn toggle_hidden(self: &Rc<Self>) {
        let selected = self.selected_persons();
        let is_hidden = !selected.iter().all(|person| person.is_hidden);
        let selected = ids(&selected);
        self.start_change(move |collection| collection.set_persons_hidden(&selected, is_hidden));
    }

    /// Лишається перший з іменем, а якщо таких немає — перший.
    fn merge_selected(self: &Rc<Self>) {
        let mut selected = self.selected_persons();
        if selected.len() > 1 {
            let named = selected.iter().position(|person| person.name.is_some());
            let target = selected.remove(named.unwrap_or(0));
            self.merge(target, selected);
        }
    }

    fn merge(self: &Rc<Self>, target: Person, sources: Vec<Person>) {
        self.spawn(async move |people| {
            let question = merge_question(&target, &sources);
            if dialogs::confirm(&people.window, "Merge people", &question).await {
                people.merge_into(target.id, ids(&sources)).await;
            }
        });
    }

    /// Об'єднує; якщо виділених після цього не лишилося, виділеним стає той, з ким об'єднали.
    async fn merge_into(&self, target: i64, sources: Vec<i64>) {
        let merged = self
            .change(move |collection| collection.merge_persons(target, &sources))
            .await;
        if merged.is_some() {
            self.wanted.set(Some(Wanted {
                person: target,
                if_none_left: Some(self.collection.people_version()),
            }));
        }
    }

    /// Зберігає налаштування й групує наново всіх.
    async fn regroup(&self) {
        let strictness = u8::try_from(self.strictness.value()).unwrap_or(0);
        let min_group_size = u8::try_from(self.min_group_size.value_as_int()).unwrap_or(1);
        let collection = Arc::clone(&self.collection);
        let grouped = self
            .main
            .run_over(
                &self.window,
                Kind::Exclusive,
                "Grouping faces",
                move |job| {
                    collection.set_grouping_settings(GroupingSettings {
                        strictness,
                        min_group_size,
                    })?;
                    collection.group_faces(Regroup::All, &job.cancel, &|fraction| {
                        job.progress.report(Some(fraction), "Grouping faces...");
                    })
                },
            )
            .await;
        dialogs::accept(&self.window, grouped).await;
    }

    fn open_persons_menu(&self, place: &gdk::Rectangle) {
        let selected = self.selected_persons();
        let menu = gio::Menu::new();
        let is_hidden = selected.iter().all(|person| person.is_hidden);
        match &selected[..] {
            [] => return,
            [person] => {
                menu.append(Some("Show photos"), Some("people.show-photos"));
                let rename = match person.name {
                    Some(_) => "Rename",
                    None => "Add a name",
                };
                menu.append(Some(rename), Some("people.rename"));
                if person.name.is_some() {
                    menu.append(Some("Remove name"), Some("people.remove-name"));
                }
            }
            _ => menu.append(Some("Merge"), Some("people.merge")),
        }
        let hide = if is_hidden { "Unhide" } else { "Hide" };
        menu.append(Some(hide), Some("people.toggle-hidden"));
        popup(&menu, self.persons.view(), Some(place));
    }

    // ---- Обличчя ----

    fn selected_faces(&self) -> Vec<i64> {
        let faces = self.details.faces.selected();
        faces.iter().map(|face| face.face.face).collect()
    }

    /// Запам'ятовує, які обличчя зараз зникнуть зі списку.
    fn note_leaving(&self, faces: &[i64]) {
        let first = self.details.faces.selected_positions().first().copied();
        self.leaving.replace(first.map(|position| Leaving {
            position,
            faces: faces.iter().copied().collect(),
        }));
    }

    /// «Це не він».
    fn reject_faces(self: &Rc<Self>) {
        let faces = self.selected_faces();
        let Some(person) = self.details.owner_person().filter(|_| !faces.is_empty()) else {
            return;
        };
        self.note_leaving(&faces);
        self.start_change(move |collection| collection.reject_faces(&faces, person));
    }

    fn move_faces(self: &Rc<Self>, faces: Vec<i64>, target: i64) {
        if !faces.is_empty() {
            self.note_leaving(&faces);
            self.start_change(move |collection| collection.assign_faces(&faces, target));
        }
    }

    async fn move_to_new(&self, faces: Vec<i64>) {
        let Some(name) = super::ask_new_person(&self.window, faces.len()).await else {
            return;
        };
        self.note_leaving(&faces);
        self.change(move |collection| collection.assign_faces_to_name(&faces, &name))
            .await;
    }

    fn set_cover(self: &Rc<Self>) {
        let face = self.details.faces.only_selected();
        if let (Some(person), Some(face)) = (self.details.owner_person(), face) {
            let face = face.face.face;
            self.start_change(move |collection| collection.set_person_cover(person, face));
        }
    }

    fn show_in_folder(self: &Rc<Self>, photo: String) {
        self.spawn(async move |people| {
            people.main.present();
            people.main.show_in_folder(&photo).await;
        });
    }

    fn open_faces_menu(&self, place: &gdk::Rectangle) {
        let owner = self.details.owner_person();
        let menu = gio::Menu::new();
        let actions = gio::Menu::new();
        if let Some(owner) = owner {
            let name = self.person(owner).and_then(|person| person.name);
            let label = reject_label(name.as_deref());
            actions.append(Some(&label), Some("people.reject-faces"));
        }
        let title = if owner.is_some() {
            "Move to"
        } else {
            "This is"
        };
        actions.append_item(&move_menu(title, &self.move_targets(owner), "people"));
        menu.append_section(None, &actions);
        if self.details.faces.only_selected().is_some() {
            let one = gio::Menu::new();
            if owner.is_some() {
                one.append(Some("Set as cover"), Some("people.set-cover"));
            }
            one.append(Some("Show in folder"), Some("people.show-in-folder"));
            menu.append_section(None, &one);
        }
        popup(&menu, self.details.faces.view(), Some(place));
    }

    /// Усі з іменем, крім того, чиї обличчя в списку.
    fn move_targets(&self, owner: Option<i64>) -> Vec<(i64, String)> {
        let people = self.people.borrow();
        let people = people.iter().filter_map(PersonRow::person);
        people
            .filter(|person| Some(person.id) != owner)
            .filter_map(|person| Some((person.id, person.name.clone()?)))
            .collect()
    }

    // ---- Пропозиції ----

    /// «Так»: обличчя чи група переходить до вибраної людини, а вибрана група — до запропонованої.
    fn accept(self: &Rc<Self>, suggested: SuggestedKey) {
        let Some(owner) = self.details.owner_person() else {
            return;
        };
        self.spawn(async move |people| match suggested {
            SuggestedKey::Face(face) => {
                let accept = move |collection: &Collection| collection.assign_faces(&[face], owner);
                people.change(accept).await;
            }
            SuggestedKey::Group(group) => people.merge_into(owner, vec![group]).await,
            SuggestedKey::Person(person) => people.merge_into(person, vec![owner]).await,
        });
    }

    /// «Ні»: більше цього не пропонується ні з того боку, ні з іншого.
    fn decline(self: &Rc<Self>, suggested: SuggestedKey) {
        let Some(owner) = self.details.owner_person() else {
            return;
        };
        self.start_change(move |collection| match suggested {
            SuggestedKey::Face(face) => collection.reject_faces(&[face], owner),
            SuggestedKey::Group(group) => collection.reject_group(group, owner),
            SuggestedKey::Person(person) => collection.reject_group(owner, person),
        });
    }

    /// Показує всі обличчя запропонованої групи чи людини, а одне обличчя — на його фото.
    fn open_suggestion(self: &Rc<Self>, suggestion: SuggestionRow) {
        let person = match suggestion.suggested {
            Suggested::Face(suggestion) => match suggestion.group {
                Some(group) => group,
                None => return self.show_in_folder(suggestion.photo),
            },
            Suggested::Person { person, .. } => person.id,
        };
        self.details.show_faces_tab();
        self.select_person(person);
    }

    // ---- Перетягування ----

    /// Людину чи обличчя можна перетягнути на іншу людину.
    pub(super) fn connect_drag(self: &Rc<Self>) {
        self.persons.connect_drag(|persons| {
            let persons = persons.into_iter();
            let persons: Vec<_> = persons.filter_map(PersonRow::into_person).collect();
            (!persons.is_empty()).then_some(Dragged::Persons(persons))
        });
        self.details.faces.connect_drag(glib::clone!(
            #[weak(rename_to = people)]
            self,
            #[upgrade_or]
            None,
            move |faces: Vec<FaceRow>| {
                Some(Dragged::Faces {
                    faces: faces.iter().map(|face| face.face.face).collect(),
                    owner: people.details.owner.get()?,
                })
            }
        ));
        self.persons.connect_cells(glib::clone!(
            #[weak(rename_to = people)]
            self,
            move |tile| people.accept_drops(tile)
        ));
    }

    fn accept_drops(self: &Rc<Self>, tile: &PersonTile) {
        let target =
            gtk::DropTarget::new(glib::BoxedAnyObject::static_type(), gdk::DragAction::MOVE);
        target.set_preload(true);
        target.connect_enter(glib::clone!(
            #[weak(rename_to = people)]
            self,
            #[weak]
            tile,
            #[upgrade_or]
            gdk::DragAction::empty(),
            move |target, _, _| people.drag_over(&tile, target)
        ));
        target.connect_motion(glib::clone!(
            #[weak(rename_to = people)]
            self,
            #[weak]
            tile,
            #[upgrade_or]
            gdk::DragAction::empty(),
            move |target, _, _| people.drag_over(&tile, target)
        ));
        target.connect_leave(glib::clone!(
            #[weak]
            tile,
            move |_| set_drop_target(&tile, false)
        ));
        target.connect_drop(glib::clone!(
            #[weak(rename_to = people)]
            self,
            #[weak]
            tile,
            #[upgrade_or]
            false,
            move |_, value, _, _| {
                set_drop_target(&tile, false);
                let target = people.person_under(&tile, value);
                if let (Some(target), Some(dragged)) = (&target, dragged_in(value)) {
                    people.take_dropped(dragged.borrow::<Dragged>().clone(), target.clone());
                }
                target.is_some()
            }
        ));
        tile.add_controller(target);
    }

    fn drag_over(&self, tile: &PersonTile, target: &gtk::DropTarget) -> gdk::DragAction {
        let person = target
            .value()
            .and_then(|value| self.person_under(tile, &value));
        set_drop_target(tile, person.is_some());
        if person.is_some() {
            gdk::DragAction::MOVE
        } else {
            gdk::DragAction::empty()
        }
    }

    /// Людина на плитці, якщо їй можна віддати те, що тягнуть.
    fn person_under(&self, tile: &PersonTile, value: &glib::Value) -> Option<Person> {
        let person = self.persons.row_with(tile.upcast_ref())?.into_person()?;
        let is_suitable = dragged_in(value)?.borrow::<Dragged>().suits(&person);
        is_suitable.then_some(person)
    }

    fn take_dropped(self: &Rc<Self>, dragged: Dragged, target: Person) {
        match dragged {
            Dragged::Persons(persons) => self.merge(target, persons),
            Dragged::Faces { faces, .. } => self.move_faces(faces, target.id),
        }
    }
}

/// Те, що тягнуть із цього вікна.
fn dragged_in(value: &glib::Value) -> Option<glib::BoxedAnyObject> {
    let content = value.get::<glib::BoxedAnyObject>().ok()?;
    let is_ours = content.try_borrow::<Dragged>().is_ok();
    is_ours.then_some(content)
}

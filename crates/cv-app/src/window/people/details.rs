//! Права панель вікна «People»: хто вибраний, його обличчя й пропозиції.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

use cv_collection::collection::Collection;
use cv_collection::error::Result;
use cv_collection::people::{NameSuggestion, Person, PersonSuggestion};
use cv_core::cancel::Cancel;
use cv_core::path;
use gtk::prelude::*;

use super::avatars::{Avatar, Avatars, Row};
use super::rows::{FACE_TILE, FaceRow, Owner, PersonRow, Suggested, SuggestionRow};
use crate::files::Pictures;
use crate::files::tiles::Tiles;
use crate::text::grouped;
use crate::tokens::SIZE_AVATAR;
use crate::widgets::name_field::NameField;
use crate::widgets::{Choice, Picture, button, label, message, stack};

/// Найменша ширина: щоб кнопки стали в один ряд.
const MIN_WIDTH: i32 = 360;

/// Вкладки.
const FACES: u32 = 0;
const SUGGESTIONS: u32 = 1;

/// Прочитане про одну людину.
#[derive(Debug)]
pub(super) struct Contents {
    root: Arc<str>,
    faces: Vec<FaceRow>,
    /// Кого їй пропонують, якщо в неї є ім'я.
    suggestions: Vec<PersonSuggestion>,
    /// Ким вона може бути, якщо імені немає.
    names: Vec<NameSuggestion>,
}

impl Contents {
    /// `shown` — обличчя, які вже на екрані: вони лишаються на своїх місцях, а нові додаються в
    /// кінці, тож список не стрибає, доки його розбирають.
    pub(super) fn read(
        collection: &Collection,
        row: &PersonRow,
        shown: &[i64],
        cancel: &Cancel,
    ) -> Result<Self> {
        // Доки читання чекало на свою чергу, вибрати могли вже іншого.
        cancel.check()?;
        let faces = match row {
            PersonRow::Person(person) => collection.person_faces(person.id)?,
            PersonRow::Nobody(_) => collection.ungrouped_faces()?,
        };
        cancel.check()?;
        let cover = row.person().map(|person| person.cover);
        let root: Arc<str> = collection.place().root().into();
        let mut faces: Vec<_> = faces
            .into_iter()
            .map(|face| FaceRow {
                is_cover: cover == Some(face.face),
                face,
                root: Arc::clone(&root),
            })
            .collect();
        let places: HashMap<i64, usize> = shown.iter().copied().zip(0..).collect();
        faces.sort_by_key(|face| places.get(&face.key()).copied().unwrap_or(usize::MAX));

        let mut contents = Self {
            root,
            faces,
            suggestions: Vec::new(),
            names: Vec::new(),
        };
        // Обличчя, які нічиї, нікому не пропонуються: їх віднесе користувач.
        if let Some(person) = row.person() {
            if person.name.is_some() {
                contents.suggestions = collection.person_suggestions(person.id)?;
            } else {
                contents.names = collection.name_suggestions(person.id)?;
            }
        }
        Ok(contents)
    }
}

#[derive(Debug)]
pub(super) struct Details {
    root: gtk::Box,
    nothing: gtk::Label,
    several: gtk::Box,
    count: gtk::Label,
    one: gtk::Box,
    picture: Picture,
    avatar: Avatar,
    /// Назва замість поля імені: в облич, які нічиї, його немає.
    heading: gtk::Label,
    pub(super) name: NameField,
    info: gtk::Label,
    buttons: gtk::Box,
    hide: [gtk::Button; 2],
    remove_name: gtk::Button,
    pub(super) choice: Choice,
    faces_label: gtk::Label,
    hint: gtk::Label,
    pub(super) faces: Rc<Avatars<FaceRow>>,
    pub(super) suggestions: Rc<Avatars<SuggestionRow>>,
    /// Хто вибраний.
    selected: RefCell<Option<PersonRow>>,
    /// Чиї обличчя в списку: доки читаються інші, там лишаються попередні.
    pub(super) owner: Cell<Option<Owner>>,
}

/// Кнопка, що робить дію вікна.
fn action_button(text: &str, action: &str) -> gtk::Button {
    let button = button(text);
    button.set_action_name(Some(&format!("people.{action}")));
    button
}

impl Details {
    pub(super) fn new(pictures: &Rc<Pictures>) -> Self {
        let picture = Picture::avatar(SIZE_AVATAR);
        let tiles = Tiles {
            size: FACE_TILE,
            padding: 0,
        };
        let details = Self {
            root: stack(gtk::Orientation::Vertical, &["pad-4", "gap-3"]),
            nothing: message("Select a person to see their faces", &["muted"]),
            several: stack(gtk::Orientation::Vertical, &["gap-3"]),
            count: label("", &["text-heading"]),
            one: stack(gtk::Orientation::Vertical, &["gap-3"]),
            avatar: Avatar::new(&picture),
            picture,
            heading: label("", &["text-heading"]),
            name: NameField::new("Add a name"),
            info: label("", &["text-small", "muted"]),
            buttons: stack(gtk::Orientation::Horizontal, &["gap-2"]),
            hide: ["Hide", "Hide"].map(|text| action_button(text, "toggle-hidden")),
            remove_name: action_button("Remove name", "remove-name"),
            choice: Choice::new(&["Faces", "Suggestions"]),
            faces_label: label("", &["text-strong"]),
            hint: message("", &["text-caption", "muted"]),
            faces: Avatars::grid(&["faces", "tiles"], tiles, pictures),
            suggestions: Avatars::list(&["avatar-rows"], pictures),
            selected: RefCell::default(),
            owner: Cell::new(None),
        };
        details.lay_out();
        details
    }

    fn lay_out(&self) {
        self.root.set_width_request(MIN_WIDTH);
        self.root.append(&self.nothing);

        self.several.append(&self.count);
        let actions = stack(gtk::Orientation::Horizontal, &["gap-2"]);
        let merge = action_button("Merge", "merge");
        merge.set_tooltip_text(Some(
            "They are one person (you can also drag a person onto another)",
        ));
        actions.append(&merge);
        actions.append(&self.hide[0]);
        self.several.append(&actions);
        self.root.append(&self.several);

        let texts = stack(gtk::Orientation::Vertical, &["gap-2"]);
        texts.set_hexpand(true);
        texts.set_valign(gtk::Align::Center);
        texts.append(&self.heading);
        self.name
            .set_tooltip_text(Some("Name (F2). Enter to save, Esc to cancel"));
        texts.append(&self.name);
        texts.append(&self.info);
        let top = stack(gtk::Orientation::Horizontal, &["gap-4"]);
        top.append(&self.picture);
        top.append(&texts);
        self.one.append(&top);

        let show_photos = action_button("Show photos", "show-photos");
        show_photos.set_tooltip_text(Some(
            "Show their photos and videos in the main window (Enter)",
        ));
        self.buttons.append(&show_photos);
        self.buttons.append(&self.hide[1]);
        self.buttons.append(&self.remove_name);
        self.one.append(&self.buttons);
        self.one.append(&self.choice);
        self.one.append(&self.faces_label);
        self.one.append(&self.hint);
        self.one.append(self.faces.widget());
        self.one.append(self.suggestions.widget());
        self.one.set_vexpand(true);
        self.root.append(&self.one);
    }

    pub(super) fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Вибрана людина, якщо вона одна.
    pub(super) fn person(&self) -> Option<Person> {
        self.selected.borrow().as_ref()?.person().cloned()
    }

    /// Показує, кого виділено; обличчя й пропозиції — [`Details::show_contents`].
    pub(super) fn show_selected(&self, selected: &[PersonRow], pictures: &Pictures) {
        self.nothing.set_visible(selected.is_empty());
        self.several.set_visible(selected.len() > 1);
        self.count.set_label(&format!(
            "{} people selected",
            grouped(selected.len() as u64)
        ));
        let mut people = selected.iter().filter_map(PersonRow::person);
        let hide = if people.all(|person| person.is_hidden) {
            "Unhide"
        } else {
            "Hide"
        };
        for button in &self.hide {
            button.set_label(hide);
        }
        self.one.set_visible(selected.len() == 1);
        if let [row] = selected {
            self.show_one(row, pictures);
        } else {
            self.selected.take();
        }
    }

    fn show_one(&self, row: &PersonRow, pictures: &Pictures) {
        let previous = self.selected.replace(Some(row.clone()));
        self.avatar.show(row.face(), pictures);
        // Набране й ще не збережене лишається, хай би що читалося у фоні.
        let is_same = previous.is_some_and(|previous| previous.key() == row.key());
        if !is_same || !self.name.is_edited() {
            self.name.set_name(row.name().unwrap_or_default());
        }
        let is_person = row.person().is_some();
        self.heading.set_label(row.title());
        self.heading.set_visible(!is_person);
        self.name.set_visible(is_person);
        self.info.set_label(&row.details());
        self.buttons.set_visible(is_person);
        self.remove_name.set_visible(row.name().is_some());
        self.choice.set_visible(is_person);
        self.faces_label.set_visible(!is_person);
        if !is_person {
            self.choice.set_selected(FACES);
        }
        self.show_tab();
    }

    pub(super) fn is_on_suggestions(&self) -> bool {
        self.choice.selected() == SUGGESTIONS
    }

    pub(super) fn show_faces_tab(&self) {
        self.choice.set_selected(FACES);
    }

    /// Показує вибрану вкладку й підказку до неї.
    pub(super) fn show_tab(&self) {
        let is_on_suggestions = self.is_on_suggestions();
        self.faces.widget().set_visible(!is_on_suggestions);
        self.suggestions.widget().set_visible(is_on_suggestions);
        let hint = match self.person() {
            Some(person) if is_on_suggestions => self.question(&person),
            Some(_) => "Least similar first. Right-click to remove a face or move it to someone \
                        else, or drag it onto a person."
                .to_owned(),
            None => "Recently removed first. Right-click to say who it is, or drag it onto a \
                     person."
                .to_owned(),
        };
        self.hint.set_label(&hint);
    }

    fn question(&self, person: &Person) -> String {
        match (&person.name, self.suggestions.len()) {
            (Some(name), 0) => format!("No suggestions for {name}."),
            (Some(name), _) => format!("Is this also {name}?"),
            (None, 0) => "No one with a name looks like this group.".to_owned(),
            (None, _) => "Who is this?".to_owned(),
        }
    }

    /// Обличчя, які зараз показано, якщо вони його.
    pub(super) fn faces_of(&self, owner: Owner) -> Vec<i64> {
        if self.owner.get() != Some(owner) {
            return Vec::new();
        }
        self.faces.keys().collect()
    }

    /// Показує прочитане; `people` — усі люди.
    pub(super) fn show_contents(&self, owner: Owner, contents: Contents, people: &[PersonRow]) {
        if self.owner.replace(Some(owner)) != Some(owner) {
            // Чиїсь інші: виділення й прокрутка попередніх їм ні до чого.
            self.faces.set(Vec::new());
            self.suggestions.set(Vec::new());
        }
        let faces = contents.suggestions.into_iter().map(Suggested::Face);
        let names = contents.names.iter().filter_map(|suggestion| {
            let owner = Owner::Person(suggestion.person);
            let person = people.iter().find(|row| row.key() == owner)?.person()?;
            Some(Suggested::Person {
                person: person.clone(),
                similarity: suggestion.similarity,
            })
        });
        let suggestions = faces.chain(names).map(|suggested| SuggestionRow {
            suggested,
            root: Arc::clone(&contents.root),
        });
        self.suggestions.set(suggestions.collect());
        self.faces.set(contents.faces);
        self.show_counts();
        self.show_tab();
    }

    /// Вибрано не один рядок: облич не видно.
    pub(super) fn clear(&self) {
        self.owner.set(None);
        self.faces.set(Vec::new());
        self.suggestions.set(Vec::new());
        self.show_counts();
    }

    fn show_counts(&self) {
        let faces = format!("Faces · {}", grouped(self.faces.len().into()));
        self.faces_label.set_label(&faces);
        let suggestions = format!("Suggestions · {}", grouped(self.suggestions.len().into()));
        for (button, text) in self.choice.buttons().iter().zip([faces, suggestions]) {
            button.set_label(&text);
        }
    }

    /// Де лежать фото виділених облич чи пропозиції, яка на екрані: в одного — його шлях, у
    /// кількох з однієї теки — вона.
    pub(super) fn selected_place(&self) -> Option<String> {
        if self.is_on_suggestions() {
            return match self.suggestions.only_selected()?.suggested {
                Suggested::Face(suggestion) => Some(suggestion.photo),
                Suggested::Person { .. } => None,
            };
        }
        let first = *self.faces.selected_positions().first()?;
        let photo = self.faces.at(first)?.face.photo;
        if self.faces.selected_count() == 1 {
            return Some(photo);
        }
        let directory = path::parent(&photo);
        self.faces
            .is_every_selected(|row| path::parent(&row.face.photo) == directory)
            .then(|| directory.to_owned())
    }

    /// Людина, чиї обличчя в списку.
    pub(super) fn owner_person(&self) -> Option<i64> {
        match self.owner.get()? {
            Owner::Person(person) => Some(person),
            Owner::Nobody => None,
        }
    }
}

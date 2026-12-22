//! Рядки вікон про людей: що в них написано й у яких віджетах.

use std::sync::Arc;

use cv_collection::people::{Person, PersonFace, PersonSuggestion, PhotoFace, Ungrouped};
use cv_core::path;
use gtk::pango::EllipsizeMode;
use gtk::prelude::*;

use super::avatars::{Row, RowCell};
use crate::files::search::UNNAMED;
use crate::text::counted;
use crate::tokens::{BORDER_2, SIZE_AVATAR_SM};
use crate::widgets::entry::{PersonTile, set_hidden_item};
use crate::widgets::{Glyph, Picture, Size, icon, icon_button, line, set_class, show_text, stack};
use crate::window::status::shown_path;

/// Сторона обличчя в сітці облич людини.
const FACE: i32 = 64;
/// Те саме разом із кільцем.
pub(super) const FACE_TILE: i32 = FACE + 2 * BORDER_2;

/// Чиї це обличчя.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Owner {
    Person(i64),
    Nobody,
}

/// Плитка в «People».
#[derive(Debug, Clone, PartialEq)]
pub(super) enum PersonRow {
    Person(Person),
    /// Усі обличчя, які нічиї.
    Nobody(Ungrouped),
}

impl PersonRow {
    pub(super) fn person(&self) -> Option<&Person> {
        match self {
            Self::Person(person) => Some(person),
            Self::Nobody(_) => None,
        }
    }

    pub(super) fn into_person(self) -> Option<Person> {
        match self {
            Self::Person(person) => Some(person),
            Self::Nobody(_) => None,
        }
    }

    /// Справжнє ім'я.
    pub(super) fn name(&self) -> Option<&str> {
        self.person()?.name.as_deref()
    }

    /// Ім'я або те, що стоїть замість нього.
    pub(super) fn title(&self) -> &str {
        self.person().map_or("Not in any group", display_name)
    }

    fn photos(&self) -> String {
        match self {
            Self::Person(person) => photos(person.photos),
            Self::Nobody(ungrouped) => photos(ungrouped.photos),
        }
    }

    /// «12 photos · 3 suggestions».
    pub(super) fn details(&self) -> String {
        let suggestions = self.person().map_or(0, |person| person.suggestions);
        match suggestions {
            0 => self.photos(),
            count => format!(
                "{} · {}",
                self.photos(),
                counted(count as u64, "suggestion")
            ),
        }
    }
}

/// Ім'я або те, що стоїть замість нього.
pub(super) fn display_name(person: &Person) -> &str {
    person.name.as_deref().unwrap_or(UNNAMED)
}

fn photos(count: usize) -> String {
    counted(count as u64, "photo")
}

fn similarity(of: f32) -> String {
    format!("{of:.2}")
}

impl Row for PersonRow {
    type Key = Owner;
    type Cell = PersonTile;

    fn key(&self) -> Owner {
        self.person()
            .map_or(Owner::Nobody, |person| Owner::Person(person.id))
    }

    fn face(&self) -> i64 {
        match self {
            Self::Person(person) => person.cover,
            Self::Nobody(ungrouped) => ungrouped.cover,
        }
    }

    fn show(&self, cell: &PersonTile) {
        cell.set_person(self.name(), self.title(), &self.photos());
        cell.set_tooltip_text(Some(&format!("{}\n{}", self.title(), self.details())));
        let is_hidden = self.person().is_some_and(|person| person.is_hidden);
        set_hidden_item(cell, is_hidden);
    }
}

impl RowCell for PersonTile {
    fn widget(&self) -> &gtk::Widget {
        self.upcast_ref()
    }

    fn avatar(&self) -> &Picture {
        PersonTile::avatar(self)
    }
}

/// Обличчя людини.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct FaceRow {
    pub(super) face: PersonFace,
    pub(super) is_cover: bool,
    /// Корінь колекції: шлях у підказці — від нього.
    pub(super) root: Arc<str>,
}

impl Row for FaceRow {
    type Key = i64;
    type Cell = FaceCell;

    fn key(&self) -> i64 {
        self.face.face
    }

    fn face(&self) -> i64 {
        self.face.face
    }

    fn show(&self, cell: &FaceCell) {
        cell.cover.set_visible(self.is_cover);
        let mut tip = format!(
            "{}\nSimilarity to the person: {}",
            shown_path(&self.root, &self.face.photo),
            similarity(self.face.similarity)
        );
        if self.face.is_confirmed {
            tip.push_str("\nConfirmed");
        }
        if self.is_cover {
            tip.push_str("\nCover");
        }
        cell.root.set_tooltip_text(Some(&tip));
    }
}

/// Обличчя в кільці, а на обкладинці людини — ще й зірка в його куті.
#[derive(Debug)]
pub(super) struct FaceCell {
    root: gtk::Overlay,
    avatar: Picture,
    cover: gtk::Box,
}

impl Default for FaceCell {
    fn default() -> Self {
        let avatar = Picture::avatar(FACE);
        let ring = stack(gtk::Orientation::Vertical, &["ring"]);
        ring.append(&avatar);
        let cover = stack(gtk::Orientation::Vertical, &["cover"]);
        cover.set_halign(gtk::Align::End);
        cover.set_valign(gtk::Align::End);
        let star = Glyph::small(icon::COVER);
        star.set_vexpand(true);
        cover.append(&star);
        let root = gtk::Overlay::builder()
            .css_classes(["face"])
            .halign(gtk::Align::Center)
            .valign(gtk::Align::Center)
            .child(&ring)
            .build();
        root.add_overlay(&cover);
        Self {
            root,
            avatar,
            cover,
        }
    }
}

impl RowCell for FaceCell {
    fn widget(&self) -> &gtk::Widget {
        self.root.upcast_ref()
    }

    fn avatar(&self) -> &Picture {
        &self.avatar
    }
}

/// Кого пропонують додати.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Suggested {
    /// Людині з іменем — обличчя чи групу.
    Face(PersonSuggestion),
    /// Групі — людину з іменем, якою вона може бути.
    Person { person: Person, similarity: f32 },
}

/// Чим пропозиції відрізняються.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum SuggestedKey {
    Face(i64),
    Group(i64),
    Person(i64),
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct SuggestionRow {
    pub(super) suggested: Suggested,
    pub(super) root: Arc<str>,
}

impl Row for SuggestionRow {
    type Key = SuggestedKey;
    type Cell = SuggestionCell;

    fn key(&self) -> SuggestedKey {
        match &self.suggested {
            Suggested::Face(suggestion) => suggestion
                .group
                .map_or(SuggestedKey::Face(suggestion.face), SuggestedKey::Group),
            Suggested::Person { person, .. } => SuggestedKey::Person(person.id),
        }
    }

    fn face(&self) -> i64 {
        match &self.suggested {
            Suggested::Face(suggestion) => suggestion.face,
            Suggested::Person { person, .. } => person.cover,
        }
    }

    fn show(&self, cell: &SuggestionCell) {
        let (label, tip) = match &self.suggested {
            Suggested::Face(suggestion) => {
                let place = shown_path(&self.root, &suggestion.photo);
                let tip = format!("{place}\nSimilarity: {}", similarity(suggestion.similarity));
                match suggestion.group {
                    None => (path::file_name(&suggestion.photo).to_owned(), tip),
                    Some(_) => (
                        format!(
                            "Unnamed group · {}",
                            counted(suggestion.faces as u64, "face")
                        ),
                        format!("{tip}\nDouble-click to see all faces of the group"),
                    ),
                }
            }
            Suggested::Person {
                person,
                similarity: similar,
            } => {
                let name = display_name(person);
                (
                    format!("{name} · {}", photos(person.photos)),
                    format!(
                        "Similarity: {}\nDouble-click to see the faces of {name}",
                        similarity(*similar)
                    ),
                )
            }
        };
        cell.label.set_label(&label);
        cell.root.set_tooltip_text(Some(&tip));
    }
}

/// Аватарка, підпис, «так» і «ні».
#[derive(Debug)]
pub(super) struct SuggestionCell {
    root: gtk::Box,
    avatar: Picture,
    label: gtk::Label,
    pub(super) accept: gtk::Button,
    pub(super) decline: gtk::Button,
}

impl Default for SuggestionCell {
    fn default() -> Self {
        let cell = Self {
            root: stack(gtk::Orientation::Horizontal, &["avatar-row"]),
            avatar: Picture::avatar(SIZE_AVATAR_SM),
            label: line("", EllipsizeMode::End, &["text-small"]),
            accept: icon_button(icon::ACCEPT, Size::Normal, "Yes, add to this person"),
            decline: icon_button(icon::CLOSE, Size::Normal, "No, it is someone else"),
        };
        cell.label.set_hexpand(true);
        cell.root.append(&cell.avatar);
        cell.root.append(&cell.label);
        cell.root.append(&cell.accept);
        cell.root.append(&cell.decline);
        cell
    }
}

impl RowCell for SuggestionCell {
    fn widget(&self) -> &gtk::Widget {
        self.root.upcast_ref()
    }

    fn avatar(&self) -> &Picture {
        &self.avatar
    }
}

/// Ім'я обличчя на фото або те, що стоїть замість нього.
pub(super) fn face_name(face: &PhotoFace) -> &str {
    match &face.person {
        None => "Not recognized",
        Some(person) => person.name.as_deref().unwrap_or(UNNAMED),
    }
}

impl Row for PhotoFace {
    type Key = i64;
    type Cell = PhotoFaceCell;

    fn key(&self) -> i64 {
        self.face
    }

    fn face(&self) -> i64 {
        self.face
    }

    fn show(&self, cell: &PhotoFaceCell) {
        let person = self.person.as_ref();
        cell.name.set_label(face_name(self));
        let is_named = person.is_some_and(|person| person.name.is_some());
        set_class(&cell.name, "unnamed", !is_named);
        let details = match person {
            None => "Not in any group yet",
            Some(person) if person.is_hidden => "Hidden",
            Some(person) if person.name.is_none() => "Unnamed group",
            Some(_) => "",
        };
        show_text(&cell.details, details);
    }
}

/// Аватарка, ім'я з подробицями й кнопка дій.
#[derive(Debug)]
pub(super) struct PhotoFaceCell {
    root: gtk::Box,
    avatar: Picture,
    name: gtk::Label,
    details: gtk::Label,
    pub(super) more: gtk::Button,
}

impl Default for PhotoFaceCell {
    fn default() -> Self {
        let cell = Self {
            root: stack(gtk::Orientation::Horizontal, &["avatar-row"]),
            avatar: Picture::avatar(SIZE_AVATAR_SM),
            name: line("", EllipsizeMode::End, &[]),
            details: line("", EllipsizeMode::End, &["text-caption", "muted"]),
            more: icon_button(icon::MORE, Size::Normal, "What to do with this face"),
        };
        let texts = stack(gtk::Orientation::Vertical, &[]);
        texts.set_hexpand(true);
        texts.set_valign(gtk::Align::Center);
        texts.append(&cell.name);
        texts.append(&cell.details);
        cell.root.append(&cell.avatar);
        cell.root.append(&texts);
        cell.root.append(&cell.more);
        cell
    }
}

impl RowCell for PhotoFaceCell {
    fn widget(&self) -> &gtk::Widget {
        self.root.upcast_ref()
    }

    fn avatar(&self) -> &Picture {
        &self.avatar
    }
}

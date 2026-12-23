//! Елементи списків: файл плиткою і рядком, людина, місце на бічній панелі.
//!
//! Плитки й рядки файлів — для списків на мільйони елементів: їхній розмір не залежить від
//! вмісту, тож прокрутка не тягне за собою нової розкладки.

use cv_core::settings::{IconSize, SortBy};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{glib, pango};

use super::{Glyph, Picture, icon, label, line, set_class, stack, without_hyphens};

/// Напис, розмір якого не залежить від тексту.
fn cell(classes: &[&str]) -> gtk::Inscription {
    gtk::Inscription::builder()
        .attributes(&without_hyphens())
        .css_classes(classes.to_vec())
        .text_overflow(gtk::InscriptionOverflow::EllipsizeEnd)
        .min_chars(0)
        .nat_chars(0)
        .build()
}

/// Ціль перетягування: рамка всередині елемента.
pub fn set_drop_target(entry: &impl IsA<gtk::Widget>, is_target: bool) {
    set_class(entry, "drop-target", is_target);
}

/// Прихований файл чи людина: напівпрозорі.
pub fn set_hidden_item(entry: &impl IsA<gtk::Widget>, is_hidden: bool) {
    set_class(entry, "hidden-item", is_hidden);
}

/// Файл, назву якого правлять: вона схована, бо з-під коротшого поля визирала б.
pub(crate) fn set_renamed_item(entry: &impl IsA<gtk::Widget>, is_renamed: bool) {
    set_class(entry, "renamed", is_renamed);
}

mod imp {
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, pango};

    use super::{IconSize, cell};
    use crate::tokens::SIZE_AVATAR;
    use crate::widgets::Picture;

    #[derive(Debug)]
    pub struct FileTile {
        pub(super) picture: Picture,
        pub(super) name: gtk::Inscription,
    }

    impl Default for FileTile {
        fn default() -> Self {
            Self {
                picture: Picture::thumbnail(IconSize::default()),
                name: cell(&["name"]),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FileTile {
        const NAME: &'static str = "CvFileTile";
        type Type = super::FileTile;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for FileTile {
        fn constructed(&self) {
            self.parent_constructed();
            let tile = self.obj();
            tile.set_orientation(gtk::Orientation::Vertical);
            tile.add_css_class("tile");
            self.name.set_xalign(0.5);
            self.name.set_yalign(0.0);
            self.name.set_wrap_mode(pango::WrapMode::WordChar);
            tile.append(&self.picture);
            tile.append(&self.name);
        }
    }

    impl WidgetImpl for FileTile {}
    impl BoxImpl for FileTile {}

    #[derive(Debug)]
    pub struct FileRow {
        pub(super) picture: Picture,
        pub(super) name: gtk::Inscription,
        pub(super) modified: gtk::Inscription,
        pub(super) kind: gtk::Inscription,
        pub(super) size: gtk::Inscription,
    }

    impl Default for FileRow {
        fn default() -> Self {
            Self {
                picture: Picture::icon(),
                name: cell(&["name"]),
                modified: cell(&["meta", "muted", "modified"]),
                kind: cell(&["meta", "muted", "type"]),
                size: cell(&["meta", "muted", "size"]),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FileRow {
        const NAME: &'static str = "CvFileRow";
        type Type = super::FileRow;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for FileRow {
        fn constructed(&self) {
            self.parent_constructed();
            let row = self.obj();
            row.add_css_class("file-row");
            self.name.set_hexpand(true);
            self.size.set_xalign(1.0);
            row.append(&self.picture);
            for cell in [&self.name, &self.modified, &self.kind, &self.size] {
                row.append(cell);
            }
        }
    }

    impl WidgetImpl for FileRow {}
    impl BoxImpl for FileRow {}

    #[derive(Debug)]
    pub struct PersonTile {
        pub(super) avatar: Picture,
        pub(super) name: gtk::Inscription,
        pub(super) count: gtk::Inscription,
    }

    impl Default for PersonTile {
        fn default() -> Self {
            Self {
                avatar: Picture::avatar(SIZE_AVATAR),
                name: cell(&["name"]),
                count: cell(&["count", "muted"]),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for PersonTile {
        const NAME: &'static str = "CvPersonTile";
        type Type = super::PersonTile;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for PersonTile {
        fn constructed(&self) {
            self.parent_constructed();
            let tile = self.obj();
            tile.set_orientation(gtk::Orientation::Vertical);
            tile.add_css_class("person");
            tile.append(&self.avatar);
            for text in [&self.name, &self.count] {
                text.set_xalign(0.5);
                tile.append(text);
            }
        }
    }

    impl WidgetImpl for PersonTile {}
    impl BoxImpl for PersonTile {}
}

glib::wrapper! {
    /// Файл у вигляді значками: мініатюра й назва до трьох рядків.
    pub struct FileTile(ObjectSubclass<imp::FileTile>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Default for FileTile {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl FileTile {
    /// Місце під мініатюру.
    #[must_use]
    pub fn picture(&self) -> &Picture {
        &self.imp().picture
    }

    /// Дає плитці розмір.
    pub fn set_size(&self, size: IconSize) {
        self.imp().picture.set_thumbnail_size(size);
    }

    /// Місце назви.
    pub(crate) fn name(&self) -> &gtk::Inscription {
        &self.imp().name
    }

    /// Показує назву.
    pub fn set_name(&self, name: &str) {
        self.imp().name.set_text(Some(name));
    }
}

glib::wrapper! {
    /// Файл у вигляді списком: значок, назва, дата, тип і розмір.
    pub struct FileRow(ObjectSubclass<imp::FileRow>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Default for FileRow {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl FileRow {
    /// Місце під значок.
    #[must_use]
    pub fn picture(&self) -> &Picture {
        &self.imp().picture
    }

    /// Місце назви.
    pub(crate) fn name(&self) -> &gtk::Inscription {
        &self.imp().name
    }

    /// Показує назву.
    pub fn set_name(&self, name: &str) {
        self.imp().name.set_text(Some(name));
    }

    /// Показує дату зміни, тип і розмір.
    pub fn set_details(&self, modified: &str, kind: &str, size: &str) {
        let imp = self.imp();
        imp.modified.set_text(Some(modified));
        imp.kind.set_text(Some(kind));
        imp.size.set_text(Some(size));
    }
}

/// Заголовки стовпців списку.
#[derive(Debug)]
pub struct FileHeader {
    root: gtk::Box,
    columns: Vec<(SortBy, gtk::Box, Glyph)>,
}

impl Default for FileHeader {
    fn default() -> Self {
        let root = stack(gtk::Orientation::Horizontal, &["file-header"]);
        root.append(&Picture::icon());
        let columns = [
            (SortBy::Name, "Name", "name"),
            (SortBy::Date, "Modified", "modified"),
            (SortBy::Type, "Type", "type"),
            (SortBy::Size, "Size", "size"),
        ]
        .map(|(sort_by, text, class)| {
            let column = stack(gtk::Orientation::Horizontal, &[class]);
            column.set_hexpand(sort_by == SortBy::Name);
            let arrow = Glyph::small("");
            let title = label(text, &[]);
            if sort_by == SortBy::Size {
                title.set_hexpand(true);
                title.set_halign(gtk::Align::End);
            }
            column.append(&title);
            column.append(&arrow);
            root.append(&column);
            (sort_by, column, arrow)
        })
        .into();
        Self { root, columns }
    }
}

impl FileHeader {
    /// Сам віджет.
    #[must_use]
    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Виділяє стовпець, за яким упорядковано список.
    pub fn set_sorting(&self, sorted_by: SortBy, reversed: bool) {
        for (column_sort, column, arrow) in &self.columns {
            let is_sorted = *column_sort == sorted_by;
            set_class(column, "sorted", is_sorted);
            arrow.set_visible(is_sorted);
            arrow.set_text(if reversed {
                icon::DESCENDING
            } else {
                icon::ASCENDING
            });
        }
    }
}

glib::wrapper! {
    /// Плитка людини або групи облич без імені.
    pub struct PersonTile(ObjectSubclass<imp::PersonTile>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Default for PersonTile {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl PersonTile {
    /// Місце під обличчя.
    #[must_use]
    pub fn avatar(&self) -> &Picture {
        &self.imp().avatar
    }

    /// Ім'я (без нього — `unnamed` курсивом) і скільки фото.
    pub fn set_person(&self, name: Option<&str>, unnamed: &str, count: &str) {
        let imp = self.imp();
        imp.name.set_text(Some(name.unwrap_or(unnamed)));
        set_class(&imp.name, "unnamed", name.is_none());
        imp.count.set_text(Some(count));
    }
}

/// Місце на бічній панелі.
#[derive(Debug)]
pub struct Place {
    root: gtk::Box,
    picture: Picture,
    name: gtk::Label,
}

impl Default for Place {
    fn default() -> Self {
        let place = Self {
            root: stack(gtk::Orientation::Horizontal, &["place"]),
            picture: Picture::icon(),
            name: line("", pango::EllipsizeMode::End, &[]),
        };
        place.name.set_hexpand(true);
        place.root.append(&place.picture);
        place.root.append(&place.name);
        place
    }
}

impl Place {
    /// Сам віджет.
    #[must_use]
    pub fn widget(&self) -> &gtk::Box {
        &self.root
    }

    /// Місце під значок.
    #[must_use]
    pub fn picture(&self) -> &Picture {
        &self.picture
    }

    /// Показує назву, а повний шлях — у підказці.
    pub fn set_place(&self, name: &str, path: &str) {
        self.name.set_label(name);
        self.root.set_tooltip_text(Some(path));
    }
}

/// Заголовок групи місць.
#[must_use]
pub fn place_heading(text: &str) -> gtk::Label {
    label(text, &["heading"])
}

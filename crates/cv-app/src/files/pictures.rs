//! Мініатюри, значки й дані файлів для рядків, які показуються.
//!
//! Усе, що треба прочитати з диска, робиться у власних потоках і починається з рядків
//! посередині екрана; рядок, який прокрутили, просто більше не чекає.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fs;
use std::io;
use std::num::NonZero;
use std::sync::Arc;
use std::thread;

use cv_collection::error::Error;
use cv_collection::host::Host;
use cv_collection::thumbnails::{Files, Queue, Request, Source};
use cv_media::kind::MediaKind;
use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use super::{Details, Entry};

/// Значки програми: у темі системи тека й невідомий файл виглядали б чужими.
pub(crate) const FOLDER: &str = "cv-folder";
pub(crate) const FILE: &str = "cv-file";
/// Диск на бічній панелі.
pub const DRIVE: &str = "cv-drive";

/// Що дізналися про файл із диска.
#[derive(Debug, Clone)]
pub(super) struct Facts {
    pub(super) details: Details,
    /// Тип вмісту; питається лише тоді, коли з назви він незрозумілий.
    content_type: Option<String>,
}

struct Disk;

impl Source for Disk {
    type Thumbnail = Facts;

    fn make(&self, path: &str) -> Option<Facts> {
        let details = Details::read(path);
        let name = cv_core::path::file_name(path);
        let (guess, is_uncertain) = gio::content_type_guess(Some(name), None::<&[u8]>);
        let content_type = is_uncertain.then(|| content_type(path).unwrap_or(guess).into());
        Some(Facts {
            details,
            content_type,
        })
    }

    fn will_be_stored(&self, _: &str) -> bool {
        false
    }
}

/// Обличчя людей: аватарки з відкритої колекції за id обличчя.
struct Faces(Arc<Host>);

impl Faces {
    fn read(&self, face: i64) -> Result<Option<Vec<u8>>, Error> {
        let collection = self.0.collection().ok_or(Error::Closed)?;
        let avatar = collection.ensure_avatar(face)?;
        Ok(avatar.map(fs::read).transpose()?)
    }
}

impl Source for Faces {
    type Thumbnail = gdk::Texture;

    fn make(&self, face: &str) -> Option<gdk::Texture> {
        match self.read(face.parse().ok()?) {
            Ok(avatar) => decode(avatar?),
            Err(Error::Closed) => None,
            Err(error) => {
                log::warn!("Failed to load the avatar of face {face}: {error}");
                None
            }
        }
    }

    fn will_be_stored(&self, _: &str) -> bool {
        false
    }
}

/// Тип файла за його вмістом.
fn content_type(path: &str) -> Option<glib::GString> {
    gio::File::for_path(path)
        .query_info(
            gio::FILE_ATTRIBUTE_STANDARD_CONTENT_TYPE,
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .ok()?
        .content_type()
}

/// Розкодовує файл зображення; довге, тож не для головного потоку.
pub(crate) fn decode(image: Vec<u8>) -> Option<gdk::Texture> {
    gdk::Texture::from_bytes(&glib::Bytes::from_owned(image))
        .inspect_err(|error| log::warn!("Failed to decode an image: {error}"))
        .ok()
}

/// Перетворює файл мініатюри на зображення.
type Decode = fn(Vec<u8>) -> Option<gdk::Texture>;

/// Звідки списки файлів беруть зображення.
#[derive(Debug)]
pub struct Pictures {
    disk: Queue<Disk>,
    thumbnails: Queue<Files<Decode>>,
    faces: Queue<Faces>,
    /// Значки за типом вмісту й розміром.
    icons: RefCell<HashMap<(String, i32), gdk::Paintable>>,
}

impl Pictures {
    /// Мініатюри файлів відкритої в `host` колекції й обличчя беруться з неї.
    ///
    /// # Errors
    ///
    /// Система не дала створити потік.
    pub fn new(host: Arc<Host>) -> io::Result<Self> {
        let threads = thread::available_parallelism().unwrap_or(NonZero::<usize>::MIN);
        Ok(Self {
            disk: Queue::new(Disk, NonZero::<usize>::MIN)?,
            faces: Queue::new(Faces(Arc::clone(&host)), threads)?,
            thumbnails: Queue::new(Files::new(host, decode as Decode), threads)?,
            icons: RefCell::default(),
        })
    }

    /// Каже, рядок із яким номером тепер посередині екрана.
    pub(super) fn look_at(&self, centre: u32) {
        self.disk.look_at(centre);
        self.thumbnails.look_at(centre);
    }

    /// Замовляє дані файла з диска.
    pub(super) fn facts(&self, entry: &Entry, position: u32) -> Request<Facts> {
        self.disk.request(&entry.path(), position)
    }

    /// Замовляє мініатюру файла; `None` — її в нього немає.
    pub(crate) fn thumbnail(&self, entry: &Entry, position: u32) -> Request<gdk::Texture> {
        self.thumbnails.request(&entry.path(), position)
    }

    /// Замовляє аватарку обличчя; `None` — її не буде.
    pub(crate) fn avatar(&self, face: i64) -> Request<gdk::Texture> {
        // Черги за місцем на екрані немає: замовляють лише показані обличчя.
        self.faces.request(&face.to_string(), 0)
    }

    /// Чи буває в такого файла мініатюра.
    pub(crate) fn has_thumbnail(entry: &Entry) -> bool {
        !entry.is_directory() && MediaKind::of(entry.name()).is_some()
    }

    /// Значок файла, доки про нього відома лише назва.
    pub(crate) fn icon(&self, entry: &Entry, size: i32) -> gdk::Paintable {
        if entry.is_directory() {
            return self.named(FOLDER, size);
        }
        let (content_type, is_uncertain) =
            gio::content_type_guess(Some(entry.name()), None::<&[u8]>);
        if is_uncertain {
            self.named(FILE, size)
        } else {
            self.for_content(&content_type, size)
        }
    }

    /// Значок, який уточнили дані з диска.
    pub(super) fn icon_from(&self, facts: &Facts, size: i32) -> Option<gdk::Paintable> {
        let content_type = facts.content_type.as_ref()?;
        Some(self.for_content(content_type, size))
    }

    fn for_content(&self, content_type: &str, size: i32) -> gdk::Paintable {
        self.cached(content_type, size, |theme| {
            let icon = gio::content_type_get_icon(content_type);
            theme.has_gicon(&icon).then(|| lookup(theme, &icon, size))
        })
        .unwrap_or_else(|| self.named(FILE, size))
    }

    /// Значок із самої програми.
    pub fn named(&self, name: &str, size: i32) -> gdk::Paintable {
        self.cached(name, size, |theme| {
            Some(lookup(theme, &gio::ThemedIcon::new(name), size))
        })
        .unwrap_or_else(|| gdk::Paintable::new_empty(size, size))
    }

    fn cached(
        &self,
        key: &str,
        size: i32,
        find: impl FnOnce(&gtk::IconTheme) -> Option<gtk::IconPaintable>,
    ) -> Option<gdk::Paintable> {
        let key = (key.to_owned(), size);
        if let Some(icon) = self.icons.borrow().get(&key) {
            return Some(icon.clone());
        }
        let theme = gtk::IconTheme::for_display(&gdk::Display::default()?);
        let icon: gdk::Paintable = find(&theme)?.upcast();
        self.icons.borrow_mut().insert(key, icon.clone());
        Some(icon)
    }
}

/// Значок удвічі більший за своє місце лишається чітким і на екрані з масштабом 200 %.
fn lookup(theme: &gtk::IconTheme, icon: &impl IsA<gio::Icon>, size: i32) -> gtk::IconPaintable {
    theme.lookup_by_gicon(
        icon,
        size,
        2,
        gtk::TextDirection::None,
        gtk::IconLookupFlags::empty(),
    )
}

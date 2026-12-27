//! Файли на екрані: читання теки, порядок, модель списку й сам список.

pub mod entry;
pub mod listing;
pub mod model;
pub mod pictures;
pub mod rename;
pub mod search;
pub mod siblings;
pub mod tiles;
pub mod type_ahead;
pub mod view;
pub mod walk;
pub mod zoom;

pub use entry::{Details, Entry};
pub use model::{FileItem, FileModel};
pub use pictures::Pictures;
pub use view::FileView;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};

/// Файли для буфера обміну чи перетягування.
pub(crate) fn file_list(entries: &[Entry]) -> gdk::FileList {
    let files: Vec<_> = entries
        .iter()
        .map(|entry| gio::File::for_path(entry.path()))
        .collect();
    gdk::FileList::from_array(&files)
}

/// Чи є серед запропонованого файли.
pub(crate) fn has_files(formats: &gdk::ContentFormats) -> bool {
    formats.contains_type(gdk::FileList::static_type())
        || formats.contain_mime_type("text/uri-list")
}

/// Чи є серед запропонованого зображення.
pub(crate) fn has_image(formats: &gdk::ContentFormats) -> bool {
    formats.contains_type(gdk::Texture::static_type())
        || formats
            .mime_types()
            .iter()
            .any(|mime| mime.starts_with("image/"))
}

/// Шляхи прочитаних файлів; лише тих, які є на цьому комп'ютері.
pub(crate) fn paths_in(files: Result<glib::Value, glib::Error>) -> Vec<String> {
    let files = files
        .ok()
        .and_then(|files| files.get::<gdk::FileList>().ok());
    files
        .map_or_default(|files| files.files())
        .iter()
        .filter_map(gio::prelude::FileExt::path)
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
}

/// Файли з буфера обміну; якщо їх там немає — нічого.
pub(crate) async fn copied_files(clipboard: &gdk::Clipboard) -> Vec<String> {
    let files = clipboard
        .read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)
        .await;
    paths_in(files)
}

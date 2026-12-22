//! Файли на екрані: читання теки, порядок, модель списку й сам список.

pub mod entry;
pub mod listing;
pub mod model;
pub mod pictures;
pub mod search;
pub mod tiles;
pub mod type_ahead;
pub mod view;
pub mod walk;

pub use entry::{Details, Entry};
pub use model::{FileItem, FileModel};
pub use pictures::Pictures;
pub use view::{FileView, Look};

use gtk::{gdk, gio};

/// Файли для буфера обміну чи перетягування.
pub(crate) fn file_list(entries: &[Entry]) -> gdk::FileList {
    let files: Vec<_> = entries
        .iter()
        .map(|entry| gio::File::for_path(entry.path()))
        .collect();
    gdk::FileList::from_array(&files)
}

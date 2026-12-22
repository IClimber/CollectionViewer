//! Буфер обміну: файли, зображення й текст.

use cv_core::path;
use cv_fileops::operation::{FileOperation, save_new_file};
use cv_fileops::transfer::{Conflict, Transfer};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib};

use super::MainWindow;
use crate::dialogs;
use crate::files::file_list;

/// Так файлові менеджери GNOME й Cinnamon кажуть, чи файли вирізано, чи скопійовано: у першому
/// рядку `cut` або `copy`, далі — адреси файлів.
const COPIED_FILES: &str = "x-special/gnome-copied-files";

/// Що лежить у буфері обміну.
enum Content {
    Files { paths: Vec<String>, is_cut: bool },
    Image(gdk::Texture),
    Text(String),
}

/// Чи є серед запропонованого файли.
fn has_files(formats: &gdk::ContentFormats) -> bool {
    formats.contains_type(gdk::FileList::static_type())
        || formats.contain_mime_type("text/uri-list")
}

/// Чи є серед запропонованого зображення.
pub(super) fn has_image(formats: &gdk::ContentFormats) -> bool {
    formats.contains_type(gdk::Texture::static_type())
        || formats
            .mime_types()
            .iter()
            .any(|mime| mime.starts_with("image/"))
}

/// Шляхи прочитаних файлів; лише тих, які є на цьому комп'ютері.
pub(super) fn paths_in(files: Result<glib::Value, glib::Error>) -> Vec<String> {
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

impl MainWindow {
    /// Кладе виділені файли в буфер обміну.
    pub(super) fn copy_selected(&self, is_cut: bool) {
        let entries = self.shown_files().selected_entries();
        if entries.is_empty() {
            return;
        }
        let files = file_list(&entries);
        let mut marked = if is_cut { "cut" } else { "copy" }.to_owned();
        for file in files.files() {
            marked.push('\n');
            marked.push_str(&file.uri());
        }
        let content = gdk::ContentProvider::new_union(&[
            gdk::ContentProvider::for_value(&files.to_value()),
            gdk::ContentProvider::for_bytes(COPIED_FILES, &glib::Bytes::from_owned(marked)),
        ]);
        if let Err(error) = self.clipboard().set_content(Some(&content)) {
            log::error!("Failed to put the files on the clipboard: {error}");
        }
    }

    /// Кладе в буфер обміну шлях виділеного або самої теки.
    pub(super) fn copy_path(&self) {
        self.clipboard().set_text(&self.main_path());
    }

    async fn clipboard_content(&self) -> Option<Content> {
        let clipboard = self.clipboard();
        let formats = clipboard.formats();
        if has_files(&formats) {
            let files = clipboard
                .read_value_future(gdk::FileList::static_type(), glib::Priority::DEFAULT)
                .await;
            let paths = paths_in(files);
            if !paths.is_empty() {
                let is_cut = self.is_clipboard_cut().await;
                return Some(Content::Files { paths, is_cut });
            }
        }
        if has_image(&formats) {
            let texture = clipboard.read_texture_future().await.ok().flatten();
            return texture.map(Content::Image);
        }
        let text = clipboard.read_text_future().await.ok().flatten()?;
        (!text.is_empty()).then(|| Content::Text(text.into()))
    }

    async fn is_clipboard_cut(&self) -> bool {
        let clipboard = self.clipboard();
        if !clipboard.formats().contain_mime_type(COPIED_FILES) {
            return false;
        }
        let Ok((stream, _)) = clipboard
            .read_future(&[COPIED_FILES], glib::Priority::DEFAULT)
            .await
        else {
            return false;
        };
        let start = stream
            .read_bytes_future("cut".len(), glib::Priority::DEFAULT)
            .await;
        start.is_ok_and(|start| start.as_ref() == b"cut")
    }

    /// Стежить, чи є в буфері файли, посилання на які можна вставити.
    pub(super) fn watch_clipboard(&self) {
        self.clipboard().connect_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                let changes = &window.imp().clipboard_changes;
                changes.set(changes.get().wrapping_add(1));
                window.spawn(async |window| window.check_clipboard().await);
            }
        ));
        self.spawn(async |window| window.check_clipboard().await);
    }

    async fn check_clipboard(&self) {
        let can_link = has_files(&self.clipboard().formats()) && !self.is_clipboard_cut().await;
        self.imp().can_paste_link.set(can_link);
        self.update_commands();
    }

    pub(super) fn can_paste_link(&self) -> bool {
        self.imp().can_paste_link.get()
    }

    /// Вставляє в теку те, що в буфері: файли, зображення чи текст.
    pub(super) async fn paste(&self) {
        let directory = self.directory();
        let changes = self.imp().clipboard_changes.get();
        match self.clipboard_content().await {
            Some(Content::Files { paths, is_cut }) => {
                let transfer = Transfer {
                    sources: paths,
                    directory,
                    moves: is_cut,
                };
                // Вирізане вставляється один раз: на старому місці його вже немає. Та за цей час
                // могли скопіювати вже щось інше.
                if self.transfer(transfer, "Pasting...").await
                    && is_cut
                    && self.imp().clipboard_changes.get() == changes
                    && let Err(error) = self.clipboard().set_content(None::<&gdk::ContentProvider>)
                {
                    log::warn!("Failed to clear the clipboard: {error}");
                }
            }
            Some(Content::Image(image)) => {
                self.save_image(directory, image, "Pasting...").await;
            }
            Some(Content::Text(text)) => {
                let name = format!("{}.txt", self.settings().new_text_file_name);
                self.save("Pasting...", directory, name, move || text.into_bytes())
                    .await;
            }
            None => self.show_error("Clipboard is empty.").await,
        }
    }

    pub(super) async fn save_image(&self, directory: String, image: gdk::Texture, title: &str) {
        let name = format!("{}.png", self.settings().new_image_name);
        self.save(title, directory, name, move || {
            image.save_to_png_bytes().to_vec()
        })
        .await;
    }

    /// Зберігає дані новим файлом у теці.
    async fn save(
        &self,
        title: &str,
        directory: String,
        name: String,
        data: impl FnOnce() -> Vec<u8> + Send + 'static,
    ) {
        self.change_files(title, move |job| {
            let data = data();
            let saved =
                job.with_context(|context| save_new_file(&directory, &name, &data, context));
            saved.err().into_iter().collect()
        })
        .await;
    }

    pub(super) async fn paste_as_link(&self) {
        let Some(Content::Files {
            paths,
            is_cut: false,
        }) = self.clipboard_content().await
        else {
            return;
        };
        let directory = self.directory();
        self.perform("Pasting links...", move || {
            Ok(FileOperation::link(paths, &directory))
        })
        .await;
    }

    /// Копіює чи переносить файли в теку, спершу питаючи, що робити з однойменними. Каже, чи
    /// все вдалося.
    pub(super) async fn transfer(&self, transfer: Transfer, title: &str) -> bool {
        let conflicts = gio::spawn_blocking({
            let transfer = transfer.clone();
            move || transfer.conflicts()
        })
        .await;
        let conflicts = match conflicts {
            Ok(Ok(conflicts)) => conflicts,
            Ok(Err(error)) => {
                self.show_error(&error.to_string()).await;
                return false;
            }
            Err(_) => return false,
        };
        // Без однойменних вибір не потрібен; «обидва» — якщо назва зайнялася тим часом.
        let mut resolution = Conflict::KeepBoth;
        if !conflicts.is_empty() {
            let place = path::file_name(&transfer.directory);
            match dialogs::conflict(self.upcast_ref(), place, &conflicts).await {
                Some(chosen) => resolution = chosen,
                None => return false,
            }
        }
        let is_done = self
            .change_files(title, move |job| {
                match transfer.plan(resolution, &job.cancel) {
                    Ok(operation) => job.perform(operation),
                    Err(error) => vec![error],
                }
            })
            .await;
        if resolution == Conflict::Replace {
            // Новий файл міг бути таким самим за розміром і часом, а мініатюра в нього інша.
            self.layout().files.refresh();
        }
        is_done
    }
}

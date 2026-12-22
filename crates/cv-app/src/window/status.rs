//! Рядок стану: скільки файлів, що виділено, де лежить знайдене.

use std::collections::HashSet;
use std::sync::Arc;

use cv_core::cancel::Cancel;
use cv_core::path;
use cv_core::settings::DisplayMode;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use super::MainWindow;
use crate::files::entry::common_directory;
use crate::files::{Entry, FileModel, model};
use crate::text::counted;

impl MainWindow {
    pub(super) fn connect_status(&self) {
        self.watch_model(&self.imp().folder);
        self.layout()
            .status
            .view()
            .connect_selected_notify(glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |view| {
                    let mode = DisplayMode::ALL.get(view.selected() as usize);
                    let mode = mode.copied().unwrap_or_default();
                    // Перемикач міг змінитися услід за налаштуванням.
                    if window.settings().display_mode == mode {
                        return;
                    }
                    window.change_settings(|settings| settings.display_mode = mode);
                    window.layout().files.set_mode(mode);
                }
            ));
    }

    /// Стежить за файлами й виділенням у цьому списку, доки він на екрані.
    pub(super) fn watch_model(&self, model: &FileModel) {
        model.connect_items_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |model, _, removed, _| {
                // Додані рядки не виділено.
                window.plan_status(model, removed > 0);
            }
        ));
        model.connect_selection_changed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |model, _, _| window.plan_status(model, true)
        ));
    }

    /// Одне оновлення на всі зміни, що стануться до нього.
    fn plan_status(&self, model: &FileModel, is_selection_changed: bool) {
        let imp = self.imp();
        if self.shown_files() != *model {
            return;
        }
        if is_selection_changed {
            imp.is_selection_due.set(true);
        }
        if imp.is_status_due.replace(true) {
            return;
        }
        glib::idle_add_local_once(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move || {
                window.imp().is_status_due.set(false);
                window.show_count();
                if window.imp().is_selection_due.get() {
                    window.show_selection();
                    window.update_commands();
                }
            }
        ));
    }

    pub(super) fn update_status(&self) {
        self.show_count();
        self.show_selection();
    }

    fn show_count(&self) {
        let count = counted(u64::from(self.shown_files().n_items()), "item");
        self.layout().status.set_items(&count);
    }

    /// Скільки виділено й скільки воно займає.
    fn show_selection(&self) {
        self.imp().is_selection_due.set(false);
        let files = self.shown_files();
        let status = &self.layout().status;
        if let Some(cancel) = self.imp().measuring.take() {
            cancel.cancel();
        }
        let selected = files.selected_positions();
        if selected.is_empty() {
            status.set_selection("", "");
            return;
        }
        let selection = format!("{} selected", counted(selected.size(), "item"));

        // Розміри мільйона файлів — справа іншого потоку; до того видно лише кількість.
        let cancel = Arc::new(Cancel::new());
        self.imp().measuring.replace(Some(Arc::clone(&cancel)));
        let (entries, limit) = (files.entries(), self.size_unit_limit());
        let positions: Vec<u32> = model::positions(&selected).collect();
        let is_searching = self.is_searching();
        let root = self
            .host()
            .collection()
            .map(|collection| collection.place().root().to_owned());
        self.spawn(async move |window| {
            let measured = gio::spawn_blocking({
                let cancel = Arc::clone(&cancel);
                move || {
                    let selected = positions
                        .iter()
                        .filter_map(|position| entries.get(*position as usize));
                    let place = if is_searching {
                        place_of(selected.clone(), root.as_deref())
                    } else {
                        String::new()
                    };
                    (size_of(selected, &cancel), place)
                }
            })
            .await;
            if cancel.is_cancelled() {
                return;
            }
            let (size, place) = measured.unwrap_or_default();
            let selection = match size {
                Some(size) => format!("{selection} · {}", cv_core::size::format(size, limit)),
                None => selection,
            };
            window.layout().status.set_selection(&selection, &place);
        });
    }
}

/// Розмір файлів; `None` — серед них є тека, і без її вмісту він нічого не каже. Файл із
/// кількох груп дублікатів рахується один раз.
fn size_of<'a>(entries: impl Iterator<Item = &'a Entry>, cancel: &Cancel) -> Option<u64> {
    let mut seen = HashSet::new();
    let mut size = 0;
    for entry in entries {
        if entry.is_directory() || cancel.is_cancelled() {
            return None;
        }
        if seen.insert((entry.directory(), entry.name())) {
            size += entry.details().size;
        }
    }
    Some(size)
}

/// Де лежить знайдене: одного файла — його шлях, кількох з однієї теки — вона. У колекції шлях
/// іде від її кореня.
fn place_of<'a>(mut entries: impl Iterator<Item = &'a Entry>, root: Option<&str>) -> String {
    let Some(first) = entries.next() else {
        return String::new();
    };
    let place = match entries.next() {
        None => first.path(),
        Some(second) => match common_directory([first, second].into_iter().chain(entries)) {
            Some(directory) => directory.to_owned(),
            None => return String::new(),
        },
    };
    match root {
        Some(root) => shown_path(root, &place),
        None => place,
    }
}

/// Шлях від кореня колекції; сам корінь — своєю назвою.
pub(super) fn shown_path(root: &str, place: &str) -> String {
    match path::relative_to(root, place, "/") {
        Some(inside) if inside == "." => path::file_name(root).to_owned(),
        Some(inside) => inside,
        None => place.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn the_place_of_the_found_is_told_once() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_str().unwrap();
        std::fs::create_dir(folder.path().join("sub")).unwrap();
        for name in ["a", "sub/b", "sub/c"] {
            std::fs::write(folder.path().join(name), "text").unwrap();
        }
        let entries = |names: &[&str]| {
            names
                .iter()
                .map(|name| Entry::at(&format!("{root}/{name}")).unwrap())
                .collect::<Vec<_>>()
        };
        let place = |names: &[&str], root| place_of(entries(names).iter(), root);

        assert_eq!(place(&["sub/b"], None), format!("{root}/sub/b"));
        assert_eq!(place(&["sub/b"], Some(root)), "sub/b");
        assert_eq!(place(&["sub/b", "sub/c"], Some(root)), "sub");
        assert_eq!(place(&["a", "sub/c"], Some(root)), "");
        assert_eq!(
            place(&["a", "sub"], Some(root)),
            folder.path().file_name().unwrap().to_str().unwrap()
        );

        let size = |names: &[&str]| size_of(entries(names).iter(), &Cancel::new());
        assert_eq!(size(&["a", "sub/b", "a"]), Some(8));
        assert_eq!(size(&["a", "sub"]), None);
    }
}

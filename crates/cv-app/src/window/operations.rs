//! Файлові операції: створення, перейменування, видалення, архіви, запуск.

use std::cell::Cell;
use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use cv_core::fs::LocalEntryLookup;
use cv_core::name::check::check_new_entry_name;
use cv_core::name::generate::{self, available_name, available_names};
use cv_core::name::tags::split_name;
use cv_core::path;
use cv_desktop::programs;
use cv_fileops::archive;
use cv_fileops::operation::{Context, FileOperation};
use cv_fileops::undo::{Attempt, UndoHistory};
use gtk::prelude::*;
use gtk::{gio, glib};

use super::{FAILED_UNEXPECTEDLY, MainWindow};
use crate::dialogs::{self, InputRequest, already_exists};
use crate::files::listing::Order;
use crate::files::{Entry, siblings};
use crate::style;
use crate::text::counted;
use crate::widgets::has_keyboard;

/// Назва архіву з кількох файлів.
const ARCHIVE_NAME: &str = "Archive";

fn paths(entries: &[Entry]) -> Vec<String> {
    entries.iter().map(Entry::path).collect()
}

fn uri(path: &str) -> glib::GString {
    gio::File::for_path(path).uri()
}

/// Тека й назва: за ними видно, чи це той самий файл.
fn place(entry: &Entry) -> (&str, &str) {
    (entry.directory(), entry.name())
}

/// Як назвати ці елементи в запитанні про них.
fn subject<'a>(mut names: impl ExactSizeIterator<Item = &'a str>) -> String {
    match (names.len(), names.next()) {
        (1, Some(name)) => format!("\"{name}\""),
        (count, _) => counted(count as u64, "item"),
    }
}

fn deletion_question(subject: &str) -> String {
    format!("Are you sure you want to permanently delete {subject}?")
}

fn undo_question(lost: &[String]) -> String {
    deletion_question(&subject(lost.iter().map(|path| path::file_name(path))))
}

fn redo_question(replaced: &[String]) -> String {
    match replaced {
        [path] => {
            let (name, place) = (path::file_name(path), path::parent(path));
            let place = path::file_name(place);
            let exists = already_exists(name, place);
            format!("{exists} Do you want to replace it?")
        }
        paths => {
            let files = counted(paths.len() as u64, "file");
            format!("{files} already exist. Do you want to replace them?")
        }
    }
}

impl MainWindow {
    fn selected(&self) -> Vec<Entry> {
        self.shown_files().selected_entries()
    }

    /// Файл, про який питають, коли виділено кілька: той, що з клавіатурою, інакше останній.
    pub(super) fn main_selected(&self) -> Option<Entry> {
        let position = self.layout().files.main_selected(gtk::Bitset::maximum)?;
        self.shown_files().entry(position)
    }

    /// Шлях файла, про який питають, а без нього — самої теки.
    pub(super) fn main_path(&self) -> String {
        self.main_selected()
            .map_or_else(|| self.directory(), |entry| entry.path())
    }

    /// Відкриває виділене: теку — тут, файли — у їхніх програмах. Кілька відкриваються лише
    /// тоді, коли серед них немає тек.
    pub(super) async fn open_selected(&self) {
        let entries = self.selected();
        match entries.as_slice() {
            [entry] if entry.is_directory() => {
                self.open_directory(&entry.path()).await;
            }
            entries if entries.iter().any(Entry::is_directory) => {}
            entries => {
                for entry in entries {
                    self.open_file(&entry.path()).await;
                }
            }
        }
    }

    /// Програму запускає, решту відкриває в тому, чим її заведено відкривати.
    pub(super) async fn open_file(&self, file: &str) {
        let path = Path::new(file).to_owned();
        if programs::is_program(&path) {
            if let Err(error) = programs::run(&path) {
                self.show_error(&error.to_string()).await;
            }
            return;
        }
        let file_to_open = gio::File::for_path(path);
        // Сам `gtk::FileLauncher` віддає файл порталу системи, а той щоразу питає, чим відкрити,
        // навіть коли типова програма є.
        let program = file_to_open.query_default_handler_future(glib::Priority::DEFAULT);
        let opened = match program.await {
            Ok(program) => self.open_in(&program, file).await,
            // Для таких файлів програми немає: хай людина вибере.
            Err(error) if error.matches(gio::IOErrorEnum::NotSupported) => {
                let launcher = gtk::FileLauncher::new(Some(&file_to_open));
                launcher.launch_future(Some(self)).await
            }
            Err(error) => Err(error),
        };
        if let Err(error) = opened
            && !error.matches(gtk::DialogError::Dismissed)
        {
            let text = format!("Could not open \"{}\": {error}", path::file_name(file));
            self.show_error(&text).await;
        }
    }

    async fn open_in(&self, program: &gio::AppInfo, file: &str) -> Result<(), glib::Error> {
        let uris = self.uris_for(program, file).await;
        let uris: Vec<_> = uris.iter().map(glib::GString::as_str).collect();
        let context = WidgetExt::display(self).app_launch_context();
        let opened = program.launch_uris_future(&uris, Some(&context)).await;
        if opened.is_ok() || uris.len() == 1 {
            return opened;
        }
        // Команда могла бути задовга для цієї системи, а сам файл однаково має відкритися.
        let context = WidgetExt::display(self).app_launch_context();
        program
            .launch_uris_future(&[uri(file).as_str()], Some(&context))
            .await
    }

    /// Що передати програмі, щоб вона відкрила файл: його самого, а декому — і решту зображень
    /// його теки в порядку вікна. Якщо теки не прочитати, то лише його: відкрити це не заважає.
    async fn uris_for(&self, program: &gio::AppInfo, file: &str) -> Vec<glib::GString> {
        if programs::wants_siblings(program) {
            let types = program.supported_types();
            let order = Order::of(&self.settings());
            let images = gio::spawn_blocking({
                let file = file.to_owned();
                move || {
                    siblings::images(&file, &types, order)
                        .map(|images| images.iter().map(|path| uri(path)).collect())
                }
            });
            let error = match images.await {
                Ok(Ok(images)) => return images,
                Ok(Err(error)) => error.to_string(),
                Err(_) => FAILED_UNEXPECTEDLY.to_owned(),
            };
            log::warn!("Failed to list the images next to \"{file}\": {error}");
        }
        vec![uri(file)]
    }

    pub(super) async fn open_in_editor(&self) {
        let (editor, arguments) = {
            let settings = self.settings();
            (
                settings.notepad_app.clone(),
                settings.notepad_app_args.clone(),
            )
        };
        for entry in self.selected() {
            if entry.is_directory() {
                continue;
            }
            if let Err(error) = programs::open_in_editor(&editor, &arguments, &entry.path()) {
                self.show_error(&error.to_string()).await;
                return;
            }
        }
    }

    pub(super) async fn open_terminal(&self) {
        let opened = {
            let settings = self.settings();
            programs::open_terminal(
                &settings.terminal,
                &settings.terminal_args,
                &self.directory(),
            )
        };
        if let Err(error) = opened {
            self.show_error(&error.to_string()).await;
        }
    }

    /// Ctrl+P у результатах: тека, де лежить знайдене.
    pub(super) async fn open_selected_location(&self) {
        if let [entry] = self.selected().as_slice() {
            self.show_in_folder(&entry.path()).await;
        }
    }

    /// Питає назву (вільна вже вписана) і лише тоді створює файл чи теку.
    pub(super) async fn create_entry(&self, is_directory: bool) {
        let directory = self.directory();
        let name = {
            let settings = self.settings();
            let name = if is_directory {
                &settings.new_directory_name
            } else {
                &settings.new_file_name
            };
            available_name(&LocalEntryLookup, Path::new(&directory), name, is_directory)
        };
        let extension = split_name(&name, is_directory).extension;
        let selected = name.chars().count() - extension.chars().count();
        let (title, label) = if is_directory {
            ("New folder", "Folder name")
        } else {
            ("New file", "File name")
        };
        let request = InputRequest {
            title,
            label,
            text: &name,
            selected: Some(selected),
            confirm: "Create",
            check: Some(Arc::new({
                let directory = directory.clone();
                move |name: &str| {
                    let directory = Path::new(&directory);
                    check_new_entry_name(&LocalEntryLookup, directory, name, is_directory)
                }
            })),
        };
        let Some(name) = dialogs::input(self.upcast_ref(), request).await else {
            return;
        };
        let path = path::combine(&directory, name.trim());
        let title = if is_directory {
            "Creating a new directory"
        } else {
            "Creating a new file"
        };
        let operation = move || {
            let name = name.trim();
            if is_directory {
                FileOperation::create_directory(&directory, name)
            } else {
                FileOperation::create_file(&directory, name)
            }
        };
        if self.perform(title, operation).await {
            self.select_path(&path);
        }
    }

    /// Перейменовує файли: один — так, як написано, кілька — за цим зразком. Навіть коли з
    /// кількох лишився один, зразок — ще не вся назва.
    async fn rename_entries(&self, entries: &[Entry], name: &str, is_pattern: bool) {
        let name = name.trim();
        match entries {
            [] => {}
            [entry] if !is_pattern => {
                let shown = self.layout().files.shown_name(entry);
                if shown == name {
                    return;
                }
                // Тегів, яких не видно, у полі не було: вони лишаються. Видимі — такі, як у полі.
                let new_name = if shown == entry.name() {
                    Ok(name.to_owned())
                } else {
                    generate::with_tags_of(entry.name(), name, entry.is_directory())
                };
                let title = format!("Renaming {}", entry.name());
                match new_name {
                    Ok(new_name) => {
                        self.rename(&title, vec![(entry.path(), new_name)]).await;
                    }
                    Err(error) => self.show_error(&error.to_string()).await,
                }
            }
            entries => {
                let directories = entries.iter().filter(|entry| entry.is_directory()).count();
                if directories != 0 && directories != entries.len() {
                    self.show_error("Selected entries are not of the same type.")
                        .await;
                    return;
                }
                let (selected, name) = (entries.to_vec(), name.to_owned());
                let names = gio::spawn_blocking(move || {
                    let items: Vec<_> = selected
                        .iter()
                        .map(|entry| generate::Entry {
                            directory: Path::new(entry.directory()),
                            name: entry.name(),
                            is_directory: entry.is_directory(),
                        })
                        .collect();
                    available_names(&LocalEntryLookup, &items, &name)
                })
                .await;
                match names {
                    Ok(Ok(names)) => {
                        let names = paths(entries).into_iter().zip(names).collect();
                        self.rename("Renaming multiple files", names).await;
                    }
                    Ok(Err(error)) => self.show_error(&error.to_string()).await,
                    Err(_) => self.show_error(FAILED_UNEXPECTEDLY).await,
                }
            }
        }
    }

    /// Дає файлам нові назви й виділяє їх, якщо тим часом не виділили чогось іншого. Дехто міг
    /// лишитися зі своєю.
    pub(super) async fn rename(&self, title: &str, names: Vec<(String, String)>) -> bool {
        let renamed: HashSet<String> = names.iter().map(|(_, name)| name.clone()).collect();
        let directory = self.directory();
        let selected = self.selected();
        let is_done = self
            .perform(title, move || FileOperation::rename(names))
            .await;
        let selected: HashSet<_> = selected.iter().map(place).collect();
        let now_selected = self.selected();
        let is_same_selection = now_selected
            .iter()
            .all(|entry| selected.contains(&place(entry)));
        if is_done && !self.is_searching() && self.directory() == directory && is_same_selection {
            self.shown_files()
                .select_where(|entry| renamed.contains(entry.name()));
            self.layout().files.reveal_selected(true);
        }
        is_done
    }

    /// Після згоди видаляє виділене: назавжди чи в кошик.
    pub(super) async fn delete_selected(&self, is_permanent: bool) {
        let entries = self.selected();
        if entries.is_empty() {
            return;
        }
        let subject = subject(entries.iter().map(Entry::name));
        let (title, question, progress) = if is_permanent {
            ("Delete", deletion_question(&subject), "Deleting files")
        } else {
            (
                "Move to trash",
                format!("Are you sure you want to move {subject} to the trash?"),
                "Moving to trash",
            )
        };
        if dialogs::confirm(self.upcast_ref(), title, &question).await {
            self.perform(progress, move || {
                let paths = paths(&entries);
                Ok(if is_permanent {
                    FileOperation::delete(paths)
                } else {
                    FileOperation::trash(paths)
                })
            })
            .await;
        }
    }

    pub(super) async fn create_shortcut(&self) {
        if let Some(entry) = self.main_selected() {
            self.perform("Creating shortcut", move || {
                Ok(FileOperation::shortcut(entry.path()))
            })
            .await;
        }
    }

    pub(super) async fn archive(&self) {
        let (entries, directory) = (self.selected(), self.directory());
        let name = match entries.as_slice() {
            [] => return,
            [entry] if entry.is_directory() => entry.name().to_owned(),
            [entry] => entry
                .name()
                .strip_suffix(path::extension(entry.name()))
                .unwrap_or(entry.name())
                .to_owned(),
            _ => ARCHIVE_NAME.to_owned(),
        };
        self.change_files("Archiving files", move |job| {
            let packed = job.with_context(|context| {
                archive::pack(&paths(&entries), &directory, &name, context)
            });
            packed.err().into_iter().collect()
        })
        .await;
    }

    pub(super) async fn extract(&self) {
        let (entries, directory) = (self.selected(), self.directory());
        if let Some(entry) = entries
            .iter()
            .find(|entry| entry.is_directory() || !archive::is_archive(&entry.path()))
        {
            let text = format!("Entry \"{}\" is not an archive.", entry.name());
            self.show_error(&text).await;
            return;
        }
        self.change_files("Extracting archive", move |job| {
            let unpacked = entries.iter().map(|entry| {
                job.with_context(|context| archive::unpack(&entry.path(), &directory, context))
            });
            unpacked.filter_map(Result::err).collect()
        })
        .await;
    }

    pub(super) async fn undo(&self) {
        let undo = UndoHistory::undo;
        self.travel_history("Undo", "Undoing operation", undo, undo_question)
            .await;
    }

    pub(super) async fn redo(&self) {
        let redo = UndoHistory::redo;
        self.travel_history("Redo", "Redoing operation", redo, redo_question)
            .await;
    }

    /// Скасовує або повторює операцію. Якщо щось від цього зникло б назавжди, спершу питає.
    async fn travel_history(
        &self,
        title: &str,
        progress: &str,
        travel: fn(&mut UndoHistory, &[String], &Context<'_>) -> Option<Attempt>,
        question: fn(&[String]) -> String,
    ) {
        let mut agreed = Vec::new();
        let errors = loop {
            let attempt = self
                .run(progress, move |job| {
                    job.with_context(|context| travel(&mut job.history(), &agreed, context))
                })
                .await;
            match attempt.flatten() {
                None => return,
                Some(Attempt::Done(errors)) => break errors,
                Some(Attempt::NeedsConsent(lost)) => {
                    if !dialogs::confirm(self.upcast_ref(), title, &question(&lost)).await {
                        return;
                    }
                    agreed = lost;
                }
            }
        };
        self.reload_now().await;
        let with_errors = self.settings().show_undo_redo_error_dialogs;
        self.report_errors(&errors, with_errors).await;
    }

    /// Властивості всього виділеного одним вікном.
    pub(super) fn show_properties(&self) {
        dialogs::properties::show(self.upcast_ref(), &self.selected(), self.pictures());
    }

    pub(super) async fn edit_settings(&self) {
        let current = self.settings().clone();
        match dialogs::settings::edit(self.upcast_ref(), &current, style::set_theme).await {
            Some(changed) => self.set_settings(changed),
            // На екрані та, яку вибрали в діалозі.
            None => style::set_theme(current.theme),
        }
    }

    /// Поле нової назви: Enter перейменовує, Escape й перехід деінде — ні.
    pub(super) fn connect_new_name(&self) {
        let field = self.layout().files.name_field();
        field.connect_activate(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |field| {
                let files = &window.layout().files;
                let Some((entries, is_pattern)) = files.renamed() else {
                    return;
                };
                let name = field.text();
                files.grab_focus();
                window.spawn(async move |window| {
                    window.rename_entries(&entries, &name, is_pattern).await;
                });
            }
        ));
        self.connect_escape(field, |window| {
            window.layout().files.grab_focus();
        });
        self.connect_leave(field, |window| window.layout().files.close_name_field());
    }

    /// Клавіатура пішла з поля до іншого віджета вікна або клацнули повз поле, хай навіть там її
    /// ніхто не бере. Меню самого поля й чуже вікно — це ще не «пішла»: туди ходять по текст, який
    /// сюди вставлять.
    pub(super) fn connect_leave(&self, input: &impl IsA<gtk::Widget>, leave: fn(&Self)) {
        let was_inside = Cell::new(false);
        self.connect_focus_widget_notify(glib::clone!(
            #[weak(rename_to = input)]
            input.upcast_ref::<gtk::Widget>(),
            move |window| {
                // Без фокуса вікно лишається на мить, доки він переходить.
                if gtk::prelude::GtkWindowExt::focus(window).is_none() {
                    return;
                }
                let is_inside = has_keyboard(&input);
                if was_inside.replace(is_inside) && !is_inside {
                    leave(window);
                }
            }
        ));

        let click = gtk::GestureClick::builder()
            .button(0)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        click.connect_pressed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[weak(rename_to = input)]
            input.upcast_ref::<gtk::Widget>(),
            move |click, _, x, y| {
                // Меню самого поля — окрема поверхня.
                let is_in_window =
                    || click.current_event().and_then(|event| event.surface()) == window.surface();
                let is_beside = || {
                    window
                        .pick(x, y, gtk::PickFlags::DEFAULT)
                        .is_none_or(|picked| picked != input && !picked.is_ancestor(&input))
                };
                if has_keyboard(&input) && is_in_window() && is_beside() {
                    window.layout().files.grab_focus();
                }
            }
        ));
        self.add_controller(click);
    }

    /// Escape у полі вводу.
    pub(super) fn connect_escape(&self, input: &impl IsA<gtk::Widget>, leave: fn(&Self)) {
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                if key == gtk::gdk::Key::Escape {
                    leave(&window);
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        ));
        input.add_controller(keys);
    }
}

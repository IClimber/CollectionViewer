//! Перехід по теках: читання, історія, оновлення.

use std::path::Path;
use std::sync::Arc;
use std::time::SystemTime;

use cv_core::cancel::Cancel;
use cv_core::history::History;
use cv_core::path;
use cv_core::progress::Progress;
use cv_desktop::places::{self, Place};
use gtk::gio;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::MainWindow;
use super::drag::Target;
use crate::dialogs::{self, Meanwhile};
use crate::files::listing::{self, Filter, Order, Update};
use crate::files::{Entry, FileModel};
use crate::widgets::icon;

const EMPTY_FOLDER: &str = "This directory is empty.";

/// Тека, яка зараз читається.
#[derive(Debug)]
pub(super) struct Loading {
    directory: String,
    /// На скільки тек історії вона від показаної: назад — від'ємне. `0` — відкривається не з
    /// історії.
    offset: isize,
    cancel: Arc<Cancel>,
}

/// Прочитана тека.
struct Loaded {
    update: Update,
    /// З чим читалася: доки йшло читання, налаштування могли змінитися.
    filter: Filter,
    order: Order,
    /// Коли її востаннє змінили перед читанням: пізніша зміна могла в нього й не потрапити.
    modified: Option<SystemTime>,
}

fn modified(directory: &str) -> Option<SystemTime> {
    Path::new(directory).metadata().ok()?.modified().ok()
}

/// Ті з показаних файлів, що відтоді змінилися, — такими, як вони тепер. Про зниклі скаже тека.
fn reread(shown: Vec<(u32, Entry)>) -> Vec<(u32, Entry)> {
    let reread = shown.into_iter().filter_map(|(position, old)| {
        let new = Entry::at(&old.path())?;
        (new.known_details() != old.known_details()).then_some((position, new))
    });
    reread.collect()
}

impl MainWindow {
    /// Тека, яку показано або яка лишилася під результатами пошуку.
    #[must_use]
    pub fn directory(&self) -> String {
        self.imp().directory.borrow().clone()
    }

    /// Файли, які зараз на екрані: теки чи знайдені.
    #[must_use]
    pub fn shown_files(&self) -> FileModel {
        self.results_on_screen().map_or_else(
            || self.imp().folder.clone(),
            |results| results.files.clone(),
        )
    }

    /// Показує першу теку. Якщо її немає — корінь і повідомлення про це.
    pub fn start(&self, directory: &str) {
        let directory = path::normalize(directory, "/");
        self.spawn(async move |window| {
            if !window.open_directory(&directory).await {
                window.open_directory("/").await;
            }
            window.layout().files.grab_focus();
        });
    }

    /// Відкриває теку й додає її в історію. `false` — не відкрилася, і чому, вже сказано.
    pub async fn open_directory(&self, directory: &str) -> bool {
        let is_shown = self.show_directory(directory, 0).await.is_ok();
        if is_shown {
            let mut history = self.imp().history.borrow_mut();
            if history.current().map(String::as_str) != Some(directory) {
                history.add(directory.to_owned());
            }
        }
        self.update_commands();
        is_shown
    }

    /// Показує теку, не чіпаючи історії; `offset` — де вона в ній ([`Loading::offset`]). Чому не
    /// вийшло, вже сказано, крім того, що теки з історії більше немає.
    async fn show_directory(&self, directory: &str, offset: isize) -> Result<(), listing::Error> {
        if let Some(collection) = self.host().collection()
            && collection.place().relative(directory).is_none()
        {
            let root = collection.place().root();
            self.show_error(&format!(
                "\"{directory}\" is outside the open collection \"{root}\". \
                 Close the collection to browse other folders."
            ))
            .await;
            return Err(listing::Error::Cancelled);
        }
        match self.load(directory, offset).await {
            Ok(loaded) => {
                self.show_loaded(directory, loaded);
                Ok(())
            }
            Err(error) => {
                // Лишилася попередня тека, а її тим часом могли змінити.
                if self.imp().loading.borrow().is_none() && self.imp().is_reload_due.take() {
                    self.reload();
                }
                match error {
                    listing::Error::Cancelled => {}
                    listing::Error::Missing(_) if offset != 0 => {}
                    _ => self.show_error(&error.to_string()).await,
                }
                Err(error)
            }
        }
    }

    /// Чого у списках не показувати.
    pub(super) fn filter(&self) -> Filter {
        let collection = self.host().collection();
        Filter {
            with_hidden: self.settings().show_hidden_files,
            excluded: collection.map(|collection| collection.place().service_directory()),
        }
    }

    /// Читає теку у фоні. Нове читання скасовує те, що йде.
    async fn load(&self, directory: &str, offset: isize) -> Result<Loaded, listing::Error> {
        let imp = self.imp();
        self.cancel_loading();
        let cancel = Arc::new(Cancel::new());
        imp.loading.replace(Some(Loading {
            directory: directory.to_owned(),
            offset,
            cancel: Arc::clone(&cancel),
        }));
        // Куди можна далі, залежить від того, що вже відкривається.
        self.update_commands();

        let filter = self.filter();
        let order = Order::of(&self.settings());
        let is_same = *imp.directory.borrow() == directory && imp.order.get() == Some(order);
        let shown = is_same.then(|| imp.folder.entries());
        let title = format!("Loading contents of \"{}\"", path::file_name(directory));
        let reading = gio::spawn_blocking({
            let (directory, cancel) = (directory.to_owned(), Arc::clone(&cancel));
            move || {
                let modified = modified(&directory);
                let entries = listing::read_sorted(&directory, &filter, order, &cancel)?;
                let update = match shown {
                    Some(shown) => Update::between(&shown, entries, order),
                    None => Update::Whole(entries),
                };
                Ok(Loaded {
                    update,
                    filter,
                    order,
                    modified,
                })
            }
        });
        let progress = Arc::new(Progress::new());
        progress.report(None, directory);
        let result = dialogs::with_progress(
            self.upcast_ref(),
            &title,
            Meanwhile::Work,
            &progress,
            &cancel,
            reading,
        )
        .await;

        let is_latest = imp
            .loading
            .borrow()
            .as_ref()
            .is_some_and(|latest| Arc::ptr_eq(&latest.cancel, &cancel));
        if !is_latest {
            return Err(listing::Error::Cancelled);
        }
        imp.loading.replace(None);
        result.unwrap_or_else(|_| {
            Err(listing::Error::Io(
                directory.to_owned(),
                std::io::Error::other("the reading failed unexpectedly"),
            ))
        })
    }

    pub(super) fn cancel_loading(&self) {
        if let Some(loading) = self.imp().loading.take() {
            loading.cancel.cancel();
        }
    }

    fn show_loaded(&self, directory: &str, loaded: Loaded) {
        let imp = self.imp();
        let files = &self.layout().files;
        let is_same = *imp.directory.borrow() == directory;
        if !is_same {
            self.remember_scroll();
        }
        self.leave_search();

        files.keep_keyboard(|| match loaded.update {
            Update::Patches(patches) => {
                // Зміни над видимими файлами зсунули б їх, і тоді GTK тримає на місці файл
                // посередині екрана. Інакше це зрушило б те, що лишилося, де було.
                let is_below = patches
                    .first()
                    .zip(files.first_on_screen())
                    .is_some_and(|(patch, first)| patch.removed.start >= first as usize);
                if is_below {
                    files.keep_scroll();
                }
                imp.folder.update(patches);
            }
            // Ті самі назви лишаються виділеними, а прокрутка — на місці.
            Update::Whole(entries) if is_same => {
                files.keep_scroll();
                imp.folder.replace_same(entries);
            }
            // Нова тека відкривається з початку.
            Update::Whole(entries) => {
                self.layout().status.set_notice("");
                imp.folder.replace(entries);
                files.restore_scroll(0.0);
            }
        });

        imp.directory.replace(directory.to_owned());
        imp.order.set(Some(loaded.order));
        imp.modified.set(loaded.modified);
        imp.is_reload_due.set(false);
        self.show_state();
        if loaded.filter != self.filter() || loaded.order != Order::of(&self.settings()) {
            self.reload();
        }
    }

    /// Запам'ятовує, де прокрутка в теці, яка зараз зникне з екрана.
    pub(super) fn remember_scroll(&self) {
        if !self.is_searching() {
            let scroll = self.layout().files.scroll_offset();
            let mut scrolls = self.imp().left_scrolls.borrow_mut();
            scrolls.insert(self.directory(), scroll);
        }
    }

    /// Прокручує теку туди, де була прокрутка, коли з неї пішли.
    pub(super) fn return_to_scroll(&self, directory: &str) {
        let scroll = self.imp().left_scrolls.borrow().get(directory).copied();
        if let Some(scroll) = scroll {
            self.layout().files.return_to_scroll(scroll);
        }
    }

    /// Показує на панелях те, що зараз на екрані: теку чи знайдене.
    pub(super) fn show_state(&self) {
        self.show_location();
        self.show_message();
        self.show_chip();
        self.update_status();
        self.update_commands();
    }

    /// Пояснює порожній список.
    pub(super) fn show_message(&self) {
        let message = match self.results_on_screen() {
            Some(results) => Self::nothing_found(&results),
            None if self.imp().folder.n_items() == 0 && !self.directory().is_empty() => {
                EMPTY_FOLDER
            }
            None => "",
        };
        self.layout().files.show_message(message);
    }

    /// Показує, де ми зараз: у рядку шляху (під час пошуку там його стан), у підказці пошуку, на
    /// бічній панелі. Доки ми там само, шлях, який набирають, не чіпається.
    pub(super) fn show_location(&self) {
        let directory = self.directory();
        let layout = self.layout();
        match self.results_on_screen() {
            Some(results) => layout.path.show_status(&results.status.borrow()),
            None => self.show_path(&directory),
        }
        let place = format!("Search {}", path::file_name(&directory));
        layout.search.input().set_placeholder_text(Some(&place));
        self.show_open_place();
    }

    /// Показує шлях теки. Він починається з найближчого до неї місця, яке має власну назву:
    /// відкритої колекції, домашньої теки, диска чи кореня.
    fn show_path(&self, directory: &str) {
        let collection = self
            .collection()
            .map(|collection| (Place::folder(collection.place().root()), icon::FOLDER));
        let drives = self.imp().places.drives.borrow().clone();
        let places: Vec<_> = collection
            .into_iter()
            .chain([(places::home(), icon::HOME)])
            .chain(drives.into_iter().map(|drive| (drive, icon::DRIVE)))
            .chain([(places::root(), icon::DRIVE)])
            .collect();
        for (folder, button) in self.layout().path.show_folder(directory, &places) {
            self.accept_drops(&button, Target::Folder(folder));
        }
    }

    /// Перечитує теку: змінюються лише рядки, що справді змінилися.
    pub(super) fn reload(&self) {
        self.spawn(async |window| window.reload_now().await);
    }

    /// Перечитує теку й чекає, доки вона покажеться. Якщо саме відкривається інша, не заважає їй.
    pub(super) async fn reload_now(&self) {
        let directory = self.directory();
        if self.is_searching() || directory.is_empty() {
            return;
        }
        let is_leaving = self
            .imp()
            .loading
            .borrow()
            .as_ref()
            .is_some_and(|loading| loading.directory != directory);
        if is_leaving {
            self.imp().is_reload_due.set(true);
        } else {
            let _ = self.show_directory(&directory, 0).await;
        }
    }

    /// Те саме, але з новими мініатюрами: файл міг замінитися таким самим за розміром і часом.
    pub(super) fn reload_fully(&self) {
        self.layout().files.refresh();
        self.reload();
    }

    /// Показує, що змінилося в теці. Про файл, записаний на тому самому місці, вона не знає, тож
    /// файли на екрані перевіряються й самі.
    pub(super) fn refresh_if_changed(&self) {
        let imp = self.imp();
        let is_loading = imp.loading.borrow().is_some();
        let is_dragging = self.layout().files.dragged_with().is_some();
        let (directory, shown) = (self.directory(), imp.modified.get());
        // Диск може відповідати довше, ніж чекає таймер.
        let is_checked = imp.checked.borrow().as_ref() == Some(&directory);
        if self.is_searching() || is_loading || is_dragging || is_checked {
            return;
        }
        imp.checked.replace(Some(directory.clone()));
        let files = self.layout().files.shown_entries();
        self.spawn(async move |window| {
            let read = gio::spawn_blocking({
                let directory = directory.clone();
                move || {
                    let changed = modified(&directory)?;
                    let is_same = Some(changed) == shown;
                    let files = if is_same { reread(files) } else { Vec::new() };
                    (!is_same || !files.is_empty()).then_some((changed, files))
                }
            })
            .await;
            let imp = window.imp();
            imp.checked
                .borrow_mut()
                .take_if(|checked| *checked == directory);
            // Не змінилося нічого, або теки вже немає: тоді вона лишається показаною.
            let Ok(Some((changed, files))) = read else {
                return;
            };
            let is_there = window.directory() == directory && !window.is_searching();
            let is_loading = imp.loading.borrow().is_some();
            if imp.modified.get() != shown || !is_there || is_loading {
                return;
            }
            if !files.is_empty() && !Order::of(&window.settings()).needs_details() {
                let view = &window.layout().files;
                view.keep_keyboard(|| imp.folder.replace_rows(files));
                return;
            }
            match window.load(&directory, 0).await {
                Ok(loaded) => window.show_loaded(&directory, loaded),
                Err(error) => {
                    // Про це ніхто не просив, тож і повідомлення немає; знову — після нової зміни.
                    log::warn!("Failed to refresh: {error}");
                    if window.directory() == directory {
                        window.imp().modified.set(Some(changed));
                    }
                }
            }
        });
    }

    /// Чи є куди повернутися: до попередньої теки або до теки під результатами пошуку.
    pub(super) fn can_go_back(&self) -> bool {
        self.is_searching() || self.has_way_back()
    }

    pub(super) fn has_way_back(&self) -> bool {
        self.can_travel(self.heading() - 1)
    }

    pub(super) fn can_go_forward(&self) -> bool {
        self.can_travel(self.heading() + 1)
    }

    /// Чи є в історії тека за стільки кроків від показаної.
    fn can_travel(&self, offset: isize) -> bool {
        let (direction, steps) = Direction::of(offset);
        offset == 0 || direction.nth(&self.imp().history.borrow(), steps).is_some()
    }

    /// На скільки тек історії від показаної та, яка зараз відкривається.
    fn heading(&self) -> isize {
        let loading = self.imp().loading.borrow();
        loading.as_ref().map_or(0, |loading| loading.offset)
    }

    /// Тека, яка зараз відкривається, а якщо ніяка — показана. Кожен наступний крок іде від неї.
    fn destination(&self) -> String {
        let loading = self.imp().loading.borrow();
        let opening = loading.as_ref().map(|loading| loading.directory.clone());
        opening.unwrap_or_else(|| self.directory())
    }

    /// Назад; із результатів пошуку — до теки під ними.
    pub async fn go_back(&self) {
        if self.is_searching() {
            self.close_search().await;
            return;
        }
        let heading = self.heading();
        // Тека не з історії, що ще відкривається, не береться до уваги: крок іде від показаної.
        let left = if heading == 0 {
            self.directory()
        } else {
            self.destination()
        };
        if self.travel(heading - 1).await {
            self.select_path(&left);
        }
    }

    /// Вперед.
    pub async fn go_forward(&self) {
        self.travel(self.heading() + 1).await;
    }

    /// Переходить на `offset` тек історії від показаної: назад — від'ємне. Теки, яких уже немає,
    /// і ті, що не читаються, з неї зникають. Каже, чи тека відкрилася.
    pub(super) async fn travel(&self, offset: isize) -> bool {
        if offset == 0 {
            // Тека, від якої йшли, ще на екрані.
            self.cancel_loading();
            self.update_commands();
            return false;
        }
        let (direction, steps) = Direction::of(offset);
        let history = &self.imp().history;
        let is_shown = loop {
            let target = direction.nth(&history.borrow(), steps).cloned();
            let Some(target) = target else {
                break false;
            };
            match self.show_directory(&target, offset).await {
                // Доки тека не відкрилася, історія стоїть на показаній.
                Ok(()) => {
                    self.return_to_scroll(&target);
                    direction.go(&mut history.borrow_mut(), steps);
                    break true;
                }
                Err(listing::Error::Missing(_)) => {
                    direction.forget(&mut history.borrow_mut(), steps);
                }
                Err(listing::Error::Cancelled) => break false,
                // Чому не відкрилася, вже сказано; далі вона не заважатиме йти.
                Err(listing::Error::Io(..)) => {
                    direction.forget(&mut history.borrow_mut(), steps);
                    break false;
                }
            }
        };
        self.update_commands();
        is_shown
    }

    /// На теку вище; вище кореня колекції піднятися не можна.
    pub async fn go_up(&self) {
        let left = self.destination();
        let is_root = self
            .host()
            .collection()
            .is_some_and(|collection| collection.place().relative(&left).as_deref() == Some(""));
        let parent = path::parent(&left).to_owned();
        if is_root || parent.is_empty() {
            return;
        }
        self.climb(&left, &parent).await;
    }

    /// З теки `left` на теку `above`, що десь вище: там виділено ту, з якої піднялися.
    pub(super) async fn climb(&self, left: &str, above: &str) {
        if self.open_directory(above).await {
            self.return_to_scroll(above);
            if let Some(entered) =
                path::ancestors(left).find(|folder| path::parent(folder) == above)
            {
                self.select_path(entered);
            }
        }
    }

    /// Виділяє файл за цим шляхом, якщо він на екрані, і прокручує до нього.
    pub(super) fn select_path(&self, file: &str) {
        if let Some(position) = self.shown_files().position_of(file) {
            self.layout().files.select_in_changed(position);
        }
    }

    /// Відкриває теку, де лежить файл, і виділяє його там.
    pub(super) async fn show_in_folder(&self, file: &str) {
        if self.open_directory(path::parent(file)).await {
            self.select_path(file);
        }
    }
}

/// Куди йти історією.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Direction {
    Back,
    Forward,
}

impl Direction {
    /// Стільки кроків у цей бік одним числом: назад — від'ємним.
    pub(super) fn offset(self, steps: usize) -> isize {
        let steps = isize::try_from(steps).unwrap_or(isize::MAX);
        match self {
            Self::Back => -steps,
            Self::Forward => steps,
        }
    }

    /// Куди й на скільки кроків веде `offset`.
    fn of(offset: isize) -> (Self, usize) {
        let direction = if offset < 0 {
            Self::Back
        } else {
            Self::Forward
        };
        (direction, offset.unsigned_abs())
    }

    /// Тека за `steps` кроків звідси.
    fn nth(self, history: &History<String>, steps: usize) -> Option<&String> {
        let skipped = steps.checked_sub(1)?;
        match self {
            Self::Back => history.back().nth(skipped),
            Self::Forward => history.forward().nth(skipped),
        }
    }

    fn go(self, history: &mut History<String>, steps: usize) {
        for _ in 0..steps {
            match self {
                Self::Back => history.move_back(),
                Self::Forward => history.move_forward(),
            }
        }
    }

    /// Прибирає з історії теку за `steps` кроків звідси.
    fn forget(self, history: &mut History<String>, steps: usize) {
        self.go(history, steps);
        // Тепер історія стоїть на теці перед прибраною.
        history.remove_current();
        match self {
            Self::Back => Self::Forward.go(history, steps),
            Self::Forward => Self::Back.go(history, steps - 1),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history(items: &[&str], back: usize) -> History<String> {
        let mut history = History::new();
        for item in items {
            history.add((*item).to_owned());
        }
        Direction::Back.go(&mut history, back);
        history
    }

    #[test]
    fn forgotten_folders_leave_the_history_where_it_was() {
        let around = |history: &History<String>| {
            let current = history.current().unwrap_or(&String::new()).clone();
            (
                history.back().cloned().collect::<String>(),
                current,
                history.forward().cloned().collect::<String>(),
            )
        };
        let of = |back: &str, current: &str, forward: &str| {
            (back.to_owned(), current.to_owned(), forward.to_owned())
        };

        let mut history = history(&["a", "b", "c", "d", "e"], 2);
        assert_eq!(around(&history), of("ba", "c", "de"));
        Direction::Back.forget(&mut history, 2);
        assert_eq!(around(&history), of("b", "c", "de"));
        Direction::Back.forget(&mut history, 1);
        assert_eq!(around(&history), of("", "c", "de"));
        Direction::Forward.forget(&mut history, 2);
        assert_eq!(around(&history), of("", "c", "d"));
        Direction::Forward.forget(&mut history, 1);
        assert_eq!(around(&history), of("", "c", ""));
    }
}

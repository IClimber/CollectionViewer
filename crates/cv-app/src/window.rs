//! Головне вікно.

mod bars;
mod clipboard;
mod collection;
mod commands;
mod drag;
mod layout;
mod menus;
mod navigation;
mod operations;
mod people;
mod placement;
mod search;
mod sidebar;
mod status;
mod typing;
mod work;

use std::fmt::Write;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use cv_collection::host::Host;
use cv_core::settings::Settings;
use cv_fileops::error::Error;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gio, glib};

use crate::dialogs::{self, FAILED_UNEXPECTEDLY};
use crate::files::Pictures;
use crate::style;

/// Чого вікно потребує від програми.
#[derive(Debug, Clone)]
pub struct Startup {
    /// Налаштування.
    pub settings: Settings,
    /// Файл, у який їх зберігати; `None` — не зберігати.
    pub settings_file: Option<PathBuf>,
}

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};
    use std::collections::HashMap;
    use std::path::PathBuf;
    use std::rc::Rc;
    use std::sync::{Arc, Mutex};
    use std::time::SystemTime;

    use cv_collection::host::Host;
    use cv_core::cancel::Cancel;
    use cv_core::history::History;
    use cv_core::settings::Settings;
    use cv_fileops::undo::UndoHistory;
    use gtk::glib;
    use gtk::subclass::prelude::*;

    use super::layout::Layout;
    use super::navigation::Loading;
    use super::people::PeopleWindows;
    use super::search::Results;
    use super::sidebar::Places;
    use super::work::Working;
    use crate::dialogs::DuplicateSearch;
    use crate::dialogs::search::{SearchOptions, SearchWindow};
    use crate::files::listing::Order;
    use crate::files::{FileModel, Pictures};

    #[derive(Debug, Default)]
    pub struct MainWindow {
        pub(super) layout: OnceCell<Layout>,
        pub(super) pictures: OnceCell<Rc<Pictures>>,
        pub(super) places: Places,
        pub(super) settings: RefCell<Option<Settings>>,
        pub(super) settings_file: RefCell<Option<PathBuf>>,
        pub(super) host: Arc<Host>,
        pub(super) undo: RefCell<Arc<Mutex<UndoHistory>>>,

        /// Тека, яку показано (або яка лишилася під результатами пошуку).
        pub(super) directory: RefCell<String>,
        pub(super) history: RefCell<History<String>>,
        /// Де була прокрутка в теках, з яких пішли.
        pub(super) left_scrolls: RefCell<HashMap<String, f64>>,
        pub(super) folder: FileModel,
        /// У якому порядку файли теки стоять зараз.
        pub(super) order: Cell<Option<Order>>,
        /// Коли теку востаннє змінили перед тим, як її прочитано.
        pub(super) modified: Cell<Option<SystemTime>>,
        /// Читання теки, що йде зараз: нове його замінює.
        pub(super) loading: RefCell<Option<Loading>>,
        /// Чи змінилося щось на диску, доки читалася інша тека.
        pub(super) is_reload_due: Cell<bool>,
        /// Яку теку (і чи це пошук) написано в полі шляху.
        pub(super) written_place: RefCell<(String, bool)>,
        /// Робота, що зараз іде у фоні.
        pub(super) working: RefCell<Vec<Working>>,

        /// Останній пошук і знайдене; лишається під кнопкою, поки його не забудуть.
        pub(super) results: RefCell<Option<Rc<Results>>>,
        /// Чи на екрані знайдене, а не тека.
        pub(super) is_searching: Cell<bool>,
        /// Відкриті вікна, яким без колекції робити нічого.
        pub(super) collection_windows: RefCell<Vec<gtk::Window>>,
        pub(super) people_windows: PeopleWindows,
        /// Відкрите вікно пошуку.
        pub(super) search_window: RefCell<Option<Rc<SearchWindow>>>,
        /// З чим вікна пошуку й дублікатів були востаннє.
        pub(super) search_options: Cell<Option<SearchOptions>>,
        pub(super) duplicate_search: Cell<DuplicateSearch>,

        pub(super) can_paste_link: Cell<bool>,
        /// Скільки разів мінявся буфер обміну.
        pub(super) clipboard_changes: Cell<u32>,
        /// Чи заплановано оновлення рядка стану й чи змінилося виділене.
        pub(super) is_status_due: Cell<bool>,
        pub(super) is_selection_due: Cell<bool>,
        /// Підрахунок розміру виділеного, що йде зараз.
        pub(super) measuring: RefCell<Option<Arc<Cancel>>>,
        pub(super) refresh_timer: RefCell<Option<glib::SourceId>>,
        /// Тека, про яку саме зараз з'ясовується, чи щось у ній змінилося.
        pub(super) checked: RefCell<Option<String>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MainWindow {
        const NAME: &'static str = "CvMainWindow";
        type Type = super::MainWindow;
        type ParentType = gtk::ApplicationWindow;
    }

    impl ObjectImpl for MainWindow {}
    impl WidgetImpl for MainWindow {}

    impl WindowImpl for MainWindow {
        fn close_request(&self) -> glib::Propagation {
            self.obj().shut_down();
            self.parent_close_request()
        }
    }

    impl ApplicationWindowImpl for MainWindow {}
}

glib::wrapper! {
    /// Головне вікно: теки, файли в них і все, що з ними роблять.
    pub struct MainWindow(ObjectSubclass<imp::MainWindow>)
        @extends gtk::ApplicationWindow, gtk::Window, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Native,
            gtk::Root, gtk::ShortcutManager, gio::ActionGroup, gio::ActionMap;
}

impl MainWindow {
    /// Вікно з цими налаштуваннями, ще без теки.
    ///
    /// # Errors
    ///
    /// Система не дала створити потоки для мініатюр.
    pub fn new(startup: Startup) -> std::io::Result<Self> {
        let window: Self = glib::Object::builder()
            .property("title", "CollectionViewer")
            .property("default-width", 1200)
            .property("default-height", 800)
            .build();
        let imp = window.imp();
        let pictures = Rc::new(Pictures::new(Arc::clone(&imp.host))?);
        imp.settings.replace(Some(startup.settings));
        imp.settings_file.replace(startup.settings_file);

        let layout = layout::Layout::new(&pictures);
        window.set_child(Some(&layout.root));
        let _ = imp.layout.set(layout);
        let _ = imp.pictures.set(pictures);
        window.connect_bars();
        window.connect_commands();
        window.connect_files();
        window.connect_sidebar();
        window.connect_drag();
        window.connect_typing();
        window.connect_status();
        window.watch_clipboard();
        window.fill_sidebar();
        window.apply_settings();
        window.start_refreshing();
        Ok(window)
    }

    #[allow(clippy::expect_used)]
    fn layout(&self) -> &layout::Layout {
        self.imp().layout.get().expect("`new` sets the layout")
    }

    /// Звідки беруться значки й мініатюри.
    #[allow(clippy::expect_used)]
    fn pictures(&self) -> &Rc<Pictures> {
        let pictures = self.imp().pictures.get();
        pictures.expect("`new` sets the pictures")
    }

    /// Чинні налаштування.
    #[must_use]
    #[allow(clippy::expect_used)]
    pub fn settings(&self) -> std::cell::Ref<'_, Settings> {
        std::cell::Ref::map(self.imp().settings.borrow(), |settings| {
            settings.as_ref().expect("`new` sets the settings")
        })
    }

    /// Міняє налаштування й одразу записує їх: збій програми зміни вже не губить.
    fn change_settings(&self, change: impl FnOnce(&mut Settings)) {
        if let Some(settings) = &mut *self.imp().settings.borrow_mut() {
            change(settings);
        }
        self.save_settings();
    }

    /// Замінює налаштування: з діалогу вони діють одразу.
    pub fn set_settings(&self, settings: Settings) {
        let show_special = settings.show_special_folders != self.settings().show_special_folders;
        style::set_theme(settings.theme);
        self.change_settings(|own| *own = settings);
        self.apply_settings();
        self.start_refreshing();
        if show_special {
            self.fill_sidebar();
        }
        self.reload_fully();
    }

    /// Показує те, що в налаштуваннях стосується вигляду вікна. Теми тут немає: доки відкрито діалог
    /// налаштувань, на екрані та, яку вибрано в ньому.
    fn apply_settings(&self) {
        // Перемикачі, які тут міняються, самі пишуть у налаштування.
        let settings = self.settings().clone();
        let files = &self.layout().files;
        files.set_mode(settings.display_mode);
        files.set_icon_size(settings.icon_size);
        files.set_sorting(settings.sorting_mode, settings.sort_reversed);
        files.set_with_tags(settings.show_tags_in_names || self.collection().is_none());
        self.layout().show_display_mode(settings.display_mode);
        self.layout().show_sorting(settings.sort_reversed);
        self.change_action_state("sort", &settings.sorting_mode.name().to_variant());
        // Відкрита колекція займає все вікно.
        let collection = self.collection();
        let layout = self.layout();
        layout.sidebar_place.set_visible(collection.is_none());
        layout.show_collection(collection.is_some(), settings.show_tags_in_names);
        if let Some(collection) = collection {
            collection.set_with_hidden(settings.sync_hidden_files);
        }
        self.update_commands();
    }

    fn save_settings(&self) {
        let Some(file) = self.imp().settings_file.borrow().clone() else {
            return;
        };
        if let Err(error) = crate::config::save(&file, &self.settings()) {
            log::error!("Failed to save \"{}\": {error}", file.display());
        }
    }

    /// Виконує асинхронну роботу вікна.
    fn spawn(&self, work: impl AsyncFnOnce(Self) + 'static) {
        let window = self.clone();
        dialogs::spawn(self, async move { work(window).await });
    }

    /// Показує помилку й чекає, доки її закриють.
    async fn show_error(&self, text: &str) {
        dialogs::error(self.upcast_ref(), text).await;
    }

    /// Каже, чим скінчилася операція: про скасування — у рядку стану, де напис лишається до
    /// наступної роботи чи теки, а про помилки, якщо їх показують, — у вікні.
    async fn report_errors(&self, errors: &[Error], with_errors: bool) {
        let (cancelled, errors): (Vec<_>, Vec<_>) =
            errors.iter().partition(|error| error.is_cancelled());
        if let Some(cancelled) = cancelled.first() {
            self.layout().status.set_notice(&cancelled.to_string());
        }
        if with_errors && !errors.is_empty() {
            self.show_lines(errors.iter().map(ToString::to_string))
                .await;
        }
    }

    /// Показує помилки одним вікном: злиття великих тек може дати їх багато.
    async fn show_lines(&self, lines: impl ExactSizeIterator<Item = String>) {
        const MAX_SHOWN: usize = 10;
        let count = lines.len();
        let mut text = lines.take(MAX_SHOWN).collect::<Vec<_>>().join("\n");
        if count > MAX_SHOWN {
            let _ = write!(text, "\n…and {} more", count - MAX_SHOWN);
        }
        self.show_error(&text).await;
    }

    /// Час від часу показує, що змінилося в теці, якщо так кажуть налаштування. Попередній
    /// таймер спиняється.
    fn start_refreshing(&self) {
        self.stop_refreshing();
        let settings = self.settings();
        if !settings.automatic_refresh {
            return;
        }
        let interval = u64::try_from(settings.automatic_refresh_interval).unwrap_or(1000);
        let timer = glib::timeout_add_local(
            Duration::from_millis(interval),
            glib::clone!(
                #[weak(rename_to = window)]
                self,
                #[upgrade_or]
                glib::ControlFlow::Break,
                move || {
                    window.refresh_if_changed();
                    glib::ControlFlow::Continue
                }
            ),
        );
        drop(settings);
        self.imp().refresh_timer.replace(Some(timer));
    }

    fn stop_refreshing(&self) {
        if let Some(timer) = self.imp().refresh_timer.take() {
            timer.remove();
        }
    }

    /// Прощання: те, що вантажилося й робилося, спинено.
    fn shut_down(&self) {
        let imp = self.imp();
        self.stop_refreshing();
        self.cancel_loading();
        self.forget_search();
        // Недороблене має прибрати за собою, а крок, що вже йде, — записати свою зміну; але вихід
        // через них не зависає.
        let deadline = Instant::now() + CLOSE_TIMEOUT;
        self.stop_working(deadline);
        let host = Arc::clone(&imp.host);
        let (sender, closed) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            if let Err(error) = host.close() {
                log::error!("Failed to close the collection: {error}");
            }
            let _ = sender.send(());
        });
        let _ = closed.recv_timeout(deadline.saturating_duration_since(Instant::now()));
    }

    /// Відкрита колекція й черга до неї.
    #[must_use]
    pub fn host(&self) -> &Arc<Host> {
        &self.imp().host
    }
}

/// Скільки чекати під час виходу на роботу у фоні й на закриття колекції.
const CLOSE_TIMEOUT: Duration = Duration::from_secs(5);

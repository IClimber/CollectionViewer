//! Список файлів на екрані: рядками або плитками, з виділенням мишею й клавіатурою.
//!
//! Рядки є лише для того, що видно (і трохи навколо), і лише для них читається те, чого не
//! видно з назви: розмір, дата, значок і мініатюра.

use std::cell::Cell;
use std::rc::Rc;

use cv_core::settings::{DisplayMode, IconSize, SortBy};
use futures_util::future::{OptionFuture, join};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};

use super::model::FileModel;
use super::pictures::{Facts, Pictures};
use super::tiles::Tiles;
use super::{Entry, FileItem, file_list};
use crate::tokens::SIZE_ICON;
use crate::widgets::entry::{FileRow, FileTile, set_hidden_item, set_renamed_item};
use crate::widgets::{Picture, cancel_drag_with_escape, has_keyboard, point, spot};

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};
    use std::collections::HashMap;
    use std::rc::Rc;
    use std::sync::OnceLock;

    use gtk::glib::subclass::Signal;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{gdk, glib};

    use super::{DisplayMode, Facts, IconSize, Pictures};
    use crate::files::FileModel;
    use crate::files::rename::Renaming;
    use crate::files::tiles::{TileArea, Tiles};
    use crate::files::type_ahead::Typed;
    use crate::widgets::{entry::FileHeader, floating_hint, has_keyboard, message, stack};

    /// Показаний рядок і те, що для нього ще вантажиться.
    #[derive(Debug)]
    pub(super) struct Shown {
        pub(super) item: gtk::ListItem,
        pub(super) loading: glib::JoinHandle<()>,
        /// Прочитане з диска, за яким уточнено значок.
        pub(super) facts: Option<Facts>,
    }

    /// Куди прокрутити список, щойно він розкладеться.
    #[derive(Debug, Default, Clone, Copy)]
    pub(super) struct Placement {
        pub(super) offset: Option<f64>,
        /// Після цього показати виділене.
        pub(super) reveals_selected: bool,
        /// Ще й дати йому клавіатуру.
        pub(super) focus: bool,
    }

    #[derive(Debug)]
    pub struct FileView {
        pub(super) header: FileHeader,
        pub(super) message: gtk::Label,
        pub(in crate::files) scroller: gtk::ScrolledWindow,
        pub(in crate::files) hint: gtk::Label,
        pub(super) list: gtk::ListView,
        pub(super) grid: gtk::GridView,
        pub(super) tiles: TileArea,
        pub(in crate::files) mode: Cell<DisplayMode>,
        /// Чи показувати в назвах теги.
        pub(in crate::files) with_tags: Cell<bool>,
        /// Розмір плиток.
        pub(super) icon_size: Cell<IconSize>,
        /// Прокручене з Ctrl, чого ще замало на наступний розмір, у поділках коліщатка.
        pub(in crate::files) turned: Cell<f64>,
        pub(super) pictures: OnceCell<Rc<Pictures>>,
        /// Показане зараз, за віджетом усередині рядка.
        pub(super) shown: RefCell<HashMap<gtk::Widget, Shown>>,
        /// Виділення, яке натискання відклало до відпускання: рядок і чи з Ctrl.
        pub(super) deferred: Cell<Option<(u32, bool)>>,
        /// Останнє натискання: файл із кнопкою й час.
        pub(super) last_press: Cell<Option<((u32, u32), u32)>>,
        pub(super) click: gtk::GestureClick,
        pub(super) drag: gtk::DragSource,
        /// Кнопка, якою взялися за файли: коли перетягування почалося, GTK її вже не каже.
        pub(super) pressed_with: Cell<u32>,
        /// Кнопка, якою зараз тягнуть файли звідси.
        pub(super) dragged_with: Cell<Option<u32>>,
        pub(in crate::files) typed: Typed,
        pub(in crate::files) renaming: Renaming,
        pub(super) placement: Cell<Option<Placement>>,
    }

    impl Default for FileView {
        fn default() -> Self {
            let list = gtk::ListView::builder().css_classes(["files"]).build();
            let grid = gtk::GridView::builder()
                .css_classes(["files", "tiles"])
                .build();
            for widget in [list.upcast_ref::<gtk::Widget>(), grid.upcast_ref()] {
                widget.set_vexpand(true);
            }
            Self {
                header: FileHeader::default(),
                message: message("", &["info", "muted"]),
                scroller: gtk::ScrolledWindow::builder()
                    .hscrollbar_policy(gtk::PolicyType::Never)
                    .vexpand(true)
                    .build(),
                hint: floating_hint("", gtk::Align::End),
                tiles: TileArea::new(&grid, Tiles::files(IconSize::default())),
                list,
                grid,
                mode: Cell::new(DisplayMode::ListView),
                with_tags: Cell::new(true),
                icon_size: Cell::default(),
                turned: Cell::default(),
                pictures: OnceCell::new(),
                shown: RefCell::default(),
                deferred: Cell::new(None),
                last_press: Cell::new(None),
                click: gtk::GestureClick::builder()
                    .button(0)
                    .propagation_phase(gtk::PropagationPhase::Capture)
                    .build(),
                drag: gtk::DragSource::new(),
                pressed_with: Cell::new(0),
                dragged_with: Cell::new(None),
                typed: Typed::default(),
                renaming: Renaming::default(),
                placement: Cell::default(),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FileView {
        const NAME: &'static str = "CvFileView";
        type Type = super::FileView;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for FileView {
        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("open-entry").build(),
                    Signal::builder("show-menu")
                        .param_types([gdk::Rectangle::static_type()])
                        .build(),
                    Signal::builder("zoom")
                        .param_types([bool::static_type()])
                        .build(),
                ]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();
            let view = self.obj();
            view.set_orientation(gtk::Orientation::Vertical);

            self.message.set_visible(false);
            self.hint.set_visible(false);
            self.hint.add_css_class("type-ahead");
            let overlay = gtk::Overlay::builder().child(&self.scroller).build();
            // За краєм списку поля нової назви не видно.
            overlay.set_overflow(gtk::Overflow::Hidden);
            view.connect_name_field(&overlay);
            overlay.add_overlay(&self.hint);
            let header = stack(gtk::Orientation::Vertical, &["file-header-place"]);
            header.append(self.header.widget());
            view.append(&header);
            view.append(&self.message);
            view.append(&overlay);

            self.list
                .set_factory(Some(&view.factory(DisplayMode::ListView)));
            self.grid
                .set_factory(Some(&view.factory(DisplayMode::IconView)));
            view.connect_pointer();
            view.connect_drag();
            view.connect_wheel();
            view.watch_scrolling();
            self.show_list(None);
        }

        fn dispose(&self) {
            for (_, shown) in self.shown.take() {
                shown.loading.abort();
            }
        }
    }

    impl WidgetImpl for FileView {
        /// Клавіатура йде на виділений файл, а доки нічого не виділено — на сам список: файл із
        /// самою лише рамкою виглядав би наполовину виділеним. Стрілки GTK однаково рахує від
        /// файла, на якому вона була, і перша його виділяє.
        fn grab_focus(&self) -> bool {
            let view = self.obj();
            let Some(root) = view.root() else {
                return false;
            };
            let list = view.list();
            list.grab_focus();
            match view.main_selected(gtk::Bitset::minimum) {
                // Серед інших файлів той, який пам'ятає GTK, може бути й не виділеним.
                Some(selected) if view.focused_position() != Some(selected) => {
                    view.reveal(selected, true);
                }
                Some(_) => {}
                None => {
                    // Щойно показаний список ще не пам'ятає файла, від якого рахувати.
                    if view.focused_position().is_none() {
                        match view.first_on_screen() {
                            Some(first) => view.reveal(first, true),
                            None => {
                                list.child_focus(gtk::DirectionType::TabForward);
                            }
                        }
                    }
                    root.set_focus(Some(&list));
                }
            }
            true
        }

        /// Для Tab список — одна зупинка.
        fn focus(&self, direction: gtk::DirectionType) -> bool {
            match direction {
                gtk::DirectionType::TabForward | gtk::DirectionType::TabBackward => {
                    !has_keyboard(&*self.obj()) && self.obj().grab_focus()
                }
                _ => self.parent_focus(direction),
            }
        }
    }
    impl BoxImpl for FileView {}

    impl FileView {
        /// Показує список поточного вигляду. Інший від'єднано від моделі: інакше він тримав би
        /// власні рядки.
        pub(super) fn show_list(&self, model: Option<&FileModel>) {
            // Поле стояло над файлом попереднього списку.
            self.obj().close_name_field();
            self.list.set_model(None::<&gtk::NoSelection>);
            self.grid.set_model(None::<&gtk::NoSelection>);
            let is_list = self.mode.get() == DisplayMode::ListView;
            let child: &gtk::Widget = if is_list {
                self.list.upcast_ref()
            } else {
                self.tiles.upcast_ref()
            };
            if self.scroller.child().as_ref() != Some(child) {
                self.scroller.set_child(Some(child));
            }
            if is_list {
                self.list.set_model(model);
            } else {
                self.grid.set_model(model);
            }
            // Відкладене стосувалося попереднього списку.
            self.placement.take();
            // GTK скаже це аж тоді, коли список розкладеться, а прокрутку питають і до того.
            self.scroller.vadjustment().set_value(0.0);
            if let Some(place) = self.header.widget().parent() {
                place.set_visible(is_list);
            }
        }
    }
}

glib::wrapper! {
    /// Список файлів із заголовками стовпців, повідомленням і набраними літерами поверх.
    ///
    /// Сигнали: `open-entry` — двічі клацнули по файлу; `show-menu` — попросили контекстне меню
    /// біля цього місця (файл під ним уже виділено); `zoom` — попросили більші плитки або менші.
    pub struct FileView(ObjectSubclass<imp::FileView>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl FileView {
    /// Порожній список, що бере зображення з `pictures`.
    #[must_use]
    pub fn new(pictures: &Rc<Pictures>) -> Self {
        let view: Self = glib::Object::new();
        let _ = view.imp().pictures.set(Rc::clone(pictures));
        view
    }

    /// Файли, які зараз показано.
    #[must_use]
    pub fn model(&self) -> Option<FileModel> {
        let imp = self.imp();
        match imp.mode.get() {
            DisplayMode::ListView => imp.list.model(),
            DisplayMode::IconView => imp.grid.model(),
        }
        .and_downcast()
    }

    /// Показує інші файли з їхнім виділенням.
    pub fn set_model(&self, model: &FileModel) {
        self.keep_keyboard(|| self.imp().show_list(Some(model)));
    }

    /// Показує файли рядками чи плитками.
    pub fn set_mode(&self, mode: DisplayMode) {
        let model = self.model();
        if self.imp().mode.replace(mode) != mode {
            self.keep_keyboard(|| self.imp().show_list(model.as_ref()));
        }
    }

    /// Позначає стовпець, за яким упорядковано.
    pub fn set_sorting(&self, sorted_by: SortBy, is_reversed: bool) {
        self.imp().header.set_sorting(sorted_by, is_reversed);
    }

    /// Показує в назвах теги чи ховає їх.
    pub fn set_with_tags(&self, with_tags: bool) {
        if self.imp().with_tags.replace(with_tags) != with_tags {
            self.keep_keyboard(|| {
                self.close_name_field();
                for (cell, shown) in self.imp().shown.borrow().iter() {
                    if let Some(file) = shown.item.item().and_downcast::<FileItem>() {
                        self.fill(file.entry(), cell);
                    }
                }
            });
        }
    }

    /// Показує плитки такого розміру.
    pub fn set_icon_size(&self, size: IconSize) {
        let imp = self.imp();
        if imp.icon_size.replace(size) == size {
            return;
        }
        imp.tiles.set_tiles(Tiles::files(size));
        for (cell, shown) in imp.shown.borrow().iter() {
            let (Some(tile), Some(file)) = (
                cell.downcast_ref::<FileTile>(),
                shown.item.item().and_downcast::<FileItem>(),
            ) else {
                continue;
            };
            tile.set_size(size);
            // Мініатюра та сама для всіх розмірів, а значок у кожного свій.
            let picture = tile.picture();
            let has_icon = picture
                .paintable()
                .is_some_and(|paintable| !paintable.is::<gdk::Texture>());
            if has_icon && let Some(pictures) = imp.pictures.get() {
                let icon = pictures.icon(file.entry(), shown.facts.as_ref(), picture.side());
                picture.set_paintable(Some(icon));
            }
        }
    }

    /// Наново читає мініатюри й значки показаних файлів. Доки нові не готові, видно старі: інакше
    /// весь список мигнув би порожнім.
    pub fn refresh(&self) {
        for shown in self.imp().shown.borrow_mut().values_mut() {
            if let Some(file) = shown.item.item().and_downcast::<FileItem>() {
                shown.loading.abort();
                shown.loading = self.start_loading(&shown.item, file);
            }
        }
    }

    /// Рядок із повідомленням над списком; порожній не показується.
    pub fn show_message(&self, text: &str) {
        crate::widgets::show_text(&self.imp().message, text);
    }

    /// Список, який зараз показано.
    #[must_use]
    pub fn list(&self) -> gtk::Widget {
        let imp = self.imp();
        match imp.mode.get() {
            DisplayMode::ListView => imp.list.clone().upcast(),
            DisplayMode::IconView => imp.grid.clone().upcast(),
        }
    }

    /// Виділений рядок, у якого клавіатура, а якщо вона деінде — той, який `other` вибере серед
    /// виділених.
    pub(crate) fn main_selected(&self, other: fn(&gtk::Bitset) -> u32) -> Option<u32> {
        let selected = self.model()?.selected_positions();
        self.focused_position()
            .filter(|position| selected.contains(*position))
            .or_else(|| (!selected.is_empty()).then(|| other(&selected)))
    }

    /// Прокручує до рядка; `focus` дає йому клавіатуру.
    pub fn reveal(&self, position: u32, focus: bool) {
        let imp = self.imp();
        let flags = if focus {
            gtk::ListScrollFlags::FOCUS
        } else {
            gtk::ListScrollFlags::NONE
        };
        // GTK вважає номер за списком помилкою програми.
        if self.model().is_none_or(|model| position >= model.n_items()) {
            return;
        }
        match imp.mode.get() {
            DisplayMode::ListView => imp.list.scroll_to(position, flags, None),
            DisplayMode::IconView => imp.grid.scroll_to(position, flags, None),
        }
    }

    /// Виділяє лише цей рядок, прокручує до нього й дає йому клавіатуру: далі стрілки рахують
    /// від нього.
    pub fn select_only(&self, position: u32) {
        self.select_by_rules(position, false, false);
        self.reveal(position, true);
    }

    /// Те саме в щойно зміненому списку.
    pub(crate) fn select_in_changed(&self, position: u32) {
        self.select_by_rules(position, false, false);
        self.reveal_selected(true);
    }

    /// Показує виділене, коли змінений список розкладеться: доти GTK не знає, де нові рядки, і
    /// прокрутив би навмання.
    pub(crate) fn reveal_selected(&self, focus: bool) {
        self.place(|placement| {
            placement.reveals_selected = true;
            placement.focus |= focus;
        });
    }

    /// Виділення за правилами GTK, із пам'яттю про рядок, від якого тягнеться проміжок.
    fn select_by_rules(&self, position: u32, modify: bool, extend: bool) {
        let arguments = (position, modify, extend).to_variant();
        if let Err(error) = self
            .list()
            .activate_action("list.select-item", Some(&arguments))
        {
            log::warn!("Failed to select an item: {error}");
        }
    }

    /// Міняє файли, лишаючи клавіатуру в списку чи в полі нової назви: коли рядок, у якому вона
    /// була, зникає, GTK віддає її сусідньому файлу або першій кнопці вікна.
    pub(crate) fn keep_keyboard(&self, change: impl FnOnce()) {
        let had_keyboard = has_keyboard(self);
        // На невиділений файл її перевели навмисно, з Ctrl.
        let is_moved_apart = self
            .model()
            .zip(self.focused_position())
            .is_some_and(|(model, position)| !model.is_selected(position));
        change();
        self.follow_renamed();
        let is_renaming = self.renamed_position().is_some();
        if had_keyboard && !is_renaming && !(is_moved_apart && has_keyboard(self)) {
            self.grab_focus();
        }
    }

    /// Знімає виділення разом із рамкою клавіатури: вона переходить до самого списку.
    pub(crate) fn unselect(&self) {
        if let Some(model) = self.model() {
            model.unselect_all();
        }
        self.grab_focus();
    }

    /// Рядок, у якого зараз клавіатура: сам файл чи поле його нової назви.
    #[must_use]
    pub fn focused_position(&self) -> Option<u32> {
        if has_keyboard(self.name_field()) {
            return self.renamed_position();
        }
        let focus = self.root()?.focus()?;
        let cell = focus.first_child().unwrap_or(focus);
        self.position_of_cell(&cell)
    }

    /// Перший файл на екрані, якщо можна — видний цілком: щоб дати йому клавіатуру, GTK не
    /// прокручує. Доки список не розкладено, такого немає.
    pub(crate) fn first_on_screen(&self) -> Option<u32> {
        let scroller = &self.imp().scroller;
        let area = scroller.compute_bounds(scroller)?;
        let shown = self.imp().shown.borrow();
        shown
            .keys()
            // Рядок поза екраном GTK ховає, лишаючи йому старе місце.
            .filter(|cell| cell.is_mapped())
            .filter_map(|cell| {
                let row = cell.parent()?.compute_bounds(scroller)?;
                let is_cut = !area.contains_rect(&row);
                Some((is_cut, self.position_of_cell(cell)?))
            })
            .min()
            .map(|(_, position)| position)
    }

    /// Віджет файла під цією точкою списку.
    fn cell_at(&self, x: f64, y: f64) -> Option<gtk::Widget> {
        let picked = self.list().pick(x, y, gtk::PickFlags::DEFAULT)?;
        let shown = self.imp().shown.borrow();
        std::iter::successors(Some(picked), gtk::Widget::parent)
            .find(|widget| shown.contains_key(widget))
    }

    fn position_of_cell(&self, cell: &gtk::Widget) -> Option<u32> {
        let shown = self.imp().shown.borrow();
        let position = shown.get(cell)?.item.position();
        (position != gtk::INVALID_LIST_POSITION).then_some(position)
    }

    /// Показаний віджет файла в цьому рядку.
    pub(super) fn cell_of(&self, position: u32) -> Option<gtk::Widget> {
        let shown = self.imp().shown.borrow();
        shown
            .keys()
            .find(|cell| self.position_of_cell(cell) == Some(position))
            .cloned()
    }

    /// Ховає назву файла, який перейменовують, і показує решту.
    pub(super) fn mark_renamed(&self) {
        let renamed = self.renamed_position();
        for (cell, shown) in self.imp().shown.borrow().iter() {
            set_renamed_item(cell, renamed == Some(shown.item.position()));
        }
    }

    /// Де зараз прокрутка або де вона буде, щойно список розкладеться.
    #[must_use]
    pub fn scroll_offset(&self) -> f64 {
        let placement = self.imp().placement.get();
        placement
            .and_then(|placement| placement.offset)
            .unwrap_or_else(|| self.imp().scroller.vadjustment().value())
    }

    /// Прокручує туди, де була прокрутка, коли список уже розкладеться з новим вмістом.
    pub fn restore_scroll(&self, offset: f64) {
        self.place(|placement| placement.offset = Some(offset));
    }

    /// Лишає прокрутку там, де вона є, хоч би що змінилося до наступного кадру.
    pub(crate) fn keep_scroll(&self) {
        self.restore_scroll(self.scroll_offset());
    }

    /// Прокручує туди ж, але виділене лишається на екрані, навіть якщо список відтоді змінився.
    pub(crate) fn return_to_scroll(&self, offset: f64) {
        self.restore_scroll(offset);
        self.reveal_selected(false);
    }

    /// Доповнює те, що станеться, щойно список розкладеться. Кадр малюється вже після цього, тож
    /// проміжного стану не видно.
    fn place(&self, change: impl FnOnce(&mut imp::Placement)) {
        let waiting = self.imp().placement.get();
        let mut placement = waiting.unwrap_or_default();
        change(&mut placement);
        self.imp().placement.set(Some(placement));
        if waiting.is_some() {
            return;
        }
        self.add_tick_callback(|view, clock| {
            let handler = Rc::new(Cell::new(None));
            handler.set(Some(clock.connect_layout(glib::clone!(
                #[weak]
                view,
                #[strong]
                handler,
                move |clock| {
                    if let Some(handler) = handler.take() {
                        clock.disconnect(handler);
                        view.apply_placement();
                    }
                }
            ))));
            clock.request_phase(gdk::FrameClockPhase::LAYOUT);
            glib::ControlFlow::Break
        });
    }

    fn apply_placement(&self) {
        let Some(placement) = self.imp().placement.take() else {
            return;
        };
        if let Some(offset) = placement.offset {
            self.imp().scroller.vadjustment().set_value(offset);
        }
        if placement.reveals_selected
            && let Some(selected) = self.main_selected(gtk::Bitset::minimum)
        {
            self.reveal(selected, placement.focus);
        }
    }

    fn factory(&self, mode: DisplayMode) -> gtk::SignalListItemFactory {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            match mode {
                DisplayMode::ListView => item.set_child(Some(&FileRow::default())),
                DisplayMode::IconView => item.set_child(Some(&FileTile::default())),
            }
        });
        factory.connect_bind(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, item| {
                if let Some(item) = item.downcast_ref() {
                    view.bind(item);
                }
            }
        ));
        factory.connect_unbind(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, item| {
                if let Some(item) = item.downcast_ref() {
                    view.unbind(item);
                }
            }
        ));
        factory
    }

    fn bind(&self, item: &gtk::ListItem) {
        let (Some(file), Some(cell)) = (item.item().and_downcast::<FileItem>(), item.child())
        else {
            return;
        };
        if let Some(tile) = cell.downcast_ref::<FileTile>() {
            tile.set_size(self.imp().icon_size.get());
        }
        let entry = file.entry();
        self.fill(entry, &cell);
        if !Pictures::has_thumbnail(entry)
            && let (Some(picture), Some(pictures)) = (picture_of(&cell), self.imp().pictures.get())
        {
            picture.set_paintable(Some(pictures.icon(entry, None, picture.side())));
        }
        set_renamed_item(&cell, self.renamed_position() == Some(item.position()));
        let shown = imp::Shown {
            item: item.clone(),
            loading: self.start_loading(item, file),
            facts: None,
        };
        self.imp().shown.borrow_mut().insert(cell, shown);
    }

    fn start_loading(&self, item: &gtk::ListItem, file: FileItem) -> glib::JoinHandle<()> {
        glib::spawn_future_local(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[weak]
            item,
            async move { view.load(&item, &file).await }
        ))
    }

    fn unbind(&self, item: &gtk::ListItem) {
        let Some(cell) = item.child() else {
            return;
        };
        if let Some(shown) = self.imp().shown.borrow_mut().remove(&cell) {
            shown.loading.abort();
        }
        if let Some(picture) = picture_of(&cell) {
            picture.set_paintable(None);
        }
    }

    /// Показує те, що відомо й без диска, крім зображення.
    fn fill(&self, entry: &Entry, cell: &gtk::Widget) {
        let name = self.shown_name(entry);
        if let Some(row) = cell.downcast_ref::<FileRow>() {
            row.set_name(&name);
            Self::fill_details(entry, row);
        } else if let Some(tile) = cell.downcast_ref::<FileTile>() {
            tile.set_name(&name);
        }
        set_hidden_item(cell, entry.is_hidden());
        if let Some(picture) = picture_of(cell) {
            picture.set_link(entry.is_link());
        }
    }

    fn fill_details(entry: &Entry, row: &FileRow) {
        let (modified, size) = entry
            .known_details()
            .map_or_else(Default::default, |details| {
                let size = if entry.is_directory() {
                    String::new()
                } else {
                    cv_core::size::format(details.size)
                };
                (crate::time::short(details.modified), size)
            });
        row.set_details(&modified, &entry.kind(), &size);
    }

    /// Дочитує з диска решту.
    async fn load(&self, item: &gtk::ListItem, file: &FileItem) {
        let (Some(pictures), Some(cell)) = (self.imp().pictures.get(), item.child()) else {
            return;
        };
        let Some(picture) = picture_of(&cell) else {
            return;
        };
        let entry = file.entry();
        let position = item.position();
        let row = cell.downcast_ref::<FileRow>();
        let has_thumbnail = Pictures::has_thumbnail(entry);
        // Плитка даних не показує, але за ними видно, що файл змінили і мініатюра вже не та.
        let has_use_for_details = row.is_some() || has_thumbnail;
        let needs_details = has_use_for_details && entry.known_details().is_none();
        let needs_icon = !has_thumbnail && !entry.is_directory();

        // Замовляється все одразу, і ніщо не чекає на інше: потоки в них різні.
        let facts = (needs_details || needs_icon).then(|| pictures.facts(entry, position));
        let thumbnail = has_thumbnail.then(|| pictures.thumbnail(entry, position));
        let show_facts = async {
            let Some(facts) = OptionFuture::from(facts).await.flatten() else {
                return;
            };
            entry.set_details(facts.details);
            if let Some(model) = self.model() {
                model.set_details(item.position(), entry, facts.details);
            }
            if let Some(row) = row {
                Self::fill_details(entry, row);
            }
            if needs_icon {
                let icon = pictures.icon(entry, Some(&facts), picture.side());
                picture.set_paintable(Some(icon));
                if let Some(shown) = self.imp().shown.borrow_mut().get_mut(&cell) {
                    shown.facts = Some(facts);
                }
            }
        };
        let show_thumbnail = async {
            let Some(thumbnail) = OptionFuture::from(thumbnail).await else {
                return;
            };
            picture.set_paintable(Some(
                thumbnail.map_or_else(|| pictures.icon(entry, None, picture.side()), Cast::upcast),
            ));
        };
        join(show_facts, show_thumbnail).await;
    }

    /// Показані файли, час і розмір яких уже відомі, і їхні рядки: за ними видно, чи відтоді
    /// файли змінили.
    pub(crate) fn shown_entries(&self) -> Vec<(u32, Entry)> {
        let shown = self.imp().shown.borrow();
        shown
            .values()
            .filter_map(|shown| {
                let file = shown.item.item().and_downcast::<FileItem>()?;
                let entry = file.entry();
                entry.known_details()?;
                Some((shown.item.position(), entry.clone()))
            })
            .collect()
    }

    /// Каже завантажувачу, що зараз посередині екрана.
    fn watch_scrolling(&self) {
        let adjustment = self.imp().scroller.vadjustment();
        for signal in ["value-changed", "changed"] {
            adjustment.connect_local(
                signal,
                false,
                glib::clone!(
                    #[weak(rename_to = view)]
                    self,
                    #[upgrade_or]
                    None,
                    move |_| {
                        view.look_at_centre();
                        None
                    }
                ),
            );
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn look_at_centre(&self) {
        let imp = self.imp();
        let (Some(pictures), Some(model)) = (imp.pictures.get(), self.model()) else {
            return;
        };
        let adjustment = imp.scroller.vadjustment();
        let whole = adjustment.upper();
        if whole > 0.0 {
            let part = (adjustment.value() + adjustment.page_size() / 2.0) / whole;
            pictures.look_at((part * f64::from(model.n_items())) as u32);
        }
    }

    /// Клацання списку вирішує програма, а не GTK: натиснуте на виділеному може бути початком
    /// перетягування, і тоді виділення має лишитися.
    fn connect_pointer(&self) {
        let imp = self.imp();
        // Жест один на обидва списки: він на прокрутці, а смуга прокрутки бере своє сама.
        imp.scroller.add_controller(imp.click.clone());
        imp.click.connect_pressed(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |click, _, x, y| view.press(click, x, y)
        ));
        imp.click.connect_released(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |click, _, x, y| view.release(click, x, y)
        ));
        imp.click.connect_cancel(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, _| view.imp().deferred.set(None)
        ));
    }

    /// Файли тягнуть звідси будь-якою з двох кнопок; тягнеться все виділене.
    fn connect_drag(&self) {
        let imp = self.imp();
        let source = &imp.drag;
        source.set_button(0);
        source.set_actions(gdk::DragAction::COPY | gdk::DragAction::MOVE);
        source.set_propagation_phase(gtk::PropagationPhase::Capture);
        // Картинка порожня: справжня закрила б теку під вказівником і підказку, що з файлами станеться.
        // Якщо не задати жодної, GTK візьме свою.
        source.set_icon(Some(&gdk::Paintable::new_empty(1, 1)), 0, 0);
        source.connect_prepare(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[upgrade_or]
            None,
            move |source, x, y| view.prepare_drag(source, x, y)
        ));
        source.connect_drag_begin(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, _| {
                view.imp()
                    .dragged_with
                    .set(Some(view.imp().pressed_with.get()));
                // Те, що під мишею, почали тягнути: виділення лишається, як було.
                view.imp().deferred.set(None);
            }
        ));
        source.connect_drag_end(glib::clone!(
            #[weak(rename_to = view)]
            self,
            move |_, _, _| view.imp().dragged_with.set(None)
        ));
        cancel_drag_with_escape(source);
        imp.scroller.add_controller(source.clone());
        source.group_with(&imp.click);
    }

    fn prepare_drag(
        &self,
        source: &gtk::DragSource,
        x: f64,
        y: f64,
    ) -> Option<gdk::ContentProvider> {
        let button = source.current_button();
        if button != gdk::BUTTON_PRIMARY && button != gdk::BUTTON_SECONDARY {
            return None;
        }
        self.entry_under(x, y)?;
        let selected = self.model()?.selected_entries();
        if selected.is_empty() {
            return None;
        }
        self.imp().pressed_with.set(button);
        Some(gdk::ContentProvider::for_value(
            &file_list(&selected).to_value(),
        ))
    }

    /// Якою кнопкою миші звідси зараз тягнуть файли; `None` — не тягнуть.
    pub(crate) fn dragged_with(&self) -> Option<u32> {
        self.imp().dragged_with.get()
    }

    /// Файл і його віджет під цією точкою прокрутки.
    pub(crate) fn entry_under(&self, x: f64, y: f64) -> Option<(Entry, gtk::Widget)> {
        let (x, y) = self.in_list(x, y)?;
        let cell = self.cell_at(x, y)?;
        let entry = self.model()?.entry(self.position_of_cell(&cell)?)?;
        Some((entry, cell))
    }

    /// Точка прокрутки в координатах списку.
    fn in_list(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let scroller = &self.imp().scroller;
        let point = scroller.compute_point(&self.list(), &point(x, y))?;
        Some((f64::from(point.x()), f64::from(point.y())))
    }

    /// Чи це друге натискання поспіль на тому самому файлі. Жест GTK рахує їх і сам, але збивається,
    /// коли щойно клацнули деінде.
    fn is_double_press(&self, click: &gtk::GestureClick, position: u32) -> bool {
        let time = click.current_event_time();
        let this = (position, click.current_button());
        let limit = u32::try_from(self.settings().gtk_double_click_time()).unwrap_or(0);
        let last_press = &self.imp().last_press;
        let is_double = last_press
            .take()
            .is_some_and(|(last, at)| last == this && time.wrapping_sub(at) <= limit);
        if !is_double {
            last_press.set(Some((this, time)));
        }
        is_double
    }

    fn press(&self, click: &gtk::GestureClick, x: f64, y: f64) {
        let button = click.current_button();
        if button != gdk::BUTTON_PRIMARY && button != gdk::BUTTON_SECONDARY {
            return;
        }
        // Повзунок лежить поверх списку: клацання по ньому — його.
        let is_on_scrollbar = self
            .imp()
            .scroller
            .pick(x, y, gtk::PickFlags::DEFAULT)
            .and_then(|picked| picked.ancestor(gtk::Scrollbar::static_type()))
            .is_some();
        if is_on_scrollbar {
            return;
        }
        let (Some((x, y)), Some(model)) = (self.in_list(x, y), self.model()) else {
            return;
        };
        click.set_state(gtk::EventSequenceState::Claimed);
        self.imp().deferred.set(None);

        let cell = self.cell_at(x, y);
        let position = cell.as_ref().and_then(|cell| self.position_of_cell(cell));
        let Some(position) = position else {
            self.imp().last_press.set(None);
            self.unselect();
            return;
        };
        let is_double = self.is_double_press(click, position);
        let keys = click.current_event_state();
        let (modify, extend) = (
            keys.contains(gdk::ModifierType::CONTROL_MASK),
            keys.contains(gdk::ModifierType::SHIFT_MASK),
        );
        if let Some(row) = cell.and_then(|cell| cell.parent()) {
            row.grab_focus();
        }
        if button == gdk::BUTTON_SECONDARY {
            if !model.is_selected(position) {
                self.select_by_rules(position, false, false);
            }
        } else if is_double && !modify && !extend {
            self.select_by_rules(position, false, false);
            self.emit_by_name::<()>("open-entry", &[]);
        } else if model.is_selected(position) && !extend {
            self.imp().deferred.set(Some((position, modify)));
        } else {
            self.select_by_rules(position, modify, extend);
        }
    }

    fn release(&self, click: &gtk::GestureClick, x: f64, y: f64) {
        if click.current_button() == gdk::BUTTON_SECONDARY {
            self.emit_by_name::<()>("show-menu", &[&self.menu_place(&self.area(), x, y)]);
        } else if let Some((position, modify)) = self.imp().deferred.take() {
            self.select_by_rules(position, modify, false);
        }
    }

    /// Двічі клацнули по файлу.
    pub fn connect_open_entry(&self, handler: impl Fn(&Self) + 'static) {
        self.connect_closure(
            "open-entry",
            false,
            glib::closure_local!(move |view: &Self| handler(view)),
        );
    }

    /// Просять контекстне меню виділеного (або самої теки, якщо нічого не виділено).
    pub fn connect_show_menu(&self, handler: impl Fn(&Self, &gdk::Rectangle) + 'static) {
        self.connect_closure(
            "show-menu",
            false,
            glib::closure_local!(move |view: &Self, place: gdk::Rectangle| handler(view, &place)),
        );
    }

    /// Де меню, викликане з клавіатури: біля виділеного файла або на початку списку.
    #[must_use]
    pub fn keyboard_menu_place(&self) -> gdk::Rectangle {
        let cell = self
            .main_selected(gtk::Bitset::maximum)
            .and_then(|position| self.cell_of(position));
        let inside = f64::from(SIZE_ICON);
        match cell {
            Some(cell) => self.menu_place(&cell, inside, inside),
            None => self.menu_place(&self.area(), 0.0, 0.0),
        }
    }

    /// Точка віджета як місце меню.
    pub(crate) fn menu_place(&self, widget: &gtk::Widget, x: f64, y: f64) -> gdk::Rectangle {
        widget.compute_point(self, &point(x, y)).map_or_else(
            || spot(0.0, 0.0),
            |place| spot(place.x().into(), place.y().into()),
        )
    }

    /// Те, над чим видно файли: на нього їх і кидають.
    #[must_use]
    pub fn area(&self) -> gtk::Widget {
        self.imp().scroller.clone().upcast()
    }
}

/// Місце під зображення в рядку чи плитці; значок займає його все.
fn picture_of(cell: &gtk::Widget) -> Option<Picture> {
    if let Some(row) = cell.downcast_ref::<FileRow>() {
        Some(row.picture().clone())
    } else {
        Some(cell.downcast_ref::<FileTile>()?.picture().clone())
    }
}

/// Місце назви в рядку чи плитці.
pub(super) fn name_of(cell: &gtk::Widget) -> Option<gtk::Inscription> {
    if let Some(row) = cell.downcast_ref::<FileRow>() {
        Some(row.name().clone())
    } else {
        Some(cell.downcast_ref::<FileTile>()?.name().clone())
    }
}

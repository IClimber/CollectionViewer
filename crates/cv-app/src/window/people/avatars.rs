//! Список аватарок: люди, обличчя, пропозиції.
//!
//! Облич без людини можуть бути сотні тисяч, тож віджети є лише для показаних, і лише для них
//! читаються аватарки.

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::fmt::Debug;
use std::hash::Hash;
use std::rc::Rc;

use gtk::prelude::*;
use gtk::{gdk, gio, glib};

use crate::files::Pictures;
use crate::files::model;
use crate::files::tiles::{TileArea, Tiles};
use crate::widgets::{Picture, cancel_drag_with_escape, spot};

/// Рядок чи плитка списку.
pub(super) trait Row: Clone + PartialEq + Debug + 'static {
    /// Чим рядки відрізняються: після зміни решти рядок лишається тим самим.
    type Key: Copy + Eq + Hash + Debug;
    /// Віджети, у яких його показано.
    type Cell: RowCell;

    fn key(&self) -> Self::Key;

    /// Обличчя на аватарці.
    fn face(&self) -> i64;

    /// Показує все, крім аватарки.
    fn show(&self, cell: &Self::Cell);
}

/// Віджети рядка.
pub(super) trait RowCell: Default + Debug + 'static {
    fn widget(&self) -> &gtk::Widget;
    fn avatar(&self) -> &Picture;
}

/// Аватарка обличчя, яка читається у фоні.
#[derive(Debug)]
pub(super) struct Avatar {
    picture: Picture,
    face: Cell<Option<i64>>,
    loading: RefCell<Option<glib::JoinHandle<()>>>,
}

impl Avatar {
    pub(super) fn new(picture: &Picture) -> Self {
        Self {
            picture: picture.clone(),
            face: Cell::new(None),
            loading: RefCell::default(),
        }
    }

    pub(super) fn show(&self, face: i64, pictures: &Pictures) {
        if self.face.get() == Some(face) {
            return;
        }
        self.clear();
        self.face.set(Some(face));
        let (request, picture) = (pictures.avatar(face), self.picture.clone());
        self.loading
            .replace(Some(glib::spawn_future_local(async move {
                picture.set_paintable(request.await.map(Cast::upcast));
            })));
    }

    /// Прибирає обличчя; те, що ще читається, вже не з'явиться.
    fn clear(&self) {
        if let Some(loading) = self.loading.take() {
            loading.abort();
        }
        self.face.set(None);
        self.picture.set_paintable(None);
    }
}

/// Показаний рядок.
#[derive(Debug)]
struct Slot<T: Row> {
    item: gtk::ListItem,
    cell: T::Cell,
    avatar: Avatar,
}

#[derive(Debug)]
enum View {
    Grid(gtk::GridView),
    List(gtk::ListView),
}

/// Список, у якому можна вибрати один рядок чи скільки завгодно.
#[derive(Debug)]
pub(super) struct Avatars<T: Row> {
    place: gtk::ScrolledWindow,
    view: View,
    store: gio::ListStore,
    selection: gtk::SelectionModel,
    pictures: Rc<Pictures>,
    slots: RefCell<HashMap<gtk::Widget, Rc<Slot<T>>>>,
    /// Показані рядки за тим, що в них.
    shown: RefCell<HashMap<T::Key, Rc<Slot<T>>>>,
    prepare: OnceCell<Prepare<T>>,
}

/// Що зробити з новими віджетами рядка, перш ніж показати в них перший.
struct Prepare<T: Row>(PrepareCell<<T as Row>::Cell>);

type PrepareCell<C> = Box<dyn Fn(&C)>;

impl<T: Row> Debug for Prepare<T> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Prepare")
    }
}

impl<T: Row> Avatars<T> {
    /// Плитки, з яких можна вибрати скільки завгодно.
    pub(super) fn grid(classes: &[&str], tiles: Tiles, pictures: &Rc<Pictures>) -> Rc<Self> {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::MultiSelection::new(Some(store.clone()));
        let grid = gtk::GridView::builder()
            .css_classes(classes.to_vec())
            .model(&selection)
            .build();
        let area = TileArea::new(&grid, tiles);
        let view = View::Grid(grid);
        Self::of(view, area.upcast_ref(), store, selection.upcast(), pictures)
    }

    /// Рядки, з яких вибирають один.
    pub(super) fn list(classes: &[&str], pictures: &Rc<Pictures>) -> Rc<Self> {
        let store = gio::ListStore::new::<glib::BoxedAnyObject>();
        let selection = gtk::SingleSelection::new(None::<gio::ListStore>);
        selection.set_autoselect(false);
        selection.set_model(Some(&store));
        let list = gtk::ListView::builder()
            .css_classes(classes.to_vec())
            .model(&selection)
            .build();
        let view = View::List(list.clone());
        Self::of(view, list.upcast_ref(), store, selection.upcast(), pictures)
    }

    fn of(
        view: View,
        content: &gtk::Widget,
        store: gio::ListStore,
        selection: gtk::SelectionModel,
        pictures: &Rc<Pictures>,
    ) -> Rc<Self> {
        let avatars = Rc::new(Self {
            place: gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .vexpand(true)
                .hexpand(true)
                .child(content)
                .build(),
            view,
            store,
            selection,
            pictures: Rc::clone(pictures),
            slots: RefCell::default(),
            shown: RefCell::default(),
            prepare: OnceCell::new(),
        });
        let factory = avatars.factory();
        match &avatars.view {
            View::Grid(grid) => grid.set_factory(Some(&factory)),
            View::List(list) => list.set_factory(Some(&factory)),
        }
        avatars
    }

    fn factory(self: &Rc<Self>) -> gtk::SignalListItemFactory {
        let factory = gtk::SignalListItemFactory::new();
        factory.connect_setup(glib::clone!(
            #[weak(rename_to = avatars)]
            self,
            move |_, item| {
                if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
                    avatars.set_up(item);
                }
            }
        ));
        factory.connect_bind(glib::clone!(
            #[weak(rename_to = avatars)]
            self,
            move |_, item| {
                if let Some(slot) = avatars.slot_of(item) {
                    avatars.bind(&slot);
                }
            }
        ));
        factory.connect_unbind(glib::clone!(
            #[weak(rename_to = avatars)]
            self,
            move |_, item| {
                if let Some(slot) = avatars.slot_of(item) {
                    avatars.unbind(&slot);
                }
            }
        ));
        factory.connect_teardown(glib::clone!(
            #[weak(rename_to = avatars)]
            self,
            move |_, item| {
                if let Some(slot) = avatars.slot_of(item) {
                    avatars.slots.borrow_mut().remove(slot.cell.widget());
                }
            }
        ));
        factory
    }

    fn set_up(&self, item: &gtk::ListItem) {
        let cell = T::Cell::default();
        if let Some(Prepare(prepare)) = self.prepare.get() {
            prepare(&cell);
        }
        let widget = cell.widget().clone();
        item.set_child(Some(&widget));
        let slot = Slot {
            item: item.clone(),
            avatar: Avatar::new(cell.avatar()),
            cell,
        };
        self.slots.borrow_mut().insert(widget, Rc::new(slot));
    }

    /// Під'єднує кнопки рядків: `prepare` дістає нові віджети раз, а який у них зараз рядок,
    /// каже [`Avatars::row_with`].
    pub(super) fn connect_cells(&self, prepare: impl Fn(&T::Cell) + 'static) {
        let _ = self.prepare.set(Prepare(Box::new(prepare)));
    }

    fn slot_of(&self, item: &glib::Object) -> Option<Rc<Slot<T>>> {
        let child = item.downcast_ref::<gtk::ListItem>()?.child()?;
        self.slots.borrow().get(&child).cloned()
    }

    fn bind(&self, slot: &Rc<Slot<T>>) {
        if let Some(row) = row_in::<T>(slot.item.item()) {
            self.shown.borrow_mut().insert(row.key(), Rc::clone(slot));
            self.show(slot, &row);
        }
    }

    fn unbind(&self, slot: &Rc<Slot<T>>) {
        if let Some(row) = row_in::<T>(slot.item.item()) {
            let mut shown = self.shown.borrow_mut();
            // Рядок міг уже перейти в інші віджети.
            if shown
                .get(&row.key())
                .is_some_and(|other| Rc::ptr_eq(other, slot))
            {
                shown.remove(&row.key());
            }
        }
        slot.avatar.clear();
    }

    fn show(&self, slot: &Slot<T>, row: &T) {
        row.show(&slot.cell);
        slot.avatar.show(row.face(), &self.pictures);
    }

    /// Прокрутка, у якій лежить список.
    pub(super) fn widget(&self) -> &gtk::ScrolledWindow {
        &self.place
    }

    /// Сам список.
    pub(super) fn view(&self) -> &gtk::Widget {
        match &self.view {
            View::Grid(grid) => grid.upcast_ref(),
            View::List(list) => list.upcast_ref(),
        }
    }

    // ---- Рядки ----

    /// Показує інші рядки. Ті, що були й раніше, лишаються виділеними, де б тепер не стояли.
    pub(super) fn set(&self, rows: Vec<T>) {
        let old: Vec<glib::BoxedAnyObject> = self.store.iter().filter_map(Result::ok).collect();
        let known: HashMap<T::Key, &glib::BoxedAnyObject> = old
            .iter()
            .map(|item| (item.borrow::<T>().key(), item))
            .collect();
        let new: Vec<glib::BoxedAnyObject> = rows
            .into_iter()
            .map(|row| {
                let Some(&item) = known.get(&row.key()) else {
                    return glib::BoxedAnyObject::new(row);
                };
                self.update(item, &row);
                item.clone()
            })
            .collect();

        let same = |(old, new): &(&glib::BoxedAnyObject, &glib::BoxedAnyObject)| old == new;
        let before = old.iter().zip(&new).take_while(same).count();
        let after = old[before..]
            .iter()
            .rev()
            .zip(new[before..].iter().rev())
            .take_while(same)
            .count();
        let removed = old.len() - before - after;
        let added = &new[before..new.len() - after];
        if removed > 0 || !added.is_empty() {
            self.store
                .splice(model::position(before), model::position(removed), added);
        }
    }

    /// Той самий рядок із новими даними.
    fn update(&self, item: &glib::BoxedAnyObject, row: &T) {
        if *item.borrow::<T>() == *row {
            return;
        }
        item.replace(row.clone());
        let slot = self.shown.borrow().get(&row.key()).cloned();
        if let Some(slot) = slot {
            self.show(&slot, row);
        }
    }

    pub(super) fn len(&self) -> u32 {
        self.store.n_items()
    }

    pub(super) fn at(&self, position: u32) -> Option<T> {
        row_in(self.store.item(position))
    }

    /// Що в рядках, по порядку.
    pub(super) fn keys(&self) -> impl Iterator<Item = T::Key> {
        self.store
            .iter::<glib::BoxedAnyObject>()
            .filter_map(Result::ok)
            .map(|item| item.borrow::<T>().key())
    }

    pub(super) fn position_of(&self, key: T::Key) -> Option<u32> {
        self.keys()
            .position(|other| other == key)
            .map(model::position)
    }

    /// Рядок, у якому лежить цей віджет.
    pub(super) fn row_with(&self, widget: &gtk::Widget) -> Option<T> {
        row_in(self.slot_with(widget)?.item.item())
    }

    fn slot_with(&self, widget: &gtk::Widget) -> Option<Rc<Slot<T>>> {
        let slots = self.slots.borrow();
        std::iter::successors(Some(widget.clone()), gtk::Widget::parent)
            .find_map(|widget| slots.get(&widget).cloned())
    }

    fn slot_at(&self, x: f64, y: f64) -> Option<Rc<Slot<T>>> {
        self.slot_with(&self.view().pick(x, y, gtk::PickFlags::DEFAULT)?)
    }

    // ---- Виділення ----

    pub(super) fn selected_positions(&self) -> Vec<u32> {
        model::positions(&self.selection.selection()).collect()
    }

    pub(super) fn selected_count(&self) -> u64 {
        self.selection.selection().size()
    }

    /// Чи всі виділені рядки такі; на першому не такому зупиняється.
    pub(super) fn is_every_selected(&self, is_such: impl Fn(&T) -> bool) -> bool {
        let selected = self.selection.selection();
        model::positions(&selected).all(|position| {
            let item = self.store.item(position);
            item.and_downcast::<glib::BoxedAnyObject>()
                .is_some_and(|item| is_such(&item.borrow::<T>()))
        })
    }

    /// Виділені рядки по порядку.
    pub(super) fn selected(&self) -> Vec<T> {
        let positions = self.selected_positions();
        positions
            .into_iter()
            .filter_map(|position| self.at(position))
            .collect()
    }

    /// Виділений рядок, якщо він один.
    pub(super) fn only_selected(&self) -> Option<T> {
        match self.selected_positions()[..] {
            [position] => self.at(position),
            _ => None,
        }
    }

    /// Виділяє лише цей рядок і прокручує до нього; `focus` дає йому клавіатуру.
    pub(super) fn select_only(&self, position: u32, focus: bool) {
        let focus = if focus {
            gtk::ListScrollFlags::FOCUS
        } else {
            gtk::ListScrollFlags::NONE
        };
        self.scroll_to(position, gtk::ListScrollFlags::SELECT | focus);
    }

    /// Прокручує до рядка й дає йому клавіатуру.
    pub(super) fn focus(&self, position: u32) {
        self.scroll_to(position, gtk::ListScrollFlags::FOCUS);
    }

    fn scroll_to(&self, position: u32, flags: gtk::ListScrollFlags) {
        // GTK вважає номер за списком помилкою програми.
        if position >= self.len() {
            return;
        }
        match &self.view {
            View::Grid(grid) => grid.scroll_to(position, flags, None),
            View::List(list) => list.scroll_to(position, flags, None),
        }
        // Сам `scroll_to` дає клавіатуру рядкові, лише коли вона вже в списку.
        if flags.contains(gtk::ListScrollFlags::FOCUS) {
            self.view().grab_focus();
        }
    }

    /// Кличе `handler`, коли виділили інше.
    pub(super) fn connect_selection_changed(&self, handler: impl Fn() + 'static) {
        self.selection
            .connect_selection_changed(move |_, _, _| handler());
    }

    // ---- Миша й клавіатура ----

    /// Двічі клацнули по рядку чи натиснули на ньому Enter.
    pub(super) fn connect_activate(self: &Rc<Self>, handler: impl Fn(T) + 'static) {
        match &self.view {
            View::Grid(grid) => grid.connect_activate(glib::clone!(
                #[weak(rename_to = avatars)]
                self,
                move |_, position| avatars.activate(position, &handler)
            )),
            View::List(list) => list.connect_activate(glib::clone!(
                #[weak(rename_to = avatars)]
                self,
                move |_, position| avatars.activate(position, &handler)
            )),
        };
    }

    fn activate(&self, position: u32, handler: &impl Fn(T)) {
        if let Some(row) = self.at(position) {
            handler(row);
        }
    }

    /// Просять контекстне меню виділеного: правою кнопкою (рядок під нею тоді виділено) чи з
    /// клавіатури. `handler` дістає місце в [`Avatars::view`].
    pub(super) fn connect_menu(self: &Rc<Self>, handler: impl Fn(&gdk::Rectangle) + 'static) {
        let handler = Rc::new(handler);
        let click = gtk::GestureClick::builder()
            .button(gdk::BUTTON_SECONDARY)
            .build();
        click.connect_released(glib::clone!(
            #[weak(rename_to = avatars)]
            self,
            #[strong]
            handler,
            move |_, _, x, y| {
                let Some(slot) = avatars.slot_at(x, y) else {
                    return;
                };
                let position = slot.item.position();
                if !avatars.selection.is_selected(position) {
                    avatars.select_only(position, true);
                }
                handler(&spot(x, y));
            }
        ));
        self.view().add_controller(click);

        let shortcuts = gtk::ShortcutController::new();
        for keys in ["Menu", "<Shift>F10"] {
            let open = gtk::CallbackAction::new(glib::clone!(
                #[weak(rename_to = avatars)]
                self,
                #[strong]
                handler,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, _| {
                    let Some(place) = avatars.place_of_selected() else {
                        return glib::Propagation::Proceed;
                    };
                    handler(&place);
                    glib::Propagation::Stop
                }
            ));
            shortcuts.add_shortcut(gtk::Shortcut::new(
                gtk::ShortcutTrigger::parse_string(keys),
                Some(open),
            ));
        }
        self.view().add_controller(shortcuts);
    }

    /// Місце під першим виділеним рядком, який видно.
    fn place_of_selected(&self) -> Option<gdk::Rectangle> {
        let selected = self.selected();
        let shown = self.shown.borrow();
        let slot = selected.iter().find_map(|row| shown.get(&row.key()));
        let bounds = slot?.cell.widget().compute_bounds(self.view())?;
        let corner = bounds.bottom_left();
        Some(spot(corner.x().into(), corner.y().into()))
    }

    /// Дає тягнути звідси виділене: `content` складає те, що тягнеться. Невиділений рядок, за
    /// який потягнули, спершу стає єдиним виділеним.
    pub(super) fn connect_drag<C: 'static>(
        self: &Rc<Self>,
        content: impl Fn(Vec<T>) -> Option<C> + 'static,
    ) {
        let source = gtk::DragSource::builder()
            .actions(gdk::DragAction::MOVE)
            .propagation_phase(gtk::PropagationPhase::Capture)
            .build();
        source.connect_prepare(glib::clone!(
            #[weak(rename_to = avatars)]
            self,
            #[upgrade_or]
            None,
            move |source, x, y| {
                let slot = avatars.slot_at(x, y)?;
                let position = slot.item.position();
                if !avatars.selection.is_selected(position) {
                    avatars.selection.select_item(position, true);
                }
                let content = glib::BoxedAnyObject::new(content(avatars.selected())?);
                let icon = gtk::WidgetPaintable::new(Some(slot.cell.avatar()));
                source.set_icon(Some(&icon), 0, 0);
                Some(gdk::ContentProvider::for_value(&content.to_value()))
            }
        ));
        cancel_drag_with_escape(&source);
        self.view().add_controller(source);
    }
}

fn row_in<T: Row>(item: Option<glib::Object>) -> Option<T> {
    let item = item.and_downcast::<glib::BoxedAnyObject>()?;
    let row = item.borrow::<T>().clone();
    Some(row)
}

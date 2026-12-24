//! Екран тесту: показує вікно й натискає клавіші та кнопки миші так, як це робить людина.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::time::Duration;

use cv_app::style;
use cv_core::settings::Theme;
use gdk_x11::X11Surface;
use gtk::prelude::*;
use gtk::{glib, graphene};
use x11rb::connection::Connection;
use x11rb::protocol::Event;
use x11rb::protocol::xproto::{
    BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ChangeWindowAttributesAux, ConnectionExt as _,
    EventMask, InputFocus, KEY_PRESS_EVENT, KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

/// Клавіші, яких не набрати символом.
pub(crate) mod key {
    pub(crate) const BACKSPACE: u32 = 0xff08;
    pub(crate) const TAB: u32 = 0xff09;
    pub(crate) const ENTER: u32 = 0xff0d;
    pub(crate) const ESCAPE: u32 = 0xff1b;
    pub(crate) const HOME: u32 = 0xff50;
    pub(crate) const LEFT: u32 = 0xff51;
    pub(crate) const RIGHT: u32 = 0xff53;
    pub(crate) const DOWN: u32 = 0xff54;
    pub(crate) const PAGE_DOWN: u32 = 0xff56;
    pub(crate) const END: u32 = 0xff57;
    pub(crate) const DELETE: u32 = 0xffff;
    pub(crate) const F2: u32 = 0xffbf;
    pub(crate) const F5: u32 = 0xffc2;
    pub(crate) const F10: u32 = 0xffc7;
    pub(crate) const SHIFT: u32 = 0xffe1;
    pub(crate) const CTRL: u32 = 0xffe3;
    pub(crate) const ALT: u32 = 0xffe9;
}

pub(crate) struct Screen {
    server: RustConnection,
    root: u32,
    /// Перша клавіша й символи кожної: без Shift, із Shift і далі.
    first_keycode: u8,
    symbols: Vec<Vec<u32>>,
}

thread_local! {
    static SCREEN: OnceCell<Rc<Screen>> = const { OnceCell::new() };
}

impl Screen {
    /// Екран зі стилями програми.
    pub(crate) fn get() -> Rc<Self> {
        SCREEN.with(|screen| Rc::clone(screen.get_or_init(|| Rc::new(Self::connect()))))
    }

    fn connect() -> Self {
        assert!(
            std::env::var_os("CV_HEADLESS").is_some(),
            "тести вікон ідуть лише через .cargo/headless.sh, а не на екрані користувача"
        );
        style::init(Theme::Dark);
        let (server, number) = x11rb::connect(None).unwrap();
        let setup = server.setup();
        let (first, last) = (setup.min_keycode, setup.max_keycode);
        let root = setup.roots[number].root;
        let mapping = server
            .get_keyboard_mapping(first, last - first + 1)
            .unwrap()
            .reply()
            .unwrap();
        let symbols = mapping
            .keysyms
            .chunks(usize::from(mapping.keysyms_per_keycode))
            .map(<[u32]>::to_vec)
            .collect();
        Self {
            server,
            root,
            first_keycode: first,
            symbols,
        }
    }

    /// Показує вікно з `child` усередині.
    pub(crate) fn show(&self, child: &impl IsA<gtk::Widget>) -> gtk::Window {
        let window = gtk::Window::builder()
            .default_width(640)
            .default_height(480)
            .child(child)
            .build();
        self.present(&window);
        window
    }

    /// Показує вікно, одне на весь екран, і дає йому клавіатуру.
    pub(crate) fn present(&self, own: &gtk::Window) {
        // Вікно тесту, що впав, закрило б собою це.
        for toplevel in gtk::Window::list_toplevels() {
            if let Ok(window) = toplevel.downcast::<gtk::Window>()
                && &window != own
            {
                window.destroy();
            }
        }
        own.present();
        self.focus(own);
    }

    /// Дає вікну клавіатуру: менеджера вікон, який зробив би це сам, на цьому екрані немає.
    pub(crate) fn focus(&self, window: &gtk::Window) {
        settle(window);
        self.server
            .set_input_focus(InputFocus::PARENT, x11_window(window.upcast_ref()), 0_u32)
            .unwrap();
        self.server.flush().unwrap();
        assert!(wait_until(|| window.is_active()), "вікно не дістало фокус");
    }

    /// Числа прохань `name`, які вікно надсилає менеджерові вікон, доки йде `action`.
    pub(crate) fn requests_during(
        &self,
        window: &impl IsA<gtk::Widget>,
        name: &str,
        action: impl FnOnce(),
    ) -> Vec<[u32; 5]> {
        let request = self.server.intern_atom(false, name.as_bytes()).unwrap();
        let sought = (
            x11_window(window.upcast_ref()),
            request.reply().unwrap().atom,
        );
        self.listen(EventMask::SUBSTRUCTURE_NOTIFY);
        action();
        self.listen(EventMask::NO_EVENT);
        std::iter::from_fn(|| self.server.poll_for_event().unwrap())
            .filter_map(|event| match event {
                Event::ClientMessage(message) if (message.window, message.type_) == sought => {
                    Some(message.data.as_data32())
                }
                _ => None,
            })
            .collect()
    }

    fn listen(&self, events: EventMask) {
        let listener = ChangeWindowAttributesAux::new().event_mask(events);
        self.server
            .change_window_attributes(self.root, &listener)
            .unwrap()
            .check()
            .unwrap();
    }

    /// Набирає текст.
    pub(crate) fn type_text(&self, text: &str) {
        for character in text.chars() {
            self.press(u32::from(character));
        }
    }

    /// Натискає й відпускає клавішу.
    pub(crate) fn press(&self, symbol: u32) {
        self.press_with(&[], symbol);
    }

    /// Натискає клавішу, тримаючи інші.
    pub(crate) fn press_with(&self, held: &[u32], symbol: u32) {
        let (keycode, shifted) = self.keycode(symbol);
        let mut held = held.to_vec();
        if shifted {
            held.push(key::SHIFT);
        }
        self.hold(&held, || {
            self.send(KEY_PRESS_EVENT, keycode, (0, 0));
            self.send(KEY_RELEASE_EVENT, keycode, (0, 0));
        });
        self.handle_events();
    }

    /// Натискає клавіші й не відпускає.
    pub(crate) fn key_down(&self, symbols: &[u32]) {
        for symbol in symbols {
            self.send(KEY_PRESS_EVENT, self.keycode(*symbol).0, (0, 0));
        }
        self.handle_events();
    }

    /// Відпускає клавіші.
    pub(crate) fn key_up(&self, symbols: &[u32]) {
        for symbol in symbols {
            self.send(KEY_RELEASE_EVENT, self.keycode(*symbol).0, (0, 0));
        }
        self.handle_events();
    }

    fn hold(&self, held: &[u32], action: impl FnOnce()) {
        for symbol in held {
            self.send(KEY_PRESS_EVENT, self.keycode(*symbol).0, (0, 0));
        }
        action();
        for symbol in held.iter().rev() {
            self.send(KEY_RELEASE_EVENT, self.keycode(*symbol).0, (0, 0));
        }
    }

    fn keycode(&self, symbol: u32) -> (u8, bool) {
        let (index, symbols) = self
            .symbols
            .iter()
            .enumerate()
            .find(|(_, symbols)| symbols.iter().take(2).any(|own| *own == symbol))
            .unwrap();
        let shifted = symbols[0] != symbol;
        (self.first_keycode + u8::try_from(index).unwrap(), shifted)
    }

    /// Клацає лівою кнопкою по середині віджета.
    pub(crate) fn click(&self, widget: &impl IsA<gtk::Widget>) {
        self.click_times(widget, 1);
    }

    /// Клацає кілька разів поспіль.
    pub(crate) fn click_times(&self, widget: &impl IsA<gtk::Widget>, times: u32) {
        self.point_at(widget);
        for _ in 0..times {
            self.send(BUTTON_PRESS_EVENT, 1, (0, 0));
            self.send(BUTTON_RELEASE_EVENT, 1, (0, 0));
        }
        self.handle_events();
    }

    /// Клацає кнопкою `button`, тримаючи клавіші.
    pub(crate) fn click_with(&self, held: &[u32], button: u8, widget: &impl IsA<gtk::Widget>) {
        self.point_at(widget);
        self.hold(held, || {
            self.send(BUTTON_PRESS_EVENT, button, (0, 0));
            self.send(BUTTON_RELEASE_EVENT, button, (0, 0));
        });
        self.handle_events();
    }

    /// Крутить коліщатко над віджетом, тримаючи клавіші; від'ємні поділки — вгору.
    pub(crate) fn turn_wheel(&self, held: &[u32], widget: &impl IsA<gtk::Widget>, notches: i32) {
        // Коліщатко на X11 — це кнопки 4 і 5.
        let button = if notches < 0 { 4 } else { 5 };
        for _ in 0..notches.abs() {
            self.click_with(held, button, widget);
        }
        settle(widget);
    }

    /// Клацає кнопкою `button` у цій точці віджета.
    pub(crate) fn click_into(&self, button: u8, widget: &impl IsA<gtk::Widget>, x: i32, y: i32) {
        self.point_into(widget, x, y);
        self.button_down(button);
        self.button_up(button);
    }

    /// Натискає кнопку миші й не відпускає.
    pub(crate) fn button_down(&self, button: u8) {
        self.send(BUTTON_PRESS_EVENT, button, (0, 0));
        self.handle_events();
    }

    /// Відпускає кнопку миші.
    pub(crate) fn button_up(&self, button: u8) {
        self.send(BUTTON_RELEASE_EVENT, button, (0, 0));
        self.handle_events();
    }

    /// Ставить вказівник посередині віджета.
    pub(crate) fn point_at(&self, widget: &impl IsA<gtk::Widget>) {
        let widget = widget.upcast_ref::<gtk::Widget>();
        self.point_into(widget, widget.width() / 2, widget.height() / 2);
    }

    /// Ставить вказівник у цю точку віджета.
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    pub(crate) fn point_into(&self, widget: &impl IsA<gtk::Widget>, x: i32, y: i32) {
        let widget = widget.upcast_ref::<gtk::Widget>();
        settle(widget);
        let native = widget.native().unwrap();
        let (left, top) = native.surface_transform();
        let point = widget
            .compute_point(&native, &graphene::Point::new(x as f32, y as f32))
            .unwrap();
        let origin = self
            .server
            .translate_coordinates(x11_window(widget), self.root, 0, 0)
            .unwrap()
            .reply()
            .unwrap();
        let place = (
            origin.dst_x + (f64::from(point.x()) + left) as i16,
            origin.dst_y + (f64::from(point.y()) + top) as i16,
        );
        // Справжня миша сунеться, а не стрибає: на X11 перший рух над щойно відкритою панеллю GTK
        // ще може віддати вікну під нею.
        self.send(MOTION_NOTIFY_EVENT, 0, (place.0 + 1, place.1));
        self.handle_events();
        settle(widget);
        self.send(MOTION_NOTIFY_EVENT, 0, place);
        self.handle_events();
    }

    fn send(&self, event: u8, detail: u8, (x, y): (i16, i16)) {
        self.server
            .xtest_fake_input(event, detail, 0, self.root, x, y, 0)
            .unwrap();
    }

    /// Дає вікнам обробити все надіслане.
    fn handle_events(&self) {
        // Відповідь на запит приходить після подій, спричинених попередніми.
        self.server.get_input_focus().unwrap().reply().unwrap();
        pause(Duration::from_millis(20));
    }
}

fn x11_window(widget: &gtk::Widget) -> u32 {
    let surface = widget.native().unwrap().surface().unwrap();
    u32::try_from(surface.downcast::<X11Surface>().unwrap().xid()).unwrap()
}

/// Чекає, доки вікно справді розкладеться й намалюється: розкладка йде в наступному кадрі.
pub(crate) fn settle(widget: &impl IsA<gtk::Widget>) {
    for _ in 0..3 {
        gtk::test_widget_wait_for_draw(widget);
    }
}

/// Крутить цикл GTK рівно стільки часу.
pub(crate) fn pause(time: Duration) {
    glib::MainContext::default().block_on(glib::timeout_future(time));
}

/// Крутить цикл GTK, доки не справдиться умова, але не довше п'яти секунд.
pub(crate) fn wait_until(condition: impl Fn() -> bool) -> bool {
    let expired = Rc::new(Cell::new(false));
    let timer = glib::timeout_add_local_once(Duration::from_secs(5), {
        let expired = Rc::clone(&expired);
        move || expired.set(true)
    });
    let context = glib::MainContext::default();
    while !condition() && !expired.get() {
        context.iteration(true);
    }
    if !expired.get() {
        timer.remove();
    }
    condition()
}

/// Віджет і все, що в ньому, зверху вниз.
pub(crate) fn descendants(widget: &gtk::Widget) -> Vec<gtk::Widget> {
    let mut found = vec![widget.clone()];
    for child in std::iter::successors(widget.first_child(), gtk::Widget::next_sibling) {
        found.extend(descendants(&child));
    }
    found
}

/// Усі віджети такого типу.
pub(crate) fn all<T: IsA<gtk::Widget>>(root: &impl IsA<gtk::Widget>) -> Vec<T> {
    descendants(root.upcast_ref())
        .into_iter()
        .filter_map(|widget| widget.downcast().ok())
        .collect()
}

/// Перший віджет такого типу.
pub(crate) fn find<T: IsA<gtk::Widget>>(root: &impl IsA<gtk::Widget>) -> T {
    descendants(root.upcast_ref())
        .into_iter()
        .find_map(|widget| widget.downcast().ok())
        .unwrap()
}

/// Перший віджет із таким класом стилю.
pub(crate) fn with_class(root: &impl IsA<gtk::Widget>, class: &str) -> gtk::Widget {
    descendants(root.upcast_ref())
        .into_iter()
        .find(|widget| widget.has_css_class(class))
        .unwrap()
}

/// Текст із таким класом стилю.
pub(crate) fn text_of(root: &gtk::Widget, class: &str) -> String {
    let text = with_class(root, class).downcast::<gtk::Inscription>();
    text.unwrap().text().unwrap_or_default().into()
}

/// Напис на кнопці, якщо він там є.
pub(crate) fn caption(button: &impl IsA<gtk::Widget>) -> Option<glib::GString> {
    all::<gtk::Label>(button).first().map(gtk::Label::label)
}

/// Кнопка з таким написом.
pub(crate) fn button(root: &impl IsA<gtk::Widget>, text: &str) -> gtk::Button {
    descendants(root.upcast_ref())
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk::Button>().ok())
        .find(|button| caption(button).as_deref() == Some(text))
        .unwrap()
}

/// Показане вікно, прив'язане до цього.
pub(crate) fn dialog_of(owner: &impl IsA<gtk::Window>) -> Option<gtk::Window> {
    gtk::Window::list_toplevels()
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk::Window>().ok())
        .find(|window| {
            window.transient_for().as_ref() == Some(owner.upcast_ref()) && window.is_mapped()
        })
}

/// Те, що віджет малює.
pub(crate) fn drawn(widget: &gtk::Widget) -> glib::Bytes {
    let snapshot = gtk::Snapshot::new();
    gtk::WidgetPaintable::new(Some(widget)).snapshot(
        &snapshot,
        widget.width().into(),
        widget.height().into(),
    );
    snapshot.to_node().unwrap().serialize()
}

/// Рядки тексту, які віджет малює: літери, а решта гліфів — номерами.
pub(crate) fn drawn_lines(widget: &impl IsA<gtk::Widget>) -> Vec<String> {
    let drawn = drawn(widget.upcast_ref());
    let lines = str::from_utf8(&drawn).unwrap().lines();
    lines
        .filter_map(|line| line.trim().strip_prefix("glyphs: "))
        .map(|glyphs| glyphs.replace(['"', ';'], ""))
        .collect()
}

/// Чи видно у вікні такий напис.
pub(crate) fn says(window: &impl IsA<gtk::Widget>, text: &str) -> bool {
    let labels = all::<gtk::Label>(window);
    labels
        .iter()
        .any(|label| label.is_mapped() && label.label() == text)
}

/// Відкриті меню вікна: основне, далі вкладені.
pub(crate) fn popovers(window: &impl IsA<gtk::Widget>) -> Vec<gtk::PopoverMenu> {
    let mut popovers = all::<gtk::PopoverMenu>(window);
    popovers.retain(gtk::PopoverMenu::is_mapped);
    popovers
}

/// Чекає, доки відкриється меню.
pub(crate) fn open_menu(window: &impl IsA<gtk::Widget>) -> gtk::PopoverMenu {
    assert!(wait_until(|| !popovers(window).is_empty()), "меню немає");
    settle(window);
    popovers(window).remove(0)
}

fn buttons_of(menu: &gtk::PopoverMenu) -> Vec<gtk::Widget> {
    let widgets = descendants(menu.upcast_ref());
    let buttons = widgets
        .into_iter()
        .filter(|widget| widget.css_name() == "modelbutton" && widget.is_mapped());
    buttons.collect()
}

pub(crate) fn menu_items(menu: &gtk::PopoverMenu) -> Vec<String> {
    let buttons = buttons_of(menu);
    let texts = buttons
        .iter()
        .map(|button| find::<gtk::Label>(button).text().to_string());
    texts.collect()
}

/// Пункт відкритого меню чи підменю.
pub(crate) fn menu_item(window: &impl IsA<gtk::Widget>, text: &str) -> gtk::Widget {
    let menus = popovers(window);
    let item = menus
        .iter()
        .flat_map(buttons_of)
        .find(|button| find::<gtk::Label>(button).text() == text);
    item.unwrap()
}

/// Натискає пункт відкритого меню чи підменю.
pub(crate) fn choose(screen: &Screen, window: &impl IsA<gtk::Widget>, item: &str) {
    screen.click(&menu_item(window, item));
    settle(window);
}

/// Перший видимий віджет із такою підказкою.
pub(crate) fn with_tooltip(root: &impl IsA<gtk::Widget>, text: &str) -> gtk::Widget {
    find_tooltip(root, text).unwrap()
}

pub(crate) fn has_tooltip(root: &impl IsA<gtk::Widget>, text: &str) -> bool {
    find_tooltip(root, text).is_some()
}

fn find_tooltip(root: &impl IsA<gtk::Widget>, text: &str) -> Option<gtk::Widget> {
    descendants(root.upcast_ref())
        .into_iter()
        .find(|widget| widget.is_mapped() && widget.tooltip_text().is_some_and(|tip| tip == text))
}

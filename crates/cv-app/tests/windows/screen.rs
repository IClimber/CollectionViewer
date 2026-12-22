//! Екран тесту: показує вікно й натискає клавіші та кнопки миші так, як це робить людина.

use std::cell::{Cell, OnceCell};
use std::rc::Rc;
use std::time::Duration;

use cv_app::style::{self, Theme};
use gdk_x11::X11Surface;
use gtk::prelude::*;
use gtk::{glib, graphene};
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{
    BUTTON_PRESS_EVENT, BUTTON_RELEASE_EVENT, ConnectionExt as _, InputFocus, KEY_PRESS_EVENT,
    KEY_RELEASE_EVENT, MOTION_NOTIFY_EVENT,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;

/// Клавіші, яких не набрати символом.
pub(crate) mod key {
    pub(crate) const BACKSPACE: u32 = 0xff08;
    pub(crate) const ENTER: u32 = 0xff0d;
    pub(crate) const ESCAPE: u32 = 0xff1b;
    pub(crate) const LEFT: u32 = 0xff51;
    pub(crate) const RIGHT: u32 = 0xff53;
    pub(crate) const DOWN: u32 = 0xff54;
    pub(crate) const SHIFT: u32 = 0xffe1;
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
        // Вікно тесту, що впав, закрило б собою це.
        for toplevel in gtk::Window::list_toplevels() {
            if let Ok(window) = toplevel.downcast::<gtk::Window>() {
                window.destroy();
            }
        }
        let window = gtk::Window::builder()
            .default_width(640)
            .default_height(480)
            .child(child)
            .build();
        window.present();
        self.focus(&window);
        window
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

    /// Набирає текст.
    pub(crate) fn type_text(&self, text: &str) {
        for character in text.chars() {
            self.press(u32::from(character));
        }
    }

    /// Натискає й відпускає клавішу.
    pub(crate) fn press(&self, symbol: u32) {
        let shift = self.keycode(key::SHIFT).0;
        let (keycode, shifted) = self.keycode(symbol);
        if shifted {
            self.send(KEY_PRESS_EVENT, shift, (0, 0));
        }
        self.send(KEY_PRESS_EVENT, keycode, (0, 0));
        self.send(KEY_RELEASE_EVENT, keycode, (0, 0));
        if shifted {
            self.send(KEY_RELEASE_EVENT, shift, (0, 0));
        }
        self.handle_events();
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
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    pub(crate) fn click_times(&self, widget: &impl IsA<gtk::Widget>, times: u32) {
        let widget = widget.upcast_ref::<gtk::Widget>();
        settle(widget);
        let native = widget.native().unwrap();
        let (left, top) = native.surface_transform();
        let centre =
            graphene::Point::new(widget.width() as f32 / 2.0, widget.height() as f32 / 2.0);
        let point = widget.compute_point(&native, &centre).unwrap();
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
        self.send(MOTION_NOTIFY_EVENT, 0, place);
        for _ in 0..times {
            self.send(BUTTON_PRESS_EVENT, 1, (0, 0));
            self.send(BUTTON_RELEASE_EVENT, 1, (0, 0));
        }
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

/// Кнопка з таким написом.
pub(crate) fn button(root: &impl IsA<gtk::Widget>, text: &str) -> gtk::Button {
    descendants(root.upcast_ref())
        .into_iter()
        .filter_map(|widget| widget.downcast::<gtk::Button>().ok())
        .find(|button| button.label().is_some_and(|label| label == text))
        .unwrap()
}

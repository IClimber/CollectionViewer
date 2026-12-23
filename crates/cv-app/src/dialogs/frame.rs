//! Каркас діалогу: тіло, ряд кнопок і відповідь.

use std::cell::RefCell;
use std::rc::Rc;

use futures_channel::oneshot;
use gtk::glib;
use gtk::prelude::*;

use crate::widgets::{self, add_shortcut, labelled, line, stack};

/// Ширина діалогу.
const WIDTH: i32 = 460;

/// Найвище тіло діалогу; довше прокручується.
const MAX_BODY_HEIGHT: i32 = 480;

/// Вікно діалогу.
#[derive(Debug, Clone)]
pub struct Dialog {
    window: gtk::Window,
    body: gtk::Box,
    start: gtk::Box,
    end: gtk::Box,
}

/// Куди кнопка діалогу віддає відповідь. Важить перша.
#[derive(Debug)]
pub struct Reply<T>(Rc<RefCell<Option<oneshot::Sender<T>>>>);

impl<T> Clone for Reply<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T> Reply<T> {
    /// Відповідь і той, хто на неї чекає.
    pub(crate) fn channel() -> (Self, oneshot::Receiver<T>) {
        let (sender, answer) = oneshot::channel();
        (Self(Rc::new(RefCell::new(Some(sender)))), answer)
    }

    /// Відповідає й закриває діалог.
    pub fn send(&self, answer: T) {
        let sender = self.0.borrow_mut().take();
        if let Some(sender) = sender {
            // Немає кому слухати — діалог уже не потрібен.
            let _ = sender.send(answer);
        }
    }
}

/// Поле з підписом над ним і рядком під ним для пояснення, що не так із набраним. Місце під
/// нього є одразу: вікно не стрибає, коли воно з'являється.
pub(super) fn explained(
    text: &str,
    field: &(impl IsA<gtk::Widget> + IsA<gtk::Accessible>),
) -> (gtk::Box, gtk::Label) {
    let group = labelled(text, field);
    let message = line(
        "",
        gtk::pango::EllipsizeMode::End,
        &["muted", "text-small", "input-message"],
    );
    group.append(&message);
    (group, message)
}

impl Dialog {
    /// Порожнє вікно, прив'язане до `parent`.
    #[must_use]
    pub fn new(parent: &gtk::Window, title: &str) -> Self {
        let body = stack(gtk::Orientation::Vertical, &["dialog-body"]);
        body.set_vexpand(true);

        let start = stack(gtk::Orientation::Horizontal, &["gap-2"]);
        start.set_hexpand(true);
        let end = stack(gtk::Orientation::Horizontal, &["gap-2"]);
        let footer = stack(gtk::Orientation::Horizontal, &["dialog-footer"]);
        footer.append(&start);
        footer.append(&end);

        let content = stack(gtk::Orientation::Vertical, &[]);
        content.append(&body);
        content.append(&footer);

        let window = gtk::Window::builder()
            .title(title)
            .default_width(WIDTH)
            .transient_for(parent)
            .child(&content)
            .build();
        close_on_escape(&window);
        close_with(&window, parent);
        Self {
            window,
            body,
            start,
            end,
        }
    }

    /// Саме вікно.
    #[must_use]
    pub fn window(&self) -> &gtk::Window {
        &self.window
    }

    /// Чи відкрите ще вікно, до якого діалог прив'язано.
    fn has_owner(&self) -> bool {
        let owner = self.window.transient_for();
        owner.is_some_and(|owner| owner.is_mapped())
    }

    /// Тіло, куди додаються поля.
    #[must_use]
    pub fn body(&self) -> &gtk::Box {
        &self.body
    }

    /// Додає довгий текст: якщо він не влазить, прокручується.
    pub fn add_message(&self, message: &gtk::Label) {
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(MAX_BODY_HEIGHT)
            .child(message)
            .build();
        self.body.append(&scrolled);
    }

    /// Кнопка в ряду праворуч: головна — остання.
    pub fn add_button(&self, button: &gtk::Button) {
        self.end.append(button);
    }

    /// Кнопка, що закриває діалог без відповіді, як і Escape чи хрестик.
    pub fn add_cancel(&self, text: &str) {
        let cancel = widgets::button(text);
        cancel.connect_clicked(glib::clone!(
            #[weak(rename_to = window)]
            self.window,
            move |_| window.close()
        ));
        self.add_button(&cancel);
    }

    /// Головна кнопка: остання в ряду, її ж натискає Enter.
    pub fn add_default(&self, button: &gtk::Button) {
        self.add_button(button);
        self.window.set_default_widget(Some(button));
        // Інакше фокус дістала б перша кнопка ряду, і Enter натискав би її.
        button.grab_focus();
    }

    /// Кнопка ліворуч: та, що відповідає інакше, ніж решта.
    pub fn add_start_button(&self, button: &gtk::Button) {
        self.start.append(button);
    }

    /// Відкриває діалог і чекає на відповідь, а доти не пускає до вікна під ним; `connect` роздає
    /// її кнопкам. `None` — вікно закрили без відповіді: Escape, хрестиком чи разом з головним,
    /// зокрема ще до запитання.
    pub async fn ask<T: 'static>(&self, connect: impl FnOnce(Reply<T>)) -> Option<T> {
        if !self.has_owner() {
            self.window.destroy();
            return None;
        }
        let (reply, answer) = Reply::channel();
        connect(reply.clone());

        // Закриття забирає відправника, і очікування закінчується без відповіді.
        self.window.connect_unmap(move |_| {
            reply.0.take();
        });
        self.window.set_modal(true);
        self.window.present();

        let answer = answer.await.ok();
        self.window.destroy();
        answer
    }
}

/// Вікно закриється разом із `owner`. `destroy_with_parent` тут замало: вікно, доки відкрите, саме
/// може тримати головне.
pub(crate) fn close_with(window: &gtk::Window, owner: &gtk::Window) {
    owner.connect_closure(
        "unmap",
        false,
        glib::closure_local!(
            #[watch]
            window,
            move |_: gtk::Window| window.destroy()
        ),
    );
}

/// Escape закриває вікно.
pub(crate) fn close_on_escape(window: &gtk::Window) {
    add_shortcut(window, "Escape", "window.close");
}

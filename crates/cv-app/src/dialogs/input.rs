//! Діалог, у якому набирають назву чи пароль.

use std::cell::Cell;
use std::rc::Rc;

use cv_core::name::check::InputCheck;
use gtk::prelude::*;
use gtk::{glib, pango};

use super::frame::{Dialog, Reply};
use crate::widgets::{TextField, labelled, line, primary_button};

/// Перевірка набраного: йде на диск, тож не в потоці вікон.
type Check = dyn Fn(&str) -> InputCheck + Send + Sync;

/// Про що питає діалог.
pub struct InputRequest<'a> {
    /// Заголовок вікна.
    pub title: &'a str,
    /// Підпис над полем.
    pub label: &'a str,
    /// Текст, з яким діалог відкривається.
    pub text: &'a str,
    /// Скільки символів від початку виділено, щоб набране їх замінило; `None` — усі.
    pub selected: Option<usize>,
    /// Напис на головній кнопці.
    pub confirm: &'a str,
    /// Перевіряє текст на кожну зміну й ще раз перед закриттям; без неї годиться все, крім
    /// порожнього.
    pub check: Option<std::sync::Arc<Check>>,
}

impl std::fmt::Debug for InputRequest<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("InputRequest")
            .field("title", &self.title)
            .field("text", &self.text)
            .finish_non_exhaustive()
    }
}

/// Питає текст. `None` — передумали.
pub async fn input(parent: &gtk::Window, request: InputRequest<'_>) -> Option<String> {
    ask(parent, request, true).await
}

/// Питає пароль: набраного не видно. `None` — передумали.
pub async fn password(parent: &gtk::Window, title: &str, label: &str) -> Option<String> {
    let request = InputRequest {
        title,
        label,
        text: "",
        selected: None,
        confirm: "Continue",
        check: None,
    };
    ask(parent, request, false).await
}

async fn ask(
    parent: &gtk::Window,
    request: InputRequest<'_>,
    text_visible: bool,
) -> Option<String> {
    let dialog = Dialog::new(parent, request.title);
    let field = TextField::default();
    field.set_text(request.text);
    field.input().set_visibility(text_visible);
    field.input().set_activates_default(true);

    let group = labelled(request.label, &field);
    // Місце під пояснення є одразу: вікно не стрибає, коли воно з'являється.
    let message = line(
        "",
        pango::EllipsizeMode::End,
        &["muted", "text-small", "input-message"],
    );
    message.set_visible(request.check.is_some());
    group.append(&message);
    dialog.body().append(&group);

    let confirm = primary_button(request.confirm);
    dialog.add_cancel("Cancel");
    dialog.add_default(&confirm);

    let form = Rc::new(Form {
        field: field.clone(),
        message,
        confirm: confirm.clone(),
        check: request.check,
        edits: Cell::new(0),
    });
    form.edited();
    // Слабкі посилання: форма тримає і поле, і кнопку, тож сильні лишили б її в пам'яті назавжди.
    field.input().connect_changed(glib::clone!(
        #[weak]
        form,
        move |_| form.edited()
    ));

    let selected = request.selected.map_or(-1, |characters| {
        i32::try_from(characters).unwrap_or(i32::MAX)
    });
    field.input().select_region(0, selected);
    field.input().grab_focus_without_selecting();

    dialog
        .ask(|reply| {
            confirm.connect_clicked(glib::clone!(
                #[weak]
                form,
                move |_| form.accept(&reply)
            ));
        })
        .await
}

/// Поле, пояснення під ним і кнопка, які залежать від перевірки.
struct Form {
    field: TextField,
    message: gtk::Label,
    confirm: gtk::Button,
    check: Option<std::sync::Arc<Check>>,
    /// Скільки разів текст змінено: результат перевірки старого тексту вже не потрібен.
    edits: Cell<u64>,
}

impl Form {
    fn edited(self: &Rc<Self>) {
        self.edits.set(self.edits.get() + 1);
        // Доки перевірка йде, підтвердити можна: перед закриттям буде ще одна.
        let form = Rc::clone(self);
        glib::spawn_future_local(async move { form.checked().await });
    }

    /// Перевіряє набране й показує висновок. Повертає текст, якщо він годиться і його досі не
    /// змінили.
    async fn checked(&self) -> Option<String> {
        let edits = self.edits.get();
        let text = self.field.text();
        let check = match &self.check {
            None if text.is_empty() => InputCheck::empty(),
            None => InputCheck::ok(),
            Some(check) => {
                let check = std::sync::Arc::clone(check);
                let text = text.clone();
                gtk::gio::spawn_blocking(move || check(&text))
                    .await
                    .unwrap_or_else(|_| InputCheck::empty())
            }
        };
        if edits != self.edits.get() {
            return None;
        }
        self.confirm.set_sensitive(check.is_valid);
        self.message
            .set_label(check.message.as_deref().unwrap_or_default());
        check.is_valid.then_some(text)
    }

    /// Enter могли натиснути раніше, ніж закінчилася перевірка останньої зміни, а за час
    /// відкритого вікна назву могли зайняти — тому перевірка ще одна.
    fn accept(self: &Rc<Self>, reply: &Reply<String>) {
        let form = Rc::clone(self);
        let reply = reply.clone();
        glib::spawn_future_local(async move {
            if let Some(text) = form.checked().await {
                reply.send(text);
            }
        });
    }
}

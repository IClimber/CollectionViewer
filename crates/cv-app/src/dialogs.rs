//! Діалоги: вікно, яке про щось питає, і чекає на відповідь.
//!
//! Кожен діалог — функція, що повертає відповідь, коли вікно закрили. Вікно модальне й
//! прив'язане до того, з якого його відкрили. Властивості й пошук лише прив'язані: поруч із ними
//! працюють далі.

mod conflict;
mod duplicates;
mod fields;
mod frame;
mod input;
mod progress;
pub mod properties;
pub mod search;
pub mod settings;
mod tags;

pub use conflict::conflict;
pub use duplicates::{DuplicateSearch, duplicates};
pub use frame::{Dialog, Reply};
pub use input::{InputRequest, input, password};
pub use progress::{Meanwhile, SHOW_DELAY, with_progress};
pub use tags::tags;

use gtk::prelude::*;

use crate::widgets::{message, primary_button};

/// Показує повідомлення.
pub async fn info(parent: &gtk::Window, title: &str, text: &str) {
    let dialog = Dialog::new(parent, title);
    dialog.add_message(&message(text, &[]));
    let ok = primary_button("OK");
    dialog.add_default(&ok);
    dialog
        .ask(|reply: Reply<()>| {
            ok.connect_clicked(move |_| reply.send(()));
        })
        .await;
}

/// Питає «так чи ні»; закрите вікно — це «ні».
pub async fn confirm(parent: &gtk::Window, title: &str, question: &str) -> bool {
    let dialog = Dialog::new(parent, title);
    dialog.add_message(&message(question, &[]));
    let yes = primary_button("Yes");
    dialog.add_cancel("No");
    dialog.add_default(&yes);
    dialog
        .ask(|reply: Reply<()>| {
            yes.connect_clicked(move |_| reply.send(()));
        })
        .await
        .is_some()
}

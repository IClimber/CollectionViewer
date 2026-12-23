//! Діалоги: вікно, яке про щось питає, і чекає на відповідь.
//!
//! Кожен діалог — функція, що повертає відповідь, коли вікно закрили. Вікно модальне й
//! прив'язане до того, з якого його відкрили. Властивості й пошук лише прив'язані: поруч із ними
//! працюють далі.

mod conflict;
mod duplicates;
mod fields;
pub(crate) mod frame;
mod input;
mod progress;
pub mod properties;
pub mod search;
pub mod settings;
mod suggest;
mod tags;

pub(crate) use conflict::already_exists;
pub use conflict::conflict;
pub use duplicates::{DuplicateSearch, duplicates};
pub use frame::{Dialog, Reply};
pub use input::{InputRequest, input, password};
pub use progress::{Meanwhile, SHOW_DELAY, with_progress};
pub use suggest::suggest;
pub use tags::tags;

use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use cv_collection::collection::Collection;
use cv_collection::error::Error;
use futures_util::FutureExt;
use gtk::prelude::*;
use gtk::{gio, glib};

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

/// Помилка в самій програмі: текст паніки вже в журналі.
pub(crate) const FAILED_UNEXPECTEDLY: &str =
    "The operation failed unexpectedly. See the log for details.";

/// Показує помилку й чекає, доки її закриють.
pub(crate) async fn error(parent: &gtk::Window, text: &str) {
    info(parent, "Unexpected error", text).await;
}

/// Результат дії з колекцією; чому його немає, каже повідомлення. Про те, що сам скасував дію чи
/// закрив колекцію, користувач знає.
pub(crate) async fn accept<T>(parent: &gtk::Window, result: Option<Result<T, Error>>) -> Option<T> {
    match result? {
        Ok(value) => Some(value),
        Err(Error::Cancelled | Error::Closed) => None,
        Err(failure) => {
            error(parent, &failure.to_string()).await;
            None
        }
    }
}

/// Читає з колекції у фоні; чому не вийшло, каже повідомлення.
pub(crate) async fn read<T: Send + 'static>(
    parent: &gtk::Window,
    collection: &Arc<Collection>,
    read: impl FnOnce(&Collection) -> Result<T, Error> + Send + 'static,
) -> Option<T> {
    let collection = Arc::clone(collection);
    let result = gio::spawn_blocking(move || read(&collection)).await;
    accept(parent, result.ok()).await
}

/// Виконує асинхронну роботу вікна. Помилка в самій програмі її обриває, але не вікно: про неї
/// каже повідомлення, а подробиці — в журналі.
pub(crate) fn spawn(window: &impl IsA<gtk::Window>, work: impl Future<Output = ()> + 'static) {
    let window = window.clone().upcast();
    glib::spawn_future_local(async move {
        let is_done = AssertUnwindSafe(work).catch_unwind().await.is_ok();
        if !is_done {
            error(&window, FAILED_UNEXPECTEDLY).await;
        }
    });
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

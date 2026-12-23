//! Що робити, коли в теці вже є файли з такими назвами.

use cv_fileops::transfer::Conflict;
use gtk::prelude::*;

use super::{Dialog, Reply};
use crate::widgets::{button, label, message, primary_button, stack};

/// Ширина вікна: у ряду чотири кнопки.
const WIDTH: i32 = 560;
/// Скільки назв показати.
const MAX_NAMES: usize = 5;

/// Каже, що в теці `place` вже є такий файл.
pub(crate) fn already_exists(name: &str, place: &str) -> String {
    format!("“{name}” already exists in “{place}”.")
}

/// Питає, що робити з однойменними; `names` не порожні. `None` — не вставляти нічого.
pub async fn conflict(parent: &gtk::Window, place: &str, names: &[String]) -> Option<Conflict> {
    let dialog = Dialog::new(parent, "Replace or skip files");
    dialog.window().set_default_width(WIDTH);
    if let [name] = names {
        dialog.add_message(&message(&already_exists(name, place), &[]));
    } else {
        let text = format!(
            "{} items with the same names already exist in “{place}”:",
            names.len()
        );
        dialog.add_message(&message(&text, &[]));
        let list = stack(gtk::Orientation::Vertical, &["names", "gap-1"]);
        for name in names.iter().take(MAX_NAMES) {
            list.append(&message(name, &[]));
        }
        if names.len() > MAX_NAMES {
            let rest = names.len() - MAX_NAMES;
            list.append(&label(&format!("…and {rest} more"), &["muted"]));
        }
        dialog.body().append(&list);
    }

    let (cancel, skip) = (button("Cancel"), button("Skip"));
    let (keep, replace) = (button("Keep both"), primary_button("Replace"));
    dialog.add_start_button(&cancel);
    dialog.add_button(&skip);
    dialog.add_button(&keep);
    dialog.add_default(&replace);
    dialog
        .ask(|reply: Reply<Option<Conflict>>| {
            for (button, answer) in [
                (cancel, None),
                (skip, Some(Conflict::Skip)),
                (keep, Some(Conflict::KeepBoth)),
                (replace, Some(Conflict::Replace)),
            ] {
                let reply = reply.clone();
                button.connect_clicked(move |_| reply.send(answer));
            }
        })
        .await
        .flatten()
}

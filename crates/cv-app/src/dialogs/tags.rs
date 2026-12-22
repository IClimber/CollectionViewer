//! Вибір тегів для виділених файлів.

use gtk::glib;
use gtk::prelude::*;

use super::{Dialog, Reply};
use crate::widgets::{TagField, labelled, primary_button};

/// Питає теги: `options` — усі відомі, `chosen` — вибрані зараз. `None` — передумали.
pub async fn tags(
    parent: &gtk::Window,
    options: &[String],
    chosen: Vec<String>,
) -> Option<Vec<String>> {
    let dialog = Dialog::new(parent, "Select tags");
    let field = TagField::new("Select tags…");
    field.set_options(options);
    field.set_chosen(chosen);
    dialog.body().append(&labelled("Tags", &field));

    dialog.add_cancel("Cancel");
    let done = primary_button("Continue");
    dialog.add_default(&done);
    field.grab_focus();
    dialog
        .ask(|reply: Reply<Vec<String>>| {
            done.connect_clicked(glib::clone!(
                #[weak]
                field,
                move |_| {
                    field.accept_typed();
                    reply.send(field.chosen());
                }
            ));
        })
        .await
}

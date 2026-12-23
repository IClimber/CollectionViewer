//! Вибір тегів для виділених файлів.

use std::rc::Rc;

use cv_core::name::retag::TagChange;
use cv_core::name::tags::INVALID_TAG_CHARS;
use gtk::glib;
use gtk::prelude::*;

use super::frame::{Dialog, explained};
use crate::widgets::{TagField, primary_button};

/// Пояснює, чому набране тегами бути не може.
fn invalid_tags(typed: &[String]) -> String {
    let typed: Vec<_> = typed.iter().map(|typed| format!("\"{typed}\"")).collect();
    let typed = typed.join(", ");
    let symbols: Vec<_> = INVALID_TAG_CHARS.iter().map(char::to_string).collect();
    let symbols = symbols.join(" ");
    format!("No spaces or {symbols} in tags: {typed}")
}

/// Питає, якими мають стати теги: `options` — усі відомі, `old` — ті, що є зараз. `None` —
/// передумали.
pub async fn tags(parent: &gtk::Window, options: &[String], old: Vec<String>) -> Option<TagChange> {
    let dialog = Dialog::new(parent, "Select tags");
    let field = TagField::new("Select tags…");
    field.set_options(options);
    field.set_chosen(old.clone());
    let (group, message) = explained("Tags", &field);
    dialog.body().append(&group);

    let done = primary_button("Continue");
    dialog.add_cancel("Cancel");
    dialog.add_default(&done);
    field.grab_focus();

    let form = Rc::new(Form {
        field: field.clone(),
        message,
        done: done.clone(),
        old,
    });
    // Теги з назв, записаних деінде, можуть бути недопустимі вже зараз.
    form.check();
    // Слабкі посилання: форма тримає і поле, і кнопку, тож сильні лишили б її в пам'яті назавжди.
    field.input().connect_changed(glib::clone!(
        #[weak]
        form,
        move |_| form.check()
    ));
    field.connect_local(
        "changed",
        false,
        glib::clone!(
            #[weak]
            form,
            #[upgrade_or]
            None,
            move |_| {
                form.check();
                None
            }
        ),
    );
    dialog
        .ask(|reply| {
            done.connect_clicked(glib::clone!(
                #[weak]
                form,
                move |_| {
                    if let Ok(change) = form.change() {
                        reply.send(change);
                    }
                }
            ));
        })
        .await
}

/// Поле, пояснення під ним і кнопка, які залежать від того, чи все в полі — теги.
struct Form {
    field: TagField,
    message: gtk::Label,
    done: gtk::Button,
    old: Vec<String>,
}

impl Form {
    /// Зміна від вибраного й набраного: кнопку натискають і тоді, коли останній тег ще не
    /// підтверджено.
    fn change(&self) -> Result<TagChange, Vec<String>> {
        let mut typed = self.field.chosen();
        typed.push(self.field.input().text().into());
        TagChange::between(&self.old, &typed)
    }

    fn check(&self) {
        let change = self.change();
        self.done.set_sensitive(change.is_ok());
        let message = change.err().map(|invalid| invalid_tags(&invalid));
        self.message.set_label(&message.unwrap_or_default());
    }
}

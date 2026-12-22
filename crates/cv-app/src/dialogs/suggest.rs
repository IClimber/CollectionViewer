//! Діалог, у якому ім'я набирають або вибирають зі списку.

use gtk::glib;
use gtk::prelude::*;

use super::{Dialog, Reply};
use crate::widgets::select::{clickable_rows, text_choices};
use crate::widgets::suggestions::matching;
use crate::widgets::{TextField, labelled, message, primary_button};

const WIDTH: i32 = 560;
const HEIGHT: i32 = 540;
/// Стільки списку видно, як би не зменшили вікно.
const MIN_LIST_HEIGHT: i32 = 120;

/// Список імен під полем: у ньому лишаються ті, у яких є набране, а набране повністю — вибране.
struct Names {
    /// Імена й те саме малими літерами.
    all: Vec<(String, String)>,
    shown: gtk::StringList,
    selected: gtk::SingleSelection,
}

impl Names {
    fn new(all: Vec<String>) -> Self {
        let (shown, selected) = text_choices();
        let all = all.into_iter().map(|name| {
            let key = name.to_lowercase();
            (name, key)
        });
        let names = Self {
            all: all.collect(),
            shown,
            selected,
        };
        names.show("");
        names
    }

    fn show(&self, typed: &str) {
        let typed = typed.trim().to_lowercase();
        let names = self.all.iter();
        let matching = matching(names.map(|(name, key)| (&**name, &**key)), &typed);
        self.shown.splice(0, self.shown.n_items(), &matching);
        let exact = (0..)
            .zip(&matching)
            .find(|(_, name)| name.to_lowercase() == typed);
        self.selected
            .set_selected(exact.map_or(gtk::INVALID_LIST_POSITION, |(position, _)| position));
    }
}

/// Вибране зі списку потрапляє в поле, а вже звідти — у відповідь.
fn choose(field: &TextField, name: &str) {
    field.set_text(name);
    field.input().grab_focus_without_selecting();
    field.input().set_position(-1);
}

/// Питає ім'я людини; `names` підказуються під полем. `None` — передумали.
pub async fn suggest(
    parent: &gtk::Window,
    title: &str,
    text: &str,
    names: Vec<String>,
) -> Option<String> {
    let dialog = Dialog::new(parent, title);
    dialog.window().set_default_size(WIDTH, HEIGHT);
    dialog.body().append(&message(text, &[]));
    let field = TextField::default();
    field.input().set_activates_default(true);
    dialog.body().append(&labelled("Name", &field));

    let names = Names::new(names);
    let list = gtk::ListView::builder()
        .model(&names.selected)
        .factory(&clickable_rows(glib::clone!(
            #[weak]
            field,
            move |name| choose(&field, name)
        )))
        .build();
    list.connect_activate(glib::clone!(
        #[weak]
        field,
        #[weak(rename_to = shown)]
        names.shown,
        move |_, position| {
            if let Some(name) = shown.string(position) {
                choose(&field, &name);
            }
        }
    ));
    let place = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .min_content_height(MIN_LIST_HEIGHT)
        .vexpand(true)
        .css_classes(["choices"])
        .child(&list)
        .build();
    dialog.body().append(&labelled("People", &place));

    dialog.add_cancel("Cancel");
    let done = primary_button("Continue");
    done.set_sensitive(false);
    dialog.add_default(&done);
    field.input().connect_changed(glib::clone!(
        #[weak]
        done,
        move |input| {
            done.set_sensitive(!input.text().trim().is_empty());
            names.show(&input.text());
        }
    ));
    field.grab_focus();
    dialog
        .ask(|reply: Reply<String>| {
            done.connect_clicked(glib::clone!(
                #[weak]
                field,
                move |_| reply.send(field.text().trim().to_owned())
            ));
        })
        .await
}

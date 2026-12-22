//! Закритий перелік варіантів.

use gtk::glib;
use gtk::prelude::*;

use super::label;

/// Поле, що відкриває перелік `options`; спершу вибрано перший.
#[must_use]
pub fn select(options: &[&str]) -> gtk::DropDown {
    let select = gtk::DropDown::from_strings(options);
    // Вибраний варіант виділено кольором, тож позначка, яку GTK ставить біля нього, зайва.
    select.set_list_factory(Some(&text_rows()));
    select
}

/// Рядки тексту, з яких вибрано щонайбільше один, а спершу — жодного.
pub(crate) fn text_choices() -> (gtk::StringList, gtk::SingleSelection) {
    let texts = gtk::StringList::default();
    let selected = gtk::SingleSelection::new(None::<gtk::StringList>);
    // До рядків: інакше перший із них одразу став би вибраним.
    selected.set_autoselect(false);
    selected.set_can_unselect(true);
    selected.set_model(Some(&texts));
    (texts, selected)
}

/// Рядки списку, у яких є лише текст.
pub(crate) fn text_rows() -> gtk::SignalListItemFactory {
    let rows = gtk::SignalListItemFactory::new();
    rows.connect_setup(|_, item| {
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(Some(&label("", &[])));
        }
    });
    rows.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        if let Some(text) = item.item().and_downcast::<gtk::StringObject>()
            && let Some(label) = item.child().and_downcast::<gtk::Label>()
        {
            label.set_label(&text.string());
        }
    });
    rows
}

/// Те саме, але `choose` ще й дістає текст рядка, по якому клацнули.
///
/// Не `single-click-activate`: він виділяє рядок уже під вказівником, і Enter узяв би його замість
/// набраного, а у спливному списку на X11 GTK ще й губить клік.
pub(crate) fn clickable_rows(
    choose: impl Fn(&str) + Clone + 'static,
) -> gtk::SignalListItemFactory {
    let rows = text_rows();
    rows.connect_setup(move |_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
            return;
        };
        let click = gtk::GestureClick::new();
        click.connect_released(glib::clone!(
            #[weak]
            item,
            #[strong]
            choose,
            move |_, _, _, _| {
                if let Some(text) = item.item().and_downcast::<gtk::StringObject>() {
                    choose(&text.string());
                }
            }
        ));
        if let Some(text) = item.child() {
            text.add_controller(click);
        }
    });
    rows
}

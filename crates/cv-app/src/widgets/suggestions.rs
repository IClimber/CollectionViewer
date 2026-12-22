//! Підказки під полем, доки в ньому набирають.

use gtk::prelude::*;
use gtk::{gdk, glib};

use super::select::{clickable_rows, text_choices};
use crate::tokens::{SIZE_CONTROL, SPACE_1};

/// Стільки підказок видно без прокрутки.
const VISIBLE: i32 = 8;

/// Ті з `options`, у яких є набране: спершу ті, що з нього починаються, а далі в заданому порядку.
/// Варіант — це його текст і той самий текст малими літерами; `typed` — теж малими.
pub(crate) fn matching<'a>(
    options: impl Iterator<Item = (&'a str, &'a str)>,
    typed: &str,
) -> Vec<&'a str> {
    let (mut starting, mut containing) = (Vec::new(), Vec::new());
    for (text, key) in options {
        if key.starts_with(typed) {
            starting.push(text);
        } else if key.contains(typed) {
            containing.push(text);
        }
    }
    starting.append(&mut containing);
    starting
}

/// Список під полем. Фокус лишається в тексті: підказки не заважають набирати далі.
#[derive(Debug)]
pub(crate) struct Suggestions {
    popup: gtk::Popover,
    options: gtk::StringList,
    highlighted: gtk::SingleSelection,
}

impl Default for Suggestions {
    fn default() -> Self {
        let (options, highlighted) = text_choices();
        let popup = gtk::Popover::builder()
            .css_classes(["suggestions"])
            .autohide(false)
            .can_focus(false)
            .has_arrow(false)
            .position(gtk::PositionType::Bottom)
            .build();
        popup.set_offset(0, SPACE_1);
        Self {
            popup,
            options,
            highlighted,
        }
    }
}

impl Suggestions {
    /// Прикріплює список до поля `field`; `choose` дістає підказку, по якій клацнули.
    pub(crate) fn attach(
        &self,
        field: &impl IsA<gtk::Widget>,
        choose: impl Fn(&str) + Clone + 'static,
    ) {
        let rows = clickable_rows(choose);
        let list = gtk::ListView::new(Some(self.highlighted.clone()), Some(rows));
        let scrolled = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(VISIBLE * SIZE_CONTROL)
            .child(&list)
            .build();
        self.popup.set_child(Some(&scrolled));
        self.popup.set_parent(field);
    }

    /// Від'єднує список від поля, яке зникає.
    pub(crate) fn detach(&self) {
        self.popup.unparent();
    }

    /// Ставить список під полем на всю його ширину. Поле з власною розкладкою кличе це щоразу,
    /// коли розкладається.
    pub(crate) fn place(&self) {
        if let Some(field) = self.popup.parent() {
            self.popup.set_size_request(field.width(), -1);
        }
        self.popup.present();
    }

    /// Показує підказки; якщо їх немає — ховає список. Жодну ще не підсвічено.
    pub(crate) fn show(&self, options: &[&str]) {
        self.options.splice(0, self.options.n_items(), options);
        self.highlighted.set_selected(gtk::INVALID_LIST_POSITION);
        if options.is_empty() {
            self.hide();
        } else {
            self.place();
            self.popup.popup();
        }
    }

    /// Ховає список; каже, чи було його видно.
    pub(crate) fn hide(&self) -> bool {
        let was_shown = self.popup.is_visible();
        self.popup.popdown();
        was_shown
    }

    /// Підсвічена підказка, якщо список видно.
    pub(crate) fn highlighted(&self) -> Option<glib::GString> {
        let option = self.options.string(self.highlighted.selected());
        option.filter(|_| self.popup.is_visible())
    }

    /// Підсвічує сусідню підказку, якщо клавіша про це; каже, чи так було.
    pub(crate) fn key_pressed(&self, key: gdk::Key) -> bool {
        match key {
            gdk::Key::Down | gdk::Key::KP_Down => self.highlight(1),
            gdk::Key::Up | gdk::Key::KP_Up => self.highlight(-1),
            _ => false,
        }
    }

    fn highlight(&self, step: i32) -> bool {
        if !self.popup.is_visible() {
            return false;
        }
        let last = self.options.n_items().saturating_sub(1);
        let selected = self.highlighted.selected();
        let next = match (selected, step) {
            (gtk::INVALID_LIST_POSITION, 1..) => 0,
            (gtk::INVALID_LIST_POSITION, _) => last,
            _ => selected.saturating_add_signed(step).min(last),
        };
        self.highlighted.set_selected(next);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::matching;

    #[test]
    fn options_starting_with_the_typed_text_come_first() {
        let options = [
            ("Ivanna", "ivanna"),
            ("Anna", "anna"),
            ("Марія", "марія"),
            ("Andrii", "andrii"),
        ];
        assert_eq!(
            matching(options.into_iter(), "an"),
            ["Anna", "Andrii", "Ivanna"]
        );
        assert_eq!(matching(options.into_iter(), "мар"), ["Марія"]);
        assert_eq!(matching(options.into_iter(), "").len(), 4);
    }
}

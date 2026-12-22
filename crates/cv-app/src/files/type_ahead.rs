//! Пошук у списку за першими літерами назви, які набирають просто з клавіатури.

use std::cell::RefCell;
use std::time::Duration;

use gtk::glib;
use gtk::subclass::prelude::*;

use super::{FileView, model};
use crate::widgets::show_text;

/// Після такої паузи наступна літера починає слово наново.
const PAUSE: Duration = Duration::from_secs(1);

/// Набрані літери.
#[derive(Debug, Default)]
pub struct Typed {
    text: RefCell<String>,
    timer: RefCell<Option<glib::SourceId>>,
}

impl FileView {
    /// Чи набирають зараз назву.
    pub(crate) fn is_typing(&self) -> bool {
        !self.imp().typed.text.borrow().is_empty()
    }

    /// Дописує літеру до набраного й виділяє файл, назва якого з нього починається.
    pub(crate) fn type_letter(&self, letter: char) {
        let imp = self.imp();
        imp.typed.text.borrow_mut().push(letter);
        let timer = glib::timeout_add_local_once(
            PAUSE,
            glib::clone!(
                #[weak(rename_to = view)]
                self,
                move || {
                    view.imp().typed.timer.take();
                    view.forget_typed();
                }
            ),
        );
        if let Some(previous) = imp.typed.timer.replace(Some(timer)) {
            previous.remove();
        }

        let text = imp.typed.text.borrow().clone();
        show_text(&imp.hint, &text);
        let Some(model) = self.model() else {
            return;
        };
        let (entries, with_tags) = (model.entries(), imp.with_tags.get());
        let current = self.main_selected(gtk::Bitset::minimum);
        let found = find(
            entries.len(),
            &text,
            current.map(|position| position as usize),
            |index, start| starts_with(&entries[index].shown_name(with_tags), start),
        );
        if let Some(found) = found {
            self.select_only(model::position(found));
        }
    }

    /// Набране забувається: наступна літера починає наново.
    pub(crate) fn forget_typed(&self) {
        let imp = self.imp();
        if let Some(timer) = imp.typed.timer.take() {
            timer.remove();
        }
        if !imp.typed.text.take().is_empty() {
            show_text(&imp.hint, "");
        }
    }
}

/// Де в списку назва, що починається з набраного `text`; регістр не важить.
///
/// Перша літера шукається після елемента `current` і далі по колу, наступні — від нього самого:
/// доки він підходить, вибір не перескакує. Та сама літера поспіль перебирає назви на неї.
/// `starts_with` каже, чи починається назва з цього номера на цей текст.
pub fn find(
    count: usize,
    text: &str,
    current: Option<usize>,
    starts_with: impl Fn(usize, &str) -> bool,
) -> Option<usize> {
    let pattern = text.to_lowercase();
    let first = pattern.chars().next()?;
    let is_repeated = pattern.chars().all(|character| character == first);
    let pattern = if is_repeated {
        &pattern[..first.len_utf8()]
    } else {
        &pattern
    };
    let start = match current {
        Some(current) if current < count => current + usize::from(is_repeated),
        _ => 0,
    };
    (start..count)
        .chain(0..start.min(count))
        .find(|&index| starts_with(index, pattern))
}

/// Чи починається назва на `pattern`, уже зведений до малих літер.
#[must_use]
pub fn starts_with(name: &str, pattern: &str) -> bool {
    let mut name = name.chars().flat_map(char::to_lowercase);
    pattern
        .chars()
        .all(|expected| name.next() == Some(expected))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAMES: [&str; 6] = ["Anna", "apple", "banana", "Blue", "Борщ", "борода"];

    fn found(text: &str, current: Option<usize>) -> Option<usize> {
        find(NAMES.len(), text, current, |index, pattern| {
            starts_with(NAMES[index], pattern)
        })
    }

    #[test]
    fn a_new_search_starts_after_the_current_and_goes_round() {
        assert_eq!(found("a", None), Some(0));
        assert_eq!(found("a", Some(0)), Some(1));
        assert_eq!(found("a", Some(1)), Some(0));
        assert_eq!(found("b", Some(5)), Some(2));
    }

    #[test]
    fn repeated_letters_go_through_the_names() {
        assert_eq!(found("bb", Some(2)), Some(3));
        assert_eq!(found("bbb", Some(3)), Some(2));
    }

    #[test]
    fn a_longer_text_keeps_the_current_while_it_fits() {
        assert_eq!(found("ap", Some(1)), Some(1));
        assert_eq!(found("bl", Some(2)), Some(3));
        assert_eq!(found("bo", Some(3)), None);
    }

    #[test]
    fn letters_match_in_any_case() {
        assert_eq!(found("БОР", None), Some(4));
        assert_eq!(found("боро", Some(4)), Some(5));
    }

    #[test]
    fn nothing_is_found_in_nothing() {
        assert_eq!(found("", Some(1)), None);
        assert_eq!(found("x", None), None);
        assert_eq!(find(0, "a", Some(3), |_, _| true), None);
    }
}

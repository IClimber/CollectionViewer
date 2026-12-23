//! Нова назва файла: поле просто над старою, доки її правлять.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashSet;

use cv_core::name::tags::split_name;
use cv_core::settings::DisplayMode;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};

use super::view::name_of;
use super::{Entry, FileView};
use crate::tokens::{BORDER_1, SIZE_CONTROL, SIZE_ROW, SPACE_2};
use crate::widgets::RenameField;

/// Поле й те, над чиєю назвою воно стоїть.
#[derive(Debug, Default)]
pub struct Renaming {
    field: RenameField,
    /// `None` — поле закрито.
    renamed: RefCell<Option<Renamed>>,
}

/// Файли, назву яких правлять.
#[derive(Debug)]
struct Renamed {
    /// Над яким із них стоїть поле і в якому він рядку.
    entry: Entry,
    position: u32,
    /// Усе, що було виділено, коли поле відкрили.
    entries: Vec<Entry>,
}

impl FileView {
    /// Поле нової назви.
    #[must_use]
    pub fn name_field(&self) -> &RenameField {
        &self.imp().renaming.field
    }

    /// Назва файла так, як її тут видно: з тегами чи без них.
    pub(crate) fn shown_name<'a>(&self, entry: &'a Entry) -> Cow<'a, str> {
        entry.shown_name(self.imp().with_tags.get())
    }

    /// Рядок, назву якого зараз правлять.
    pub(super) fn renamed_position(&self) -> Option<u32> {
        let renamed = self.imp().renaming.renamed.borrow();
        renamed.as_ref().map(|renamed| renamed.position)
    }

    /// Файли, для яких відкрито поле, хоч би що виділили відтоді, і чи назва в ньому спільна для
    /// кількох, а не вся назва одного. Тих, що вже зникли зі списку, тут немає.
    pub(crate) fn renamed(&self) -> Option<(Vec<Entry>, bool)> {
        let renamed = self.imp().renaming.renamed.borrow();
        let renamed = renamed.as_ref()?;
        let asked = renamed.entries.iter();
        let mut asked: HashSet<_> = asked
            .map(|entry| (entry.directory(), entry.name()))
            .collect();
        let listed = self.model()?.entries();
        let left = listed
            .iter()
            .filter(|entry| asked.remove(&(entry.directory(), entry.name())))
            .take(renamed.entries.len());
        Some((left.cloned().collect(), renamed.entries.len() > 1))
    }

    /// Відкриває поле над назвою виділеного. Кілька файлів дістають спільну назву, а розширення в
    /// кожного лишається своє, тож його в полі тоді немає.
    pub(crate) fn edit_name(&self) {
        let (Some(model), Some(position)) =
            (self.model(), self.main_selected(gtk::Bitset::maximum))
        else {
            return;
        };
        let Some(entry) = model.entry(position) else {
            return;
        };
        let entries = model.selected_entries();
        let is_pattern = entries.len() > 1;
        let stem = split_name(entry.name(), entry.is_directory()).stem;
        let text = if is_pattern {
            stem.into()
        } else {
            self.shown_name(&entry)
        };
        let selected = i32::try_from(stem.chars().count()).unwrap_or(0);
        let field = self.name_field();
        field.set_on_tile(self.imp().mode.get() == DisplayMode::IconView);
        field.set_name(&text, selected);
        self.set_renamed(Some(Renamed {
            entry,
            position,
            entries,
        }));
        field.grab_focus();
        // Обрізаний краєм файл показується цілим.
        self.reveal_selected(false);
    }

    /// Закриває поле; куди йде клавіатура, вирішує той, хто закриває.
    pub(crate) fn close_name_field(&self) {
        if self.renamed_position().is_some() {
            self.set_renamed(None);
        }
    }

    /// Після змін у списку поле лишається над тим самим файлом, а коли його вже немає —
    /// закривається.
    pub(super) fn follow_renamed(&self) {
        let Some(renamed) = self.imp().renaming.renamed.take() else {
            return;
        };
        let position = self.model().and_then(|model| {
            let is_in_place = model
                .entry(renamed.position)
                .is_some_and(|entry| entry.is_at_same_path(&renamed.entry));
            if is_in_place {
                Some(renamed.position)
            } else {
                model.position_of(&renamed.entry.path())
            }
        });
        self.set_renamed(position.map(|position| Renamed {
            position,
            ..renamed
        }));
        if position.is_some() {
            self.reveal_selected(false);
        }
    }

    fn set_renamed(&self, renamed: Option<Renamed>) {
        let is_open = renamed.is_some();
        // Раніше за поле: сховане віддає клавіатуру, і вікно закриває його ще раз.
        self.imp().renaming.renamed.replace(renamed);
        self.name_field().set_visible(is_open);
        self.mark_renamed();
    }

    /// Ставить поле на місце, щоразу як список розкладається чи прокручується.
    pub(super) fn connect_name_field(&self, overlay: &gtk::Overlay) {
        let field = self.name_field();
        field.set_visible(false);
        overlay.add_overlay(field);
        overlay.connect_get_child_position(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[upgrade_or]
            None,
            move |overlay, child| {
                (child == view.name_field()).then(|| view.place_of_name_field(overlay))
            }
        ));
        self.imp()
            .scroller
            .vadjustment()
            .connect_value_changed(glib::clone!(
                #[weak(rename_to = view)]
                self,
                #[weak]
                overlay,
                move |_| {
                    if view.renamed_position().is_some() {
                        overlay.queue_allocate();
                    }
                }
            ));

        // Доки назву правлять, коліщатко список не прокручує.
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::BOTH_AXES);
        wheel.set_propagation_phase(gtk::PropagationPhase::Capture);
        wheel.connect_scroll(glib::clone!(
            #[weak(rename_to = view)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, _, _| {
                if view.renamed_position().is_some() {
                    glib::Propagation::Stop
                } else {
                    glib::Propagation::Proceed
                }
            }
        ));
        self.imp().scroller.add_controller(wheel);
    }

    /// Місце поля: текст у ньому стоїть там, де була назва.
    fn place_of_name_field(&self, overlay: &gtk::Overlay) -> gdk::Rectangle {
        self.renamed_place(overlay).unwrap_or_else(|| {
            // Файла немає на екрані, тож і поле — за краєм.
            gdk::Rectangle::new(0, overlay.height(), overlay.width(), SIZE_CONTROL)
        })
    }

    #[allow(clippy::cast_possible_truncation)]
    fn renamed_place(&self, overlay: &gtk::Overlay) -> Option<gdk::Rectangle> {
        let cell = self.cell_of(self.renamed_position()?)?;
        let name = name_of(&cell)?.compute_bounds(overlay)?;
        // Текст поля стоїть просто на назві, а саме воно виходить за неї на свої відступи.
        let (left, top, right) = match self.imp().mode.get() {
            DisplayMode::ListView => (SPACE_2 + BORDER_1, (SIZE_CONTROL - SIZE_ROW) / 2, 0),
            DisplayMode::IconView => (SPACE_2, SPACE_2, SPACE_2),
        };
        let x = name.x().round() as i32 - left;
        let y = name.y().round() as i32 - top;
        let width = name.width().round() as i32 + left + right;
        let (_, height, _, _) = self.name_field().measure(gtk::Orientation::Vertical, width);
        // Нижче краю списку поле не росте: далі текст прокручується в ньому самому.
        let height = height.min(overlay.height() - y).max(SIZE_CONTROL);
        Some(gdk::Rectangle::new(x, y, width, height))
    }
}

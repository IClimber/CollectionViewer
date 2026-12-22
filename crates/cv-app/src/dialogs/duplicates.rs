//! Що вважати дублікатами й де їх шукати.

use std::cell::Cell;

use cv_collection::duplicates::Grouping;
use gtk::prelude::*;

use super::fields::{distance, distance_field, is_whole_collection, scope_choice};
use super::{Dialog, Reply};
use crate::widgets::{Choice, SliderField, labelled, primary_button};

const WIDTH: i32 = 480;
/// Більша відстань уже нічого не означає: файли просто різні.
const MAX_DISTANCE: i32 = 32;

/// Як шукати дублікати.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DuplicateSearch {
    /// На скільки бітів можуть відрізнятися перцептивні хеші.
    pub max_distance: u32,
    /// Як збирати схожі файли в групи.
    pub grouping: Grouping,
    /// Уся колекція, а не поточна тека з підтеками.
    pub whole_collection: bool,
}

impl Default for DuplicateSearch {
    fn default() -> Self {
        Self {
            max_distance: 0,
            grouping: Grouping::Exclusive,
            whole_collection: false,
        }
    }
}

struct Fields {
    distance: SliderField,
    grouping: Choice,
    scope: Choice,
}

impl Fields {
    fn new(options: DuplicateSearch) -> Self {
        let grouping = Choice::with_tips(&[
            (
                "Each file in one group",
                "A file and all not yet grouped files similar to it",
            ),
            (
                "Every similar pair",
                "A file and the files similar to it that are not yet in one group with it \
                 (files may repeat)",
            ),
        ]);
        grouping.set_selected(u32::from(options.grouping == Grouping::AllPairs));
        Self {
            distance: distance_field(MAX_DISTANCE, options.max_distance),
            grouping,
            scope: scope_choice(options.whole_collection),
        }
    }

    fn read(&self) -> DuplicateSearch {
        DuplicateSearch {
            max_distance: distance(&self.distance),
            grouping: if self.grouping.selected() == 0 {
                Grouping::Exclusive
            } else {
                Grouping::AllPairs
            },
            whole_collection: is_whole_collection(&self.scope),
        }
    }
}

/// Питає, як шукати дублікати. Вибране лишається в `options`, навіть якщо шукати передумали:
/// наступне вікно відкриється з ним. `false` — передумали.
pub async fn duplicates(parent: &gtk::Window, options: &Cell<DuplicateSearch>) -> bool {
    let dialog = Dialog::new(parent, "Find duplicates");
    dialog.window().set_default_width(WIDTH);
    let fields = Fields::new(options.get());
    dialog.body().append(&fields.distance);
    dialog.body().append(&labelled("Groups", &fields.grouping));
    dialog.body().append(&labelled("Search in", &fields.scope));

    dialog.add_cancel("Cancel");
    let search = primary_button("Search");
    dialog.add_default(&search);
    fields.distance.grab_focus();
    let answer = dialog
        .ask(|reply: Reply<()>| {
            search.connect_clicked(move |_| reply.send(()));
        })
        .await;
    options.set(fields.read());
    answer.is_some()
}

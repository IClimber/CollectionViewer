//! Поля, однакові у вікнах пошуку й дублікатів.

use gtk::prelude::*;

use crate::widgets::{Choice, SliderField};

/// На скільки бітів можуть відрізнятися перцептивні хеші.
pub(super) fn distance_field(max: i32, distance: u32) -> SliderField {
    let field = SliderField::new("Max distance", 0, max);
    field.set_ends("Same", "Similar");
    field.set_tooltip_text(Some("How many bits of p_hash may differ"));
    field.set_value(i32::try_from(distance).unwrap_or(max));
    field
}

/// Відстань, поставлена в полі.
pub(super) fn distance(field: &SliderField) -> u32 {
    field.value().unsigned_abs()
}

/// Де шукати.
pub(super) fn scope_choice(whole_collection: bool) -> Choice {
    let choice = Choice::new(&["Current folder and subfolders", "Whole collection"]);
    choice.set_selected(u32::from(whole_collection));
    choice
}

/// Чи вибрано всю колекцію.
pub(super) fn is_whole_collection(scope: &Choice) -> bool {
    scope.selected() == 1
}

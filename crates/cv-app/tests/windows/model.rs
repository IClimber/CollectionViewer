//! Модель списку файлів.

use std::cell::RefCell;
use std::rc::Rc;

use cv_app::files::listing::Patch;
use cv_app::files::{Entry, FileModel};
use gtk::gio::prelude::*;

/// Файли з такими назвами в справжній теці.
fn entries(folder: &std::path::Path, names: &[&str]) -> Vec<Entry> {
    names
        .iter()
        .map(|name| {
            let path = folder.join(name);
            std::fs::write(&path, "").unwrap();
            Entry::at(path.to_str().unwrap()).unwrap()
        })
        .collect()
}

fn selected(model: &FileModel) -> Vec<String> {
    let entries = model.selected_entries();
    entries
        .iter()
        .map(|entry| entry.name().to_owned())
        .collect()
}

fn model(folder: &std::path::Path, names: &[&str]) -> FileModel {
    let model = FileModel::default();
    model.replace(entries(folder, names));
    model
}

#[gtk::test]
fn an_update_touches_only_changed_rows_and_keeps_the_selection() {
    let folder = tempfile::tempdir().unwrap();
    let model = model(folder.path(), &["a", "b", "c", "d"]);
    model.select_where(|entry| entry.name() != "a");
    let signals = Rc::new(RefCell::new(Vec::new()));
    model.connect_items_changed({
        let signals = Rc::clone(&signals);
        move |_, position, removed, added| {
            signals.borrow_mut().push((position, removed, added));
        }
    });

    // «b» зникла, «c» змінилася, «e» додалася.
    let patch = |removed, added: &[&str]| Patch {
        removed,
        added: entries(folder.path(), added),
    };
    model.update(vec![patch(1..3, &["c"]), patch(4..4, &["e"])]);

    assert_eq!(*signals.borrow(), [(4, 0, 1), (1, 2, 1)]);
    let entries = model.entries();
    let names: Vec<_> = entries.iter().map(Entry::name).collect();
    assert_eq!(names, ["a", "c", "d", "e"]);
    assert_eq!(selected(&model), ["c", "d"]);
}

#[gtk::test]
fn a_changed_file_stays_selected_wherever_it_moves() {
    let folder = tempfile::tempdir().unwrap();
    let model = model(folder.path(), &["a", "b", "c", "d"]);
    let patch = |removed, added: &[&str]| Patch {
        removed,
        added: entries(folder.path(), added),
    };
    model.select_where(|entry| entry.name() == "a" || entry.name() == "c");
    // «a» — у кінець, а «d», якого не виділяли, — на початок.
    model.update(vec![patch(0..1, &["d"]), patch(3..4, &["a"])]);
    assert_eq!(selected(&model), ["c", "a"]);
    // І назад, угору.
    model.update(vec![patch(0..1, &["a"]), patch(3..4, &["d"])]);
    assert_eq!(selected(&model), ["a", "c"]);
}

#[gtk::test]
fn inverting_selects_exactly_the_rest() {
    let folder = tempfile::tempdir().unwrap();
    let model = model(folder.path(), &["a", "b", "c", "d"]);
    model.select_where(|entry| entry.name() == "b");
    model.invert_selection();
    assert_eq!(selected(&model), ["a", "c", "d"]);
    model.invert_selection();
    assert_eq!(selected(&model), ["b"]);
}

#[gtk::test]
fn removed_files_leave_the_selection_of_the_rest() {
    let folder = tempfile::tempdir().unwrap();
    let model = model(folder.path(), &["a", "b", "c", "d", "e"]);
    model.select_where(|entry| entry.name() >= "c");
    model.remove(|entry| ["a", "b", "d"].contains(&entry.name()));
    assert_eq!(model.n_items(), 2);
    assert_eq!(selected(&model), ["c", "e"]);
}

#[gtk::test]
fn a_file_shown_twice_is_selected_once() {
    let folder = tempfile::tempdir().unwrap();
    let model = model(folder.path(), &["a", "b", "a"]);
    model.select_where(|_| true);
    assert_eq!(model.selected_count(), 3);
    assert_eq!(selected(&model), ["a", "b"]);
}

#[gtk::test]
fn files_removed_all_over_the_list_leave_the_selection_of_the_rest() {
    let folder = tempfile::tempdir().unwrap();
    let names: Vec<_> = (0..400).map(|index| format!("{index:03}")).collect();
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    let model = model(folder.path(), &names);
    model.select_where(|entry| entry.name() >= "390");
    let mut index = 0;
    model.remove(|_| {
        index += 1;
        index % 2 == 0
    });
    assert_eq!(model.n_items(), 200);
    assert_eq!(selected(&model), ["390", "392", "394", "396", "398"]);
}

#[gtk::test]
fn a_replaced_file_keeps_its_row_and_selection() {
    let folder = tempfile::tempdir().unwrap();
    let model = model(folder.path(), &["a", "b", "c"]);
    model.select_where(|entry| entry.name() == "b");
    model.replace_where(|entry| {
        let place = folder.path().join("z");
        (entry.name() == "b").then(|| entry.moved_to(place.to_str().unwrap()))
    });
    assert_eq!(selected(&model), ["z"]);
    assert_eq!(model.entry(1).unwrap().name(), "z");
}

#[gtk::test]
fn the_same_folder_read_again_keeps_the_names_selected() {
    let folder = tempfile::tempdir().unwrap();
    let model = model(folder.path(), &["a", "b", "c"]);
    model.select_where(|entry| entry.name() != "b");
    model.replace_same(entries(folder.path(), &["c", "d", "a"]));
    assert_eq!(selected(&model), ["c", "a"]);
}

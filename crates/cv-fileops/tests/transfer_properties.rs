//! План перенесення на випадкових деревах: що б там не лежало, нічого не губиться, скасування
//! повертає все як було, а колекція збігається з диском.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::collections::BTreeSet;
use std::fs;

use common::Desk;
use cv_fileops::transfer::{Conflict, Transfer};
use proptest::prelude::*;

/// Шлях із кількох назв; назв мало, щоб вони часто збігалися.
fn path() -> impl Strategy<Value = String> {
    let name = prop::sample::select(vec!["a", "b", "c {#t}.txt", "c (2) {#t}.txt", "a - Copy"]);
    prop::collection::vec(name, 1..4).prop_map(|names| names.join("/"))
}

/// Пише файли, для яких є місце: файл не може бути текою. Вміст кожного — його шлях.
fn write_tree(desk: &Desk, folder: &str, paths: &BTreeSet<String>) {
    desk.write(&format!("{folder}/"));
    for path in paths {
        let full = format!("{folder}/{path}");
        let full_path = desk.path(&full);
        let is_free = fs::create_dir_all(cv_core::path::parent(&full_path)).is_ok()
            && !fs::exists(&full_path).unwrap();
        if is_free {
            fs::write(&full_path, &full).unwrap();
        }
    }
}

fn names_in(desk: &Desk, folder: &str) -> Vec<String> {
    let names = fs::read_dir(desk.path(folder)).unwrap();
    let mut names: Vec<String> = names
        .map(|entry| {
            desk.path(&format!(
                "{folder}/{}",
                entry.unwrap().file_name().display()
            ))
        })
        .collect();
    names.sort();
    names
}

fn texts(tree: &[String]) -> BTreeSet<&str> {
    tree.iter()
        .filter_map(|file| file.split_once('=').map(|(_, text)| text))
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 150, ..ProptestConfig::default() })]

    #[test]
    fn nothing_is_lost_and_undo_brings_everything_back(
        first in prop::collection::btree_set(path(), 1..8),
        second in prop::collection::btree_set(path(), 0..5),
        there in prop::collection::btree_set(path(), 0..8),
        moves in any::<bool>(),
        conflict in prop::sample::select(vec![Conflict::Replace, Conflict::Skip, Conflict::KeepBoth]),
    ) {
        let desk = Desk::closed(&[]);
        write_tree(&desk, "src", &first);
        write_tree(&desk, "other", &second);
        write_tree(&desk, "dst", &there);
        desk.app.open();
        let before = [desk.tree("src"), desk.tree("other")];
        let dst_before = desk.tree("dst");

        let transfer = Transfer {
            // Елементи з двох тек, як у результатах пошуку.
            sources: [names_in(&desk, "src"), names_in(&desk, "other")].concat(),
            directory: desk.path("dst"),
            moves,
        };
        let mut operation = desk.run(transfer.plan(conflict, &desk.cancel).unwrap());

        let after = [desk.tree("src"), desk.tree("other"), desk.tree("dst")].concat();
        let kept = texts(&after);
        for file in texts(&before.concat()) {
            prop_assert!(kept.contains(file), "зник {file}");
        }
        if !moves {
            prop_assert_eq!(&[desk.tree("src"), desk.tree("other")], &before);
        }
        if conflict != Conflict::Replace {
            for file in &dst_before {
                prop_assert!(file.ends_with('/') || desk.tree("dst").contains(file), "змінився {file}");
            }
        }

        if operation.can_undo() {
            desk.undo(&mut operation);
        }
        prop_assert_eq!(&[desk.tree("src"), desk.tree("other")], &before);
        if conflict != Conflict::Replace {
            prop_assert_eq!(desk.tree("dst"), dst_before);
        }
    }
}

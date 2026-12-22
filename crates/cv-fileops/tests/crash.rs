//! Програму вбито посеред файлової операції: під час наступного відкриття колекція знову
//! збігається з диском, а жоден файл не зникає.
//!
//! Процес-дитина вбиває себе сам, коли доходить до звіту поступу з потрібним номером, і так з
//! кожним звітом кожної операції.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::cell::Cell;

use common::collection::app::open;
use common::collection::run_child;
use common::{Desk, FakeTrash, assert_ok, tree};
use cv_collection::host::Host;
use cv_core::cancel::Cancel;
use cv_fileops::operation::{Context, FileOperation};
use cv_fileops::transfer::{Conflict, Transfer};
use rustix::process::{Signal, getpid, kill_process};

const ROOT: &str = "CRASH_ROOT";
const OTHER: &str = "CRASH_OTHER";
const SCENARIO: &str = "CRASH_SCENARIO";
const POINT: &str = "CRASH_POINT";

const FILES: [&str; 6] = [
    "src/a {#t}.jpg=1",
    "src/dir/b.jpg=2",
    "src/dir/deep/c.jpg=3",
    "dst/a {#t}.jpg=old",
    "dst/dir/b.jpg=old",
    "keep.jpg=4",
];

fn transfer(sources: &[String], directory: String, moves: bool) -> FileOperation {
    let transfer = Transfer {
        sources: sources.to_vec(),
        directory,
        moves,
    };
    transfer.plan(Conflict::Replace, &Cancel::new()).unwrap()
}

fn operation(scenario: &str, root: &str, other: &str) -> FileOperation {
    let sources = ["src/a {#t}.jpg", "src/dir"].map(|path| format!("{root}/{path}"));
    match scenario {
        "copy" => transfer(&sources, format!("{root}/dst"), false),
        "move" => transfer(&sources, format!("{root}/dst"), true),
        "move out" => transfer(&sources, other.to_owned(), true),
        "rename" => {
            let names = ["x {#n}.jpg", "y"].map(str::to_owned);
            FileOperation::rename(sources.into_iter().zip(names).collect()).unwrap()
        }
        "delete" => FileOperation::delete(sources.to_vec()),
        "link" => FileOperation::link(sources.to_vec(), root),
        other => panic!("невідомий сценарій: {other}"),
    }
}

/// Не тест, а процес, який помирає; без змінних середовища нічого не робить.
#[test]
fn child() {
    let Ok(root) = std::env::var(ROOT) else {
        return;
    };
    let other = std::env::var(OTHER).unwrap();
    let scenario = std::env::var(SCENARIO).unwrap();
    let left = Cell::new(std::env::var(POINT).unwrap().parse::<u32>().unwrap());
    let host = Host::new();
    open(&host, &root).unwrap();

    let report = |_: Option<f64>, _: &str| {
        if left.get() == 0 {
            kill_process(getpid(), Signal::KILL).unwrap();
        }
        left.set(left.get() - 1);
    };
    let context = Context {
        host: &host,
        trash: &FakeTrash::new(),
        cancel: &Cancel::new(),
        report: &report,
        gone: &|_, _| (),
        size_unit_limit: 4096,
    };
    let mut operation = operation(&scenario, &root, &other);
    assert_ok(&operation.run(&context));
    if operation.can_undo() {
        assert_ok(&operation.undo(&context));
    }
    host.close().unwrap();
}

/// Повертає, скільки разів процес загинув, перш ніж дійшов до кінця.
fn crash_everywhere(scenario: &str) -> u32 {
    for point in 0.. {
        let desk = Desk::of(&FILES);
        let kept = desk.app.element("keep.jpg").id;
        desk.app.commit("dst/dir/b.jpg", "old thumbnail", 9);
        desk.app.host.close().unwrap();

        let is_finished = run_child(&[
            (ROOT, desk.path("").as_str()),
            (OTHER, desk.other("").as_str()),
            (SCENARIO, scenario),
            (POINT, point.to_string().as_str()),
        ]);

        desk.app.open();
        desk.check();
        assert_eq!(desk.app.element("keep.jpg").id, kept);
        if scenario != "delete" {
            // Кожен файл, що був у `src`, досі десь цілий.
            let everything = [desk.tree(""), tree(&desk.other(""))].concat();
            for text in ["=1", "=2", "=3"] {
                let is_kept = everything.iter().any(|file| file.ends_with(text));
                assert!(is_kept, "{scenario} {point}: {everything:?}");
            }
        }
        // Новий файл на місці заміненого не дістає його даних.
        let replaced = desk.tree("dst").contains(&"dir/b.jpg=2".to_owned());
        if replaced {
            assert_eq!(
                desk.app.element("dst/dir/b.jpg").p_hash,
                None,
                "{scenario} {point}"
            );
        }
        if is_finished {
            return point;
        }
    }
    unreachable!()
}

#[test]
fn interrupted_transfers_are_reconciled() {
    for scenario in ["copy", "move", "move out"] {
        assert!(crash_everywhere(scenario) > 20, "{scenario}");
    }
}

#[test]
fn other_interrupted_operations_are_reconciled() {
    for scenario in ["rename", "delete", "link"] {
        assert!(crash_everywhere(scenario) > 5, "{scenario}");
    }
}

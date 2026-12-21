//! Програма гине посеред операції: наступне відкриття має узгодити базу з диском.
//!
//! Дочірній процес — цей самий тест, запущений ще раз: він робить операцію й гине в заданій
//! точці без жодного прибирання.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs;
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::Command;

use cv_collection::error::Error;
use cv_collection::host::Host;
use cv_collection::operation::{Change, Operation, Outcome, StepPlan};
use cv_core::cancel::Cancel;

use common::app::{App, copy, open, step};

const ROOT: &str = "CV_CRASH_ROOT";
const SCENARIO: &str = "CV_CRASH_SCENARIO";
const POINT: &str = "CV_CRASH_POINT";

const SIGKILL: i32 = 9;

/// Гине, якщо дійшла черга саме до цієї точки.
struct Crash {
    left: usize,
}

impl Crash {
    fn point(&mut self) {
        if self.left == 0 {
            // Не `abort`: після нього система ще секунду знімає дамп пам'яті.
            let id = std::process::id().to_string();
            Command::new("kill").args(["-KILL", &id]).status().unwrap();
            unreachable!("SIGKILL не перехопити");
        }
        self.left -= 1;
    }
}

fn moved(from: &str, to: &str, partly: bool) -> StepPlan {
    StepPlan {
        change: Change::Moved {
            from: from.to_owned(),
            to: to.to_owned(),
        },
        partly,
    }
}

/// Дочірній процес. Сам по собі нічого не робить.
#[test]
fn child() {
    let Ok(root) = std::env::var(ROOT) else {
        return;
    };
    let scenario = std::env::var(SCENARIO).unwrap();
    let mut crash = Crash {
        left: std::env::var(POINT).unwrap().parse().unwrap(),
    };
    let host = Host::new();
    open(&host, &root).unwrap();

    crash.point();
    match scenario.as_str() {
        "delete" => {
            let files = ["a/1.jpg", "a/sub/2.jpg", "b.jpg"].map(|file| format!("{root}/{file}"));
            let steps = files.clone().map(|file| StepPlan {
                change: Change::Deleted(file),
                partly: true,
            });
            let mut operation = Operation::new(&host, steps.into());
            for (index, file) in files.iter().enumerate() {
                step(&mut operation, index, || {
                    crash.point();
                    fs::remove_file(file).unwrap();
                    crash.point();
                });
                crash.point();
            }
        }
        "move" => {
            let (from, to) = (format!("{root}/a"), format!("{root}/new {{#t}}"));
            let mut operation = Operation::new(&host, vec![moved(&from, &to, false)]);
            step(&mut operation, 0, || {
                crash.point();
                fs::rename(&from, &to).unwrap();
                crash.point();
            });
            crash.point();
        }
        // Копіювання теки й видалення оригіналу частинами, як на інший том.
        "carry" => {
            let (from, to) = (format!("{root}/a"), format!("{root}/c"));
            let mut operation = Operation::new(&host, vec![moved(&from, &to, true)]);
            step(&mut operation, 0, || {
                crash.point();
                fs::create_dir(&to).unwrap();
                fs::copy(format!("{from}/1.jpg"), format!("{to}/1.jpg")).unwrap();
                crash.point();
                copy(
                    Path::new(&format!("{from}/sub")),
                    Path::new(&format!("{to}/sub")),
                );
                fs::remove_file(format!("{from}/1.jpg")).unwrap();
                crash.point();
                fs::remove_dir_all(&from).unwrap();
                crash.point();
            });
            crash.point();
        }
        "replace" => {
            let (from, to) = (format!("{root}/a/1.jpg"), format!("{root}/b.jpg"));
            let plan = StepPlan {
                change: Change::Copied {
                    from: from.clone(),
                    to: to.clone(),
                },
                partly: true,
            };
            Operation::run(&host, plan, &mut |_| (), &Cancel::new(), |step| {
                crash.point();
                fs::remove_file(&to)?;
                crash.point();
                step.replaced();
                crash.point();
                fs::write(&to, "half")?;
                crash.point();
                Ok::<_, Error>(Outcome::Done)
            })
            .unwrap();
        }
        other => panic!("невідомий сценарій: {other}"),
    }
    crash.point();
    host.close().unwrap();
    crash.point();
}

/// Запускає сценарій з усіма точками загибелі; каже, скільки їх було.
fn crash_everywhere(scenario: &str) -> usize {
    for point in 0.. {
        let app = App::of(&["a/1.jpg", "a/sub/2.jpg", "b.jpg", "keep/3 {#k}.jpg"]);
        let kept = app.element("keep/3 {#k}.jpg").id;
        app.commit("b.jpg", "b", 1);
        app.host.close().unwrap();

        let output = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "child", "--test-threads=1"])
            .env(ROOT, app.path(""))
            .env(SCENARIO, scenario)
            .env(POINT, point.to_string())
            .output()
            .unwrap();
        let is_finished = output.status.success();
        assert!(
            is_finished || output.status.signal() == Some(SIGKILL),
            "{scenario} {point}: {}",
            String::from_utf8_lossy(&output.stdout)
        );

        app.open();
        app.assert_matches_disk();
        assert_eq!(app.journal(), [""; 0], "{scenario} {point}");
        assert_eq!(app.element("keep/3 {#k}.jpg").id, kept);
        // Інший файл на місці старого не дістає його даних.
        if fs::read_to_string(app.path("b.jpg")).is_ok_and(|text| text == "half") {
            assert_eq!(app.element("b.jpg").p_hash, None, "{scenario} {point}");
            assert_eq!(app.thumbnail("b.jpg"), None, "{scenario} {point}");
        }
        let check = app.strings("PRAGMA integrity_check");
        assert_eq!(check, ["ok"], "{scenario} {point}");
        if is_finished {
            return point;
        }
    }
    unreachable!()
}

#[test]
fn an_interrupted_deletion_is_reconciled() {
    assert_eq!(crash_everywhere("delete"), 12);
}

#[test]
fn an_interrupted_move_is_reconciled() {
    assert_eq!(crash_everywhere("move"), 6);
}

#[test]
fn an_interrupted_move_to_another_volume_is_reconciled() {
    assert_eq!(crash_everywhere("carry"), 8);
}

#[test]
fn an_interrupted_replacement_does_not_keep_the_data_of_the_old_file() {
    assert_eq!(crash_everywhere("replace"), 7);
}

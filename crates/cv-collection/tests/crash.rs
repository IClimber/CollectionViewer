//! Програма гине посеред операції: наступне відкриття має узгодити базу з диском.
//!
//! Дочірній процес — цей самий тест, запущений ще раз: він робить операцію й гине в заданій
//! точці без жодного прибирання.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::SystemTime;

use cv_collection::host::Host;
use cv_collection::operation::{Change, Operation, StepPlan};

use common::app::{App, copy, open, step};
use common::run_child;

const ROOT: &str = "CV_CRASH_ROOT";
const SCENARIO: &str = "CV_CRASH_SCENARIO";
const POINT: &str = "CV_CRASH_POINT";

/// Файли, для яких уже є мініатюра й `p_hash`; уміст файла — той самий, що в мініатюри.
const MEDIA: [(&str, &str, i64); 3] = [
    ("b.jpg", "b", 1),
    ("a/1.jpg", "a1", 2),
    ("a/sub/2.jpg", "a two", 3),
];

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
            replaces: false,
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
    play(&scenario, &host, &root, &mut crash);
    crash.point();
    host.close().unwrap();
    crash.point();
}

fn play(scenario: &str, host: &Host, root: &str, crash: &mut Crash) {
    match scenario {
        "delete" => {
            let files = ["a/1.jpg", "a/sub/2.jpg", "b.jpg"].map(|file| format!("{root}/{file}"));
            let steps = files.clone().map(|file| StepPlan {
                change: Change::Deleted(file),
                partly: true,
            });
            let mut operation = Operation::new(host, steps.into());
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
            let mut operation = Operation::new(host, vec![moved(&from, &to, false)]);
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
            let mut operation = Operation::new(host, vec![moved(&from, &to, true)]);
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
                    from,
                    to: to.clone(),
                    replaces: true,
                },
                partly: true,
            };
            let draft = format!("{root}/.draft");
            step(&mut Operation::new(host, vec![plan]), 0, || {
                crash.point();
                fs::write(&draft, "new").unwrap();
                crash.point();
                fs::rename(&draft, &to).unwrap();
                crash.point();
            });
        }
        "move over" => {
            let (from, to) = (format!("{root}/a/1.jpg"), format!("{root}/b.jpg"));
            let plan = StepPlan {
                change: Change::Moved {
                    from: from.clone(),
                    to: to.clone(),
                    replaces: true,
                },
                partly: false,
            };
            step(&mut Operation::new(host, vec![plan]), 0, || {
                crash.point();
                fs::rename(&from, &to).unwrap();
                crash.point();
            });
            crash.point();
        }
        "touched" => touched(host, root, crash),
        "swap" => swap(host, root, crash),
        other => panic!("невідомий сценарій: {other}"),
    }
}

/// Два файли замінюються копіями, а другий доти ще змінила інша програма.
fn touched(host: &Host, root: &str, crash: &mut Crash) {
    let targets = ["a/1.jpg", "b.jpg"].map(|file| format!("{root}/{file}"));
    let plans = targets.clone().map(|to| StepPlan {
        change: Change::Copied {
            from: "/nowhere".to_owned(),
            to,
            replaces: true,
        },
        partly: true,
    });
    let mut operation = Operation::new(host, plans.into());
    for (index, to) in targets.iter().enumerate() {
        step(&mut operation, index, || {
            crash.point();
            fs::write(to, "new").unwrap();
            crash.point();
        });
        if index == 0 {
            let next = fs::File::open(&targets[1]).unwrap();
            next.set_modified(SystemTime::UNIX_EPOCH).unwrap();
        }
        crash.point();
    }
}

/// Двоє міняються назвами через третю: кожен шлях у журналі двічі.
fn swap(host: &Host, root: &str, crash: &mut Crash) {
    let [a, b, spare] = ["a/1.jpg", "b.jpg", "spare.jpg"].map(|file| format!("{root}/{file}"));
    let moves = [(&b, &spare), (&a, &b), (&spare, &a)];
    let plans = moves.map(|(from, to)| moved(from, to, false));
    let mut operation = Operation::new(host, plans.into());
    for (index, (from, to)) in moves.into_iter().enumerate() {
        step(&mut operation, index, || {
            crash.point();
            fs::rename(from, to).unwrap();
            crash.point();
        });
        crash.point();
    }
}

/// Запускає сценарій з усіма точками загибелі; каже, скільки їх було.
fn crash_everywhere(scenario: &str) -> usize {
    for point in 0.. {
        let app = App::of(&["a/1.jpg", "a/sub/2.jpg", "b.jpg", "keep/3 {#k}.jpg"]);
        let kept = app.element("keep/3 {#k}.jpg").id;
        for (file, text, p_hash) in MEDIA {
            fs::write(app.path(file), text).unwrap();
            app.commit(file, text, p_hash);
        }
        app.host.close().unwrap();

        let is_finished = run_child(&[
            (ROOT, app.path("").as_str()),
            (SCENARIO, scenario),
            (POINT, point.to_string().as_str()),
        ]);

        app.open();
        app.assert_matches_disk();
        assert_eq!(app.journal(), [""; 0], "{scenario} {point}");
        assert_eq!(app.element("keep/3 {#k}.jpg").id, kept);
        // Дані файла йдуть за ним, хоч би де його застало, а чужих не дістає ніхто. Лише теку,
        // що лежить частинами у двох місцях, докладено як нову.
        let is_split = app.has("a") && app.has("c");
        for path in app.paths() {
            let Ok(text) = fs::read_to_string(app.path(&path)) else {
                continue;
            };
            let (actual, thumbnail) = (app.element(&path).p_hash, app.thumbnail(&path));
            if let Some((_, _, p_hash)) = MEDIA.iter().find(|(_, own, _)| *own == text) {
                let is_lost = is_split && actual.is_none();
                assert!(
                    is_lost || actual == Some(*p_hash),
                    "{scenario} {point} {path}"
                );
                assert!(
                    is_lost || thumbnail == Some(text),
                    "{scenario} {point} {path}"
                );
            } else {
                assert_ne!(actual, Some(1), "{scenario} {point} {path}");
                assert_ne!(thumbnail.as_deref(), Some("b"), "{scenario} {point} {path}");
            }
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
    assert_eq!(crash_everywhere("replace"), 6);
}

#[test]
fn an_interrupted_replacement_by_a_move_brings_the_data_of_the_moved_file() {
    assert_eq!(crash_everywhere("move over"), 6);
}

#[test]
fn an_interrupted_swap_of_names_is_reconciled() {
    assert_eq!(crash_everywhere("swap"), 12);
}

#[test]
fn a_file_changed_before_its_replacement_began_keeps_its_data() {
    assert_eq!(crash_everywhere("touched"), 9);
}

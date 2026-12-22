//! Спільне для тестів, яким потрібен окремий сеанс D-Bus.

use std::path::Path;
use std::process::Command;

/// Запускає тест `child` цього самого файла в окремому сеансі D-Bus із цими змінними.
pub(crate) fn run_child(variables: &[(&str, &Path)]) {
    let output = Command::new("dbus-run-session")
        .args(["--", "timeout", "60"])
        .arg(std::env::current_exe().unwrap())
        .args(["--exact", "child", "--test-threads=1", "--nocapture"])
        .envs(variables.iter().copied())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    let errors = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{text}\n{errors}");
}

//! Готова програма: одна тека, у якій є все, що їй потрібно.

use std::fs;
use std::io;
use std::path::Path;

use crate::{cargo, libs, workspace_root};

/// Що звідки береться; тека — разом з усім, що в ній.
const CONTENTS: [(&str, &str); 7] = [
    ("target/release/collection-viewer", "collection-viewer"),
    ("lib", "lib"),
    ("models", "models"),
    ("crates/cv-app/fonts", "fonts"),
    ("LICENSE", "LICENSE"),
    (
        "crates/cv-app/resources/icons/scalable/apps/io.github.iclimber.CollectionViewer.svg",
        "icon.svg",
    ),
    ("crates/xtask/src/install.sh", "install.sh"),
];

/// Збирає програму й складає її в `dist/CollectionViewer`.
pub(crate) fn build() -> Result<(), String> {
    libs::fetch()?;
    cargo(&["build", "--release", "--locked", "--package", "cv-app"])?;
    let target = workspace_root().join("dist/CollectionViewer");
    assemble(&target).map_err(|error| format!("{}: {error}", target.display()))?;
    println!("    => {}", target.display());
    Ok(())
}

fn assemble(target: &Path) -> io::Result<()> {
    if target.exists() {
        fs::remove_dir_all(target)?;
    }
    fs::create_dir_all(target)?;
    for (from, to) in CONTENTS {
        copy(&workspace_root().join(from), &target.join(to))?;
    }
    Ok(())
}

fn copy(from: &Path, to: &Path) -> io::Result<()> {
    if from.is_dir() {
        fs::create_dir_all(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
    } else {
        fs::copy(from, to)?;
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    use std::thread;
    use std::time::{Duration, Instant, SystemTime};

    use super::*;

    const ENTRY: &str = "applications/io.github.iclimber.CollectionViewer.desktop";
    const ICON: &str = "icons/hicolor/scalable/apps/io.github.iclimber.CollectionViewer.svg";

    fn install(program: &Path, data: &Path, arguments: &[&str]) {
        let status = Command::new(program.join("install.sh"))
            .args(arguments)
            .env("XDG_DATA_HOME", data)
            .status();
        assert!(status.unwrap().success());
    }

    #[test]
    fn the_installed_program_starts_from_the_menu_wherever_it_lies() {
        let directory = tempfile::tempdir().unwrap();
        let program = directory.path().join(r#"a "b" $c `d` \e 'g'"#);
        let data = directory.path().join("data home");
        fs::create_dir(&program).unwrap();
        for (from, to) in [
            ("crates/xtask/src/install.sh", "install.sh"),
            (
                "crates/cv-app/resources/icons/scalable/apps/io.github.iclimber.CollectionViewer.svg",
                "icon.svg",
            ),
        ] {
            copy(&workspace_root().join(from), &program.join(to)).unwrap();
        }
        // Замість справжньої програми — така, що записує, з чим її запустили.
        let executable = program.join("collection-viewer");
        let opened = directory.path().join("opened");
        let script = format!("#!/bin/sh\nprintf %s \"$1\" > '{}'\n", opened.display());
        fs::write(&executable, script).unwrap();
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o755)).unwrap();

        // Тека значків уже є, і стільниця пам'ятає її вміст за часом зміни теми.
        let icons = data.join("icons/hicolor");
        fs::create_dir_all(icons.join("scalable/apps")).unwrap();
        let long_ago = SystemTime::UNIX_EPOCH;
        let theme = fs::File::open(&icons).unwrap();
        theme.set_modified(long_ago).unwrap();

        install(&program, &data, &[]);
        assert_ne!(theme.metadata().unwrap().modified().unwrap(), long_ago);
        let entry = data.join(ENTRY);
        assert!(data.join(ICON).exists());
        let validated = Command::new("desktop-file-validate").arg(&entry).output();
        let validated = validated.unwrap();
        assert_eq!(String::from_utf8_lossy(&validated.stdout), "");
        assert!(validated.status.success());

        let mut launch = Command::new("gio");
        let started = launch.arg("launch").arg(&entry).arg("/tmp").status();
        assert!(started.unwrap().success());
        let since = Instant::now();
        while fs::read(&opened).unwrap_or_default() != b"/tmp" {
            assert!(since.elapsed() < Duration::from_secs(5));
            thread::sleep(Duration::from_millis(10));
        }

        install(&program, &data, &["--remove"]);
        assert!(!entry.exists() && !data.join(ICON).exists());
    }
}

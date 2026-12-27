//! Інші програми: запуск файла, текстовий редактор, термінал і те, що з них є в системі.

use std::fmt;
use std::fs::File;
use std::io::Read;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use cv_core::settings::PlatformDefaults;
use gio::glib;
use gio::prelude::*;

/// Термінали й аргумент, після якого йде тека; перший знайдений стає типовим.
const TERMINALS: [(&str, &str); 8] = [
    ("wezterm", "start --cwd"),
    ("kitty", "--directory"),
    ("konsole", "--workdir"),
    ("gnome-terminal", "--working-directory"),
    ("tilix", "--working-directory"),
    ("xfce4-terminal", "--working-directory"),
    ("lxterminal", "--working-directory"),
    ("alacritty", "--working-directory"),
];

/// Текстові редактори; перший знайдений стає типовим.
const EDITORS: [&str; 13] = [
    "gedit",
    "pluma",
    "mousepad",
    "kwrite",
    "kate",
    "codium",
    "vscodium",
    "code",
    "atom",
    "subl",
    "notepadqq",
    "geany",
    "micro",
];

/// Чому програму не запущено.
#[derive(Debug)]
pub enum Error {
    /// У налаштуваннях немає текстового редактора.
    NoEditor,
    /// У налаштуваннях немає термінала.
    NoTerminal,
    /// Такої програми в системі немає.
    NotFound(String),
    /// Теки, у якій відкрити термінал, уже немає.
    NoDirectory,
    /// Система не змогла запустити програму.
    Failed(glib::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoEditor => formatter.write_str("Set the text editor in settings."),
            Self::NoTerminal => formatter.write_str("Set the terminal in settings."),
            Self::NotFound(program) => write!(formatter, "Could not find \"{program}\"."),
            Self::NoDirectory => formatter.write_str("Current directory does not exist."),
            Self::Failed(error) => formatter.write_str(error.message()),
        }
    }
}

impl std::error::Error for Error {}

/// Типові значення налаштувань для цієї системи.
#[must_use]
pub fn platform_defaults() -> PlatformDefaults {
    let editor = std::env::var("EDITOR").ok();
    let (terminal, terminal_args) = TERMINALS
        .into_iter()
        .find(|(program, _)| is_installed(program))
        .unwrap_or_default();
    PlatformDefaults {
        new_directory_name: "New Directory".to_owned(),
        notepad_app: default_editor(editor.as_deref(), is_installed)
            .unwrap_or_default()
            .to_owned(),
        notepad_app_args: String::new(),
        terminal: terminal.to_owned(),
        terminal_args: terminal_args.to_owned(),
    }
}

/// Редактор зі змінної `EDITOR`, якщо він віконний, інакше перший, який є.
fn default_editor(
    preferred: Option<&str>,
    is_installed: impl Fn(&str) -> bool,
) -> Option<&'static str> {
    EDITORS
        .into_iter()
        .find(|editor| preferred.is_some_and(|own| own.eq_ignore_ascii_case(editor)))
        .or_else(|| EDITORS.into_iter().find(|editor| is_installed(editor)))
}

fn is_installed(program: &str) -> bool {
    glib::find_program_in_path(program).is_some()
}

/// Чи це програма, яку можна запустити саму: з правом на виконання, ELF або скрипт.
#[must_use]
pub fn is_program(path: &Path) -> bool {
    let is_executable = path
        .metadata()
        .is_ok_and(|data| data.is_file() && data.permissions().mode() & 0o111 != 0);
    if !is_executable {
        return false;
    }
    let mut head = Vec::new();
    // Програму, яку можна виконати, але не прочитати, теж запускають.
    File::open(path)
        .and_then(|file| file.take(4).read_to_end(&mut head))
        .map_or(true, |_| {
            head.starts_with(b"#!") || head.starts_with(b"\x7fELF")
        })
}

/// Чи передавати програмі разом із зображенням решту зображень його теки. Xviewer, отримавши один
/// файл, збирає їх сам, і на тисячах файлів його вікна чекають десятки секунд.
///
/// Команда програми має приймати список: інакше `GLib` запустить її окремо для кожного файла.
#[must_use]
pub fn wants_siblings(program: &gio::AppInfo) -> bool {
    let is_xviewer = program
        .executable()
        .is_some_and(|path| path.file_name() == Some("xviewer".as_ref()));
    is_xviewer
        && program.commandline().is_some_and(|command| {
            let command = command.to_string_lossy();
            command.contains("%U") || command.contains("%F")
        })
}

/// Запускає програму.
pub fn run(path: &Path) -> Result<(), Error> {
    start(&[path.as_os_str()])
}

/// Відкриває файл у текстовому редакторі з налаштувань.
pub fn open_in_editor(editor: &str, arguments: &str, path: &str) -> Result<(), Error> {
    if editor.trim().is_empty() {
        return Err(Error::NoEditor);
    }
    start_with(editor, arguments, path)
}

/// Відкриває термінал з налаштувань у теці.
pub fn open_terminal(terminal: &str, arguments: &str, directory: &str) -> Result<(), Error> {
    if terminal.trim().is_empty() {
        return Err(Error::NoTerminal);
    }
    if !Path::new(directory).is_dir() {
        return Err(Error::NoDirectory);
    }
    start_with(terminal, arguments, directory)
}

/// Аргументи в налаштуваннях — один рядок, поділений пробілами; шлях іде останнім.
fn start_with(program: &str, arguments: &str, path: &str) -> Result<(), Error> {
    if !is_installed(program) {
        return Err(Error::NotFound(program.to_owned()));
    }
    let command: Vec<_> = std::iter::once(program)
        .chain(arguments.split_whitespace())
        .chain([path])
        .map(AsRef::as_ref)
        .collect();
    start(&command)
}

/// `GLib` сам дочікується кінця програми: завершена не лишається в списку процесів.
fn start(command: &[&std::ffi::OsStr]) -> Result<(), Error> {
    gio::Subprocess::newv(command, gio::SubprocessFlags::NONE)
        .map(drop)
        .map_err(Error::Failed)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::fs;
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn the_editor_of_the_user_comes_first() {
        assert_eq!(default_editor(Some("Kate"), |_| true), Some("kate"));
        // Редактор у терміналі без термінала не відкриється.
        assert_eq!(default_editor(Some("vim"), |_| true), Some("gedit"));
        assert_eq!(default_editor(None, |own| own == "code"), Some("code"));
        assert_eq!(default_editor(None, |_| false), None);
    }

    #[test]
    fn a_program_is_executable_and_starts_like_one() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("script");
        fs::write(&path, "#!/bin/sh\n").unwrap();
        assert!(!is_program(&path));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(is_program(&path));
        // Файли на чужих дисках часто мають право на виконання всі.
        fs::write(&path, "just a text").unwrap();
        assert!(!is_program(&path));
        assert!(!is_program(folder.path()));
        assert!(is_program(Path::new("/bin/sh")));
    }

    #[test]
    fn only_xviewer_that_takes_a_list_gets_the_siblings() {
        let wants = |command: &str| {
            let flags = gio::AppInfoCreateFlags::NONE;
            let program = gio::AppInfo::create_from_commandline(command, Some("Viewer"), flags);
            wants_siblings(&program.unwrap())
        };
        assert!(wants("xviewer %U"));
        assert!(wants("/usr/bin/xviewer --fullscreen %F"));
        assert!(!wants("eog %U"));
        // Так система записує програму, яку людина ввела для файла сама: `xviewer %f`.
        assert!(!wants("xviewer"));
    }

    #[test]
    fn arguments_go_before_the_path() {
        let folder = tempfile::tempdir().unwrap();
        let (script, result) = (folder.path().join("editor"), folder.path().join("result"));
        fs::write(
            &script,
            format!("printf '%s\\n' \"$@\" > '{}'\n", result.display()),
        )
        .unwrap();

        // Щойно записаний файл сам не запускається: якщо сусідній тест саме створює процес,
        // система каже, що файл іще відкрито на запис.
        let arguments = format!("{}  -e  vim", script.display());
        open_in_editor("sh", &arguments, "/a b/c$HOME.txt").unwrap();

        let started = Instant::now();
        let mut written = String::new();
        while written.is_empty() && started.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(10));
            written = fs::read_to_string(&result).unwrap_or_default();
        }
        assert_eq!(written, "-e\nvim\n/a b/c$HOME.txt\n");
    }

    #[test]
    fn what_is_missing_is_named() {
        let text = |result: Result<(), Error>| result.unwrap_err().to_string();
        assert_eq!(
            text(open_in_editor(" ", "", "/a")),
            "Set the text editor in settings."
        );
        assert_eq!(
            text(open_terminal("", "", "/")),
            "Set the terminal in settings."
        );
        assert_eq!(
            text(open_terminal("no-such-terminal", "", "/")),
            "Could not find \"no-such-terminal\"."
        );
        assert_eq!(
            text(open_terminal("sh", "", "/no such directory")),
            "Current directory does not exist."
        );
    }
}

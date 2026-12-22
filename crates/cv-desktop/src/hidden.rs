//! Які файли ховати: назва з крапки, як усюди в Linux, і службова `lost+found`.

use std::os::unix::fs::MetadataExt;
use std::path::Path;

/// Чи прихований елемент за цим шляхом.
#[must_use]
pub fn is_hidden(path: &Path, is_directory: bool) -> bool {
    let Some(name) = path.file_name() else {
        return false;
    };
    name.as_encoded_bytes().starts_with(b".")
        || (is_directory && name == "lost+found" && is_recovery_directory(path))
}

/// Так її впізнає й GIO: тека root просто в корені змонтованого диска. Будь-яку іншу з такою
/// назвою створив користувач.
fn is_recovery_directory(path: &Path) -> bool {
    let Ok(own) = path.symlink_metadata() else {
        return false;
    };
    let Some(Ok(parent)) = path.parent().map(Path::metadata) else {
        return false;
    };
    let above = path.parent().and_then(Path::parent).map(Path::metadata);
    own.is_dir()
        && (own.uid(), own.gid()) == (0, 0)
        && own.dev() == parent.dev()
        && match above {
            None => true,
            Some(above) => above.is_ok_and(|above| above.dev() != parent.dev()),
        }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn names_with_a_leading_dot_are_hidden() {
        assert!(is_hidden(Path::new("/a/.git"), true));
        assert!(is_hidden(Path::new("/a/.env"), false));
        assert!(!is_hidden(Path::new("/a.b/c"), false));
        assert!(!is_hidden(Path::new("/"), true));
    }

    #[test]
    fn lost_and_found_of_a_user_is_an_ordinary_folder() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("lost+found");
        std::fs::create_dir(&path).unwrap();
        assert!(!is_hidden(&path, true));
    }
}

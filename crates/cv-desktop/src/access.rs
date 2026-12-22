//! Чий файл і кому що з ним дозволено.

use std::path::Path;

use gio::prelude::*;

/// Кому що дозволено: по три біти на власника, групу й решту, як у `chmod`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Permissions {
    mode: u32,
    is_directory: bool,
}

impl Permissions {
    /// `mode` — біти прав файла чи теки.
    #[must_use]
    pub fn new(mode: u32, is_directory: bool) -> Self {
        Self { mode, is_directory }
    }

    /// Що може власник.
    #[must_use]
    pub fn owner(self) -> &'static str {
        self.describe(6)
    }

    /// Що можуть учасники групи.
    #[must_use]
    pub fn group(self) -> &'static str {
        self.describe(3)
    }

    /// Що можуть усі інші.
    #[must_use]
    pub fn others(self) -> &'static str {
        self.describe(0)
    }

    fn describe(self, shift: u32) -> &'static str {
        let bits = self.mode >> shift;
        let (reads, writes, runs) = (bits & 4 != 0, bits & 2 != 0, bits & 1 != 0);
        if self.is_directory {
            match (reads, writes, runs) {
                (true, true, _) => "Can view and modify contents",
                (true, false, _) => "Can view contents",
                (false, true, true) => "Can modify contents",
                (false, false, true) => "Can access directory",
                (false, _, false) => "No permissions",
            }
        } else {
            match (reads, writes, runs) {
                (true, true, true) => "Can view, modify, and execute",
                (true, true, false) => "Can view and modify",
                (true, false, true) => "Can view and execute",
                (false, true, true) => "Can modify and execute",
                (true, false, false) => "Can view",
                (false, true, false) => "Can modify",
                (false, false, true) => "Can execute",
                (false, false, false) => "No permissions",
            }
        }
    }
}

/// Власник файла: `user` або `user:group`, якщо група зветься інакше. `None` — невідомий.
#[must_use]
pub fn owner(path: &Path) -> Option<String> {
    let info = gio::File::for_path(path)
        .query_info(
            "owner::user,owner::group",
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .ok()?;
    let user = info.attribute_string("owner::user")?;
    match info.attribute_string("owner::group") {
        Some(group) if group != user => Some(format!("{user}:{group}")),
        _ => Some(user.into()),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn permissions_are_told_in_words() {
        let file = Permissions::new(0o754, false);
        assert_eq!(file.owner(), "Can view, modify, and execute");
        assert_eq!(file.group(), "Can view and execute");
        assert_eq!(file.others(), "Can view");
        let file = Permissions::new(0o631, false);
        assert_eq!(file.owner(), "Can view and modify");
        assert_eq!(file.group(), "Can modify and execute");
        assert_eq!(file.others(), "Can execute");
        assert_eq!(Permissions::new(0o002, false).others(), "Can modify");
        assert_eq!(Permissions::new(0, false).others(), "No permissions");
    }

    #[test]
    fn permissions_of_a_folder_are_about_its_contents() {
        let folder = Permissions::new(0o753, true);
        assert_eq!(folder.owner(), "Can view and modify contents");
        assert_eq!(folder.group(), "Can view contents");
        assert_eq!(folder.others(), "Can modify contents");
        let folder = Permissions::new(0o642, true);
        assert_eq!(folder.owner(), "Can view and modify contents");
        assert_eq!(folder.group(), "Can view contents");
        // Без права зайти в теку змінити її вміст не можна.
        assert_eq!(folder.others(), "No permissions");
        assert_eq!(
            Permissions::new(0o001, true).others(),
            "Can access directory"
        );
    }

    #[test]
    fn the_owner_of_a_file_is_known() {
        assert_eq!(owner(Path::new("/")).as_deref(), Some("root"));
        assert_eq!(owner(Path::new("/no such file")), None);
    }
}

//! Місця на бічній панелі: теки користувача й диски.

use std::path::Path;
use std::process::Command;

use gio::glib::{self, UserDirectory};
use serde_json::Value;

/// Місце: де воно й як називається.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Place {
    /// Повний шлях.
    pub path: String,
    /// Назва.
    pub name: String,
}

impl Place {
    /// Тека під власною назвою; корінь її не має, тож зветься своїм шляхом.
    #[must_use]
    pub fn folder(path: &str) -> Self {
        let name = match cv_core::path::file_name(path) {
            "" => path,
            name => name,
        };
        Self {
            path: path.to_owned(),
            name: name.to_owned(),
        }
    }
}

/// Домашня тека.
#[must_use]
pub fn home() -> Place {
    Place {
        path: glib::home_dir().to_string_lossy().into_owned(),
        name: "Home".to_owned(),
    }
}

/// Корінь файлової системи.
#[must_use]
pub fn root() -> Place {
    Place {
        path: "/".to_owned(),
        name: "Root".to_owned(),
    }
}

/// Домашня тека й теки користувача; лише ті, що є.
#[must_use]
pub fn special_folders() -> Vec<Place> {
    let folders = [
        UserDirectory::Downloads,
        UserDirectory::Documents,
        UserDirectory::Pictures,
        UserDirectory::Desktop,
        UserDirectory::Music,
        UserDirectory::Videos,
        UserDirectory::Templates,
    ];
    let mut places = vec![home()];
    for path in folders.into_iter().filter_map(glib::user_special_dir) {
        // Теку, якої користувач не має, система показує на домашню.
        let path = path.to_string_lossy().into_owned();
        if Path::new(&path).is_dir() && places.iter().all(|place| place.path != path) {
            places.push(Place::folder(&path));
        }
    }
    places
}

/// Змонтовані розділи, що мають мітку; якщо таких немає — корінь.
#[must_use]
pub fn drives() -> Vec<Place> {
    let output = Command::new("lsblk")
        .args(["-Jnbpo", "LABEL,MOUNTPOINT,SIZE,TYPE"])
        .output();
    let drives = match output {
        Ok(output) => labelled_partitions(&output.stdout),
        Err(error) => {
            log::warn!("Failed to list drives: {error}");
            Vec::new()
        }
    };
    if drives.is_empty() {
        vec![root()]
    } else {
        drives
    }
}

fn labelled_partitions(lsblk: &[u8]) -> Vec<Place> {
    let output: Value = serde_json::from_slice(lsblk).unwrap_or_default();
    let devices = output["blockdevices"].as_array();
    devices
        .into_iter()
        .flatten()
        .filter(|device| device["type"] == "part" && device["size"].as_u64() > Some(0))
        .filter_map(|device| {
            Some(Place {
                path: device["mountpoint"].as_str()?.to_owned(),
                name: device["label"].as_str()?.to_owned(),
            })
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn a_drive_is_a_mounted_partition_with_a_label() {
        let output = r#"{"blockdevices": [
            {"label":"Data","mountpoint":"/mnt/data","size":500,"type":"part"},
            {"label":null,"mountpoint":"/","size":500,"type":"part"},
            {"label":"Spare","mountpoint":null,"size":500,"type":"part"},
            {"label":"Empty","mountpoint":"/mnt/empty","size":0,"type":"part"},
            {"label":"Disc","mountpoint":"/mnt/disc","size":500,"type":"rom"}
        ]}"#;
        assert_eq!(
            labelled_partitions(output.as_bytes()),
            [Place {
                path: "/mnt/data".to_owned(),
                name: "Data".to_owned()
            }]
        );
        assert_eq!(labelled_partitions(b"not json"), []);
    }

    #[test]
    fn a_folder_always_has_a_name() {
        assert_eq!(Place::folder("/a/b").name, "b");
        assert_eq!(Place::folder("/").name, "/");
    }

    #[test]
    fn there_is_always_a_drive_and_a_home() {
        assert_ne!(drives(), []);
        assert_eq!(special_folders()[0], home());
    }
}

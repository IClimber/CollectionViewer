//! Нативні бібліотеки, які йдуть разом із програмою: точна версія й контрольна сума.

use std::error::Error;
use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use sha2::{Digest, Sha256};
use zip::ZipArchive;

use crate::workspace_root;

/// Бібліотека в пакунку `NuGet`.
struct Library {
    file: &'static str,
    package: &'static str,
    /// Де вона в пакунку.
    member: &'static str,
    sha256: &'static str,
}

const LIBRARIES: [Library; 2] = [
    Library {
        file: "libvips.so.42",
        package: "https://api.nuget.org/v3-flatcontainer/netvips.native.linux-x64/8.18.2/netvips.native.linux-x64.8.18.2.nupkg",
        member: "runtimes/linux-x64/native/libvips.so.42",
        sha256: "c116580a80aa1c4e6ca1409c9ccd4dcac3157e3ee7575502c05e4018f4918e0a",
    },
    Library {
        file: "libonnxruntime.so",
        package: "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/1.31.0/microsoft.ml.onnxruntime.1.31.0.nupkg",
        member: "runtimes/linux-x64/native/libonnxruntime.so",
        sha256: "469849977cb60744ea160927e1a3a0643fd4c55c0aff743251c6d293402e334e",
    },
];

/// Кладе в `lib/` усе, чого там бракує.
pub(crate) fn fetch() -> Result<(), String> {
    let directory = workspace_root().join("lib");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    for library in &LIBRARIES {
        let is_there = sha256(&directory.join(library.file)).is_ok_and(|sum| sum == library.sha256);
        if !is_there {
            println!("    => {}", library.file);
            library
                .fetch(&directory)
                .map_err(|error| format!("{}: {error}", library.file))?;
        }
    }
    Ok(())
}

impl Library {
    /// На своє місце файл потрапляє, лише якщо сума збіглася.
    fn fetch(&self, directory: &Path) -> Result<(), Box<dyn Error>> {
        let package = tempfile::NamedTempFile::new()?;
        let status = Command::new("curl")
            .args(["--fail", "--location", "--silent", "--show-error"])
            .arg("--output")
            .args([package.path(), Path::new(self.package)])
            .status()?;
        if !status.success() {
            return Err("не вдалося завантажити пакунок".into());
        }

        let mut unpacked = tempfile::Builder::new()
            .permissions(Permissions::from_mode(0o644))
            .tempfile_in(directory)?;
        let mut archive = ZipArchive::new(package.as_file())?;
        io::copy(&mut archive.by_name(self.member)?, &mut unpacked)?;
        if sha256(unpacked.path())? != self.sha256 {
            return Err("контрольна сума інша, ніж має бути".into());
        }
        unpacked.persist(directory.join(self.file))?;
        Ok(())
    }
}

fn sha256(path: &Path) -> io::Result<String> {
    let digest = Sha256::digest(fs::read(path)?);
    Ok(digest
        .iter()
        .fold(String::new(), |hex, byte| format!("{hex}{byte:02x}")))
}

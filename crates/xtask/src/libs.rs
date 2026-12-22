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
    /// Ліцензії й авторство: де вони в пакунку й під якою назвою лежать поруч із бібліотекою.
    notices: &'static [(&'static str, &'static str)],
}

const LIBRARIES: [Library; 2] = [
    Library {
        file: "libvips.so.42",
        package: "https://api.nuget.org/v3-flatcontainer/netvips.native.linux-x64/8.18.2/netvips.native.linux-x64.8.18.2.nupkg",
        member: "runtimes/linux-x64/native/libvips.so.42",
        sha256: "c116580a80aa1c4e6ca1409c9ccd4dcac3157e3ee7575502c05e4018f4918e0a",
        notices: &[("THIRD-PARTY-NOTICES.md", "NOTICES-libvips.md")],
    },
    Library {
        file: "libonnxruntime.so",
        package: "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/1.31.0/microsoft.ml.onnxruntime.1.31.0.nupkg",
        member: "runtimes/linux-x64/native/libonnxruntime.so",
        sha256: "469849977cb60744ea160927e1a3a0643fd4c55c0aff743251c6d293402e334e",
        notices: &[
            ("LICENSE", "LICENSE-onnxruntime.txt"),
            ("ThirdPartyNotices.txt", "NOTICES-onnxruntime.txt"),
        ],
    },
];

/// Кладе в `lib/` усе, чого там бракує.
pub(crate) fn fetch() -> Result<(), String> {
    let directory = workspace_root().join("lib");
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    for library in &LIBRARIES {
        if !library.is_in(&directory) {
            println!("    => {}", library.file);
            library
                .fetch(&directory)
                .map_err(|error| format!("{}: {error}", library.file))?;
        }
    }
    Ok(())
}

impl Library {
    fn is_in(&self, directory: &Path) -> bool {
        let mut notices = self.notices.iter();
        notices.all(|(_, notice)| directory.join(notice).exists())
            && sha256(&directory.join(self.file)).is_ok_and(|sum| sum == self.sha256)
    }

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
        for (member, notice) in self.notices {
            let mut notice = fs::File::create(directory.join(notice))?;
            io::copy(&mut archive.by_name(member)?, &mut notice)?;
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

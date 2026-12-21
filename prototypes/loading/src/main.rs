//! Проба: скільки триває завантаження теки на сотні тисяч файлів.
//!
//! Окремо міряється те, без чого список не показати (назви та їхній порядок), і те, що
//! потрібно лише видимим рядкам (розмір і дата кожного файла).
//!
//! Запуск: `cargo run --release -- [файлів]`. Тека створюється в `target/` і видаляється.

use std::fs::{self, File};
use std::path::Path;
use std::time::Instant;

use cv_core::name::sort::compare_natural;
use rayon::prelude::*;

fn main() -> std::io::Result<()> {
    let count: usize = std::env::args()
        .nth(1)
        .and_then(|argument| argument.parse().ok())
        .unwrap_or(500_000);
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!("target/big-{count}"));
    fs::create_dir_all(&directory)?;
    (0..count).into_par_iter().try_for_each(|index| {
        // Порядок на диску не збігається з порядком назв.
        let name = format!("PXL_{}_{index}.jpg", 20_260_000 + index * 7919 % 1231);
        File::create(directory.join(name))?.set_len(index as u64 * 7919 % 8_000_000)
    })?;

    println!("тека на {count} файлів");
    let mut names = Vec::new();
    for _ in 0..2 {
        names = time("назви й вид запису", || {
            read_names(&directory)
        })?;
    }
    let mut copy = names.clone();
    time("порядок за назвою, один потік", || {
        copy.sort_by(|a, b| compare_natural(&a.0, &b.0));
    });
    time("порядок за назвою, усі ядра", || {
        names.par_sort_by(|a, b| compare_natural(&a.0, &b.0));
    });

    let details = |name: &String| fs::symlink_metadata(directory.join(name));
    time("розмір і дата 40 видимих", || {
        names
            .iter()
            .take(40)
            .filter(|(name, _)| details(name).is_ok())
            .count()
    });
    time(
        "розмір і дата всіх, один потік",
        || {
            names
                .iter()
                .filter(|(name, _)| details(name).is_ok())
                .count()
        },
    );
    time("розмір і дата всіх, усі ядра", || {
        names
            .par_iter()
            .filter(|(name, _)| details(name).is_ok())
            .count()
    });

    fs::remove_dir_all(&directory)
}

/// Назви й те, чи це тека, — усе, що сама тека каже без звертання до файлів.
fn read_names(directory: &Path) -> std::io::Result<Vec<(String, bool)>> {
    fs::read_dir(directory)?
        .map(|entry| {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            Ok((name, entry.file_type()?.is_dir()))
        })
        .collect()
}

/// Друкує, скільки тривала дія.
fn time<T>(name: &str, action: impl FnOnce() -> T) -> T {
    let start = Instant::now();
    let result = action();
    println!("  {name}: {:.0} мс", start.elapsed().as_secs_f64() * 1000.0);
    result
}

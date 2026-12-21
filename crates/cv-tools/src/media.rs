//! Мініатюри, `p_hash` і дублікати колекції.

use std::error::Error;
use std::time::Instant;

use clap::{Args, ValueEnum};
use cv_collection::duplicates::{Grouping, Options};
use cv_collection::host::Host;
use cv_collection::media;
use cv_core::cancel::Cancel;

use crate::files::Here;

#[derive(Debug, Args)]
pub(crate) struct Duplicates {
    /// Тека колекції
    root: String,
    /// На скільки бітів щонайбільше може відрізнятися `p_hash`
    #[arg(long, default_value_t = 4)]
    distance: u32,
    #[arg(long, value_enum, default_value = "exclusive")]
    grouping: GroupingArgument,
    /// Скільки файлів показати щонайбільше
    #[arg(long, default_value_t = 1000)]
    limit: usize,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum GroupingArgument {
    /// Кожен файл щонайбільше в одній групі
    Exclusive,
    /// Кожна пара схожих разом хоч в одній групі
    AllPairs,
}

pub(crate) fn scan(root: &str) -> Result<Vec<String>, Box<dyn Error>> {
    let root = &Here::current()?.full(root);
    let host = Host::new();
    let collection = host.open(root, false, &Cancel::new(), &mut |_| ())?;
    let started = Instant::now();
    media::scan(&collection, root, &Cancel::new(), &|_, _| {})?;
    println!("Час: {:.3} с", started.elapsed().as_secs_f64());
    let files = collection.media_files(root)?;
    host.close()?;
    Ok(files
        .into_iter()
        .filter(|file| !file.has_p_hash)
        .map(|file| format!("Без p_hash: {}", file.path))
        .collect())
}

pub(crate) fn duplicates(arguments: &Duplicates) -> Result<Vec<String>, Box<dyn Error>> {
    let root = &Here::current()?.full(&arguments.root);
    let host = Host::new();
    let collection = host.open(root, false, &Cancel::new(), &mut |_| ())?;
    let options = Options {
        max_distance: arguments.distance,
        grouping: match arguments.grouping {
            GroupingArgument::Exclusive => Grouping::Exclusive,
            GroupingArgument::AllPairs => Grouping::AllPairs,
        },
        max_rows: arguments.limit,
    };
    let started = Instant::now();
    let found = collection.duplicates(root, options, &Cancel::new(), &|_| {})?;
    let time = started.elapsed().as_secs_f64();
    for group in &found.groups {
        for file in group {
            println!("{}", file.path);
        }
        println!();
    }
    println!(
        "Груп: {}{}; без p_hash: {}; час: {time:.3} с",
        found.groups.len(),
        if found.is_truncated {
            ", це не всі"
        } else {
            ""
        },
        found.without_p_hash,
    );
    host.close()?;
    Ok(Vec::new())
}

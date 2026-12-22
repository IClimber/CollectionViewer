//! Мініатюри, `p_hash`, обличчя й дублікати колекції.

use std::error::Error;
use std::sync::Arc;
use std::time::Instant;

use clap::{Args, ValueEnum};
use cv_collection::collection::Collection;
use cv_collection::duplicates::{Grouping, Options};
use cv_collection::host::Host;
use cv_collection::media::{self, FindFaces};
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

#[derive(Debug, Clone, Copy, ValueEnum)]
pub(crate) enum Faces {
    /// Там, де їх ще не шукали
    Missing,
    /// На всіх файлах наново
    Again,
}

/// Відкриває колекцію в теці `root`, як її записано в команді.
pub(crate) fn open(host: &Host, root: &str) -> Result<Arc<Collection>, Box<dyn Error>> {
    let root = Here::current()?.full(root);
    Ok(host.open(&root, false, &Cancel::new(), &mut |_| ())?)
}

pub(crate) fn scan(root: &str, faces: Option<Faces>) -> Result<Vec<String>, Box<dyn Error>> {
    let host = Host::new();
    let collection = open(&host, root)?;
    let root = collection.place().root();
    let find_faces = match faces {
        None => FindFaces::Nowhere,
        Some(Faces::Missing) => FindFaces::WhereMissing,
        Some(Faces::Again) => FindFaces::Everywhere,
    };
    let started = Instant::now();
    media::scan(&collection, root, find_faces, &Cancel::new(), &|_, _| {})?;
    println!("Час: {:.3} с", started.elapsed().as_secs_f64());
    let files = collection.media_files(root)?;
    host.close()?;
    let mut problems = Vec::new();
    for file in files {
        if !file.has_p_hash {
            problems.push(format!("Без p_hash: {}", file.path));
        }
        if faces.is_some() && !file.has_faces {
            problems.push(format!("Обличчя не шукалися: {}", file.path));
        }
    }
    Ok(problems)
}

pub(crate) fn duplicates(arguments: &Duplicates) -> Result<Vec<String>, Box<dyn Error>> {
    let host = Host::new();
    let collection = open(&host, &arguments.root)?;
    let root = collection.place().root();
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

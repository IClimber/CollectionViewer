//! Люди колекції.

use std::error::Error;
use std::time::Instant;

use cv_collection::host::Host;
use cv_collection::people::Regroup;
use cv_core::cancel::Cancel;

use crate::media::open;

pub(crate) fn group(root: &str, only_new: bool) -> Result<Vec<String>, Box<dyn Error>> {
    let host = Host::new();
    let collection = open(&host, root)?;
    let what = if only_new { Regroup::New } else { Regroup::All };
    let started = Instant::now();
    collection.group_faces(what, &Cancel::new(), &|_| {})?;
    println!(
        "Людей: {}; час: {:.3} с",
        collection.persons()?.len(),
        started.elapsed().as_secs_f64()
    );
    host.close()?;
    Ok(Vec::new())
}

pub(crate) fn show(root: &str) -> Result<Vec<String>, Box<dyn Error>> {
    let host = Host::new();
    let collection = open(&host, root)?;
    for person in collection.persons()? {
        println!(
            "{}: {}{}; фото: {}; пропозицій: {}",
            person.id,
            person.name.as_deref().unwrap_or("без імені"),
            if person.is_hidden {
                ", прихована"
            } else {
                ""
            },
            person.photos,
            person.suggestions,
        );
    }
    if let Some(ungrouped) = collection.ungrouped()? {
        println!("Без людини; фото: {}", ungrouped.photos);
    }
    host.close()?;
    Ok(Vec::new())
}

//! Пропозиції «можливо, це теж він?» людям з іменем.
//!
//! Обличчя, які ще нічиї або в групах без імені, пропонуються кожній людині, на яку вони
//! досить схожі: на найсхоже з її облич. Перебір усіх пар довгий, тож після кожної зміни
//! порівнюється лише те, чого вона торкнулася, а результат той самий, що й наново.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use cv_core::cancel::{Cancel, Cancelled};

use super::{Faces, Similar};
use crate::people::similarity::{Comparison, Targets};
use crate::progress::Part;

/// Скільки пропозицій лишати кожній людині.
pub(super) const MAX_PER_PERSON: usize = 1000;

/// Обличчя, запропоновані людині, з найбільшою їхньою схожістю на її обличчя, у порядку
/// [`Similar::closest_first`].
pub(in crate::people) type Suggestions = BTreeMap<u32, Vec<Similar>>;

/// Що змінилося, відколи пораховано пропозиції.
#[derive(Debug, Default)]
pub(in crate::people) struct Changes {
    /// Обличчя, у яких тепер інша людина або інший вектор.
    pub(in crate::people) faces: Vec<u32>,
    /// Люди, від яких обличчя пішли або в чиїх облич інший вектор: схожість на них могла
    /// зменшитися.
    pub(in crate::people) weakened: HashSet<u32>,
    /// Люди, яким порахувати все наново.
    pub(in crate::people) renewed: HashSet<u32>,
}

/// Найбільша схожість людини й обличчя.
type Best = HashMap<(u32, u32), f32>;

struct Update<'a> {
    faces: &'a Faces,
    owners: &'a [Option<u32>],
    threshold: f32,
    cancel: &'a Cancel,
}

/// Списки, які відрізняються від `stored`; `owners` — чиї обличчя тепер.
pub(super) fn update(
    faces: &Faces,
    owners: &[Option<u32>],
    threshold: f32,
    stored: &Suggestions,
    changes: &Changes,
    cancel: &Cancel,
    progress: Part<'_>,
) -> Result<Suggestions, Cancelled> {
    let update = Update {
        faces,
        owners,
        threshold,
        cancel,
    };
    let mut renewed = changes.renewed.clone();
    let mut best = Best::new();

    let moved: BTreeSet<u32> = changes.faces.iter().copied().collect();
    let candidates = update.select(|face| update.is_candidate(face));
    if !moved.is_empty() {
        let is_wanted = |person| !renewed.contains(&person);
        let (fresh, gained): (Vec<u32>, Vec<u32>) = moved
            .iter()
            .filter(|&&face| update.is_candidate(face) || update.is_of_any(face, is_wanted))
            .partition(|&&face| update.is_candidate(face));
        let of_named = update.select(|face| update.is_of_any(face, is_wanted));
        update.compare(&fresh, &of_named, &mut best, progress.part(0.0, 0.4))?;
        update.compare(&candidates, &gained, &mut best, progress.part(0.4, 0.6))?;
    }

    // Від решти змін обличчя, яке не пропонувалося, схожішим не стало. А те, що пропонувалося,
    // може бути менш схожим лише на людину, від якої щось пішло. Їй можна тепер запропонувати й
    // обличчя з тих самих фото: доти вона вже була на них.
    if !changes.weakened.is_empty() {
        let rechecked: BTreeSet<u32> = changes
            .weakened
            .iter()
            .filter_map(|person| stored.get(person))
            .flatten()
            .map(|suggestion| suggestion.face)
            .chain(moved.iter().flat_map(|&face| faces.siblings.of(face)))
            .filter(|face| update.is_candidate(*face) && !moved.contains(face))
            .collect();
        let rechecked: Vec<u32> = rechecked.into_iter().collect();
        let theirs = update.select(|face| {
            update.is_of_any(face, |person| {
                changes.weakened.contains(&person) && !renewed.contains(&person)
            })
        });
        update.compare(&rechecked, &theirs, &mut best, progress.part(0.6, 0.7))?;
    }
    for (&person, suggestions) in stored {
        if changes.weakened.contains(&person)
            || renewed.contains(&person)
            || !update.is_offered_to(person)
        {
            continue;
        }
        for suggestion in suggestions {
            let face = suggestion.face;
            if update.is_candidate(face)
                && !moved.contains(&face)
                && !faces.rejections.contains(&(face, person))
            {
                keep_best(&mut best, (person, face), suggestion.similarity);
            }
        }
    }

    let mut lists = update.finish(best);
    let incomplete: Vec<u32> = stored
        .iter()
        .filter(|(person, old)| {
            update.is_offered_to(**person)
                && !renewed.contains(person)
                && !is_complete(lists.get(person).map_or(&[], Vec::as_slice), old)
        })
        .map(|(&person, _)| person)
        .collect();
    for person in &incomplete {
        lists.remove(person);
    }
    renewed.extend(incomplete);
    if !renewed.is_empty() {
        let theirs =
            update.select(|face| update.is_of_any(face, |person| renewed.contains(&person)));
        let mut best = Best::new();
        update.compare(&candidates, &theirs, &mut best, progress.part(0.7, 1.0))?;
        lists.append(&mut update.finish(best));
    }

    // Хто більше не отримує пропозицій, тому лишається порожній список.
    for &person in stored.keys() {
        lists.entry(person).or_default();
    }
    lists.retain(|person, list| stored.get(person) != Some(list));
    Ok(lists)
}

impl Update<'_> {
    fn select(&self, is_wanted: impl Fn(u32) -> bool) -> Vec<u32> {
        self.faces
            .numbers()
            .filter(|&face| is_wanted(face))
            .collect()
    }

    /// Чи пропонувати це обличчя іншим.
    fn is_candidate(&self, face: u32) -> bool {
        self.owners[face as usize].is_none_or(|person| {
            let person = self.faces.persons[person as usize];
            !person.is_named && !person.is_hidden
        })
    }

    /// Чи пропонувати щось цій людині.
    fn is_offered_to(&self, person: u32) -> bool {
        let person = self.faces.persons[person as usize];
        person.is_named && !person.is_hidden
    }

    /// Чи обличчя тієї людини з іменем, яка підходить.
    fn is_of_any(&self, face: u32, is_wanted: impl Fn(u32) -> bool) -> bool {
        self.owners[face as usize]
            .is_some_and(|person| self.is_offered_to(person) && is_wanted(person))
    }

    /// Додає до `best` схожість кандидатів `candidates` на людей, чиї обличчя `theirs`.
    fn compare(
        &self,
        candidates: &[u32],
        theirs: &[u32],
        best: &mut Best,
        progress: Part<'_>,
    ) -> Result<(), Cancelled> {
        if candidates.is_empty() || theirs.is_empty() {
            return Ok(());
        }
        let found = Comparison {
            vectors: &self.faces.vectors,
            queries: candidates,
            targets: &Targets::new(&self.faces.vectors, theirs),
            is_same: false,
            threshold: self.threshold,
            cancel: self.cancel,
            progress,
        }
        .run(
            |best: &mut Best, candidate, target, similarity| {
                let face = candidates[candidate];
                if let Some(person) = self.owners[theirs[target] as usize]
                    && !self.faces.rejections.contains(&(face, person))
                {
                    keep_best(best, (person, face), similarity);
                }
            },
            merge,
        )?;
        *best = merge(std::mem::take(best), found);
        Ok(())
    }

    /// Списки з найбільших схожостей: без людей, які вже є на тому самому фото.
    fn finish(&self, best: Best) -> Suggestions {
        let mut lists = Suggestions::new();
        for ((person, face), similarity) in best {
            let is_on_photo = self
                .faces
                .siblings
                .of(face)
                .any(|sibling| self.owners[sibling as usize] == Some(person));
            if !is_on_photo {
                lists
                    .entry(person)
                    .or_default()
                    .push(Similar { face, similarity });
            }
        }
        for list in lists.values_mut() {
            list.sort_unstable_by(|a, b| a.closest_first(*b));
            list.truncate(MAX_PER_PERSON);
        }
        lists
    }
}

fn merge(mut left: Best, mut right: Best) -> Best {
    if left.len() < right.len() {
        std::mem::swap(&mut left, &mut right);
    }
    for (pair, similarity) in right {
        keep_best(&mut left, pair, similarity);
    }
    left
}

fn keep_best(best: &mut Best, pair: (u32, u32), similarity: f32) {
    let known = best.entry(pair).or_insert(similarity);
    *known = known.max(similarity);
}

/// Чи новий список повний. Старий міг бути обрізаний: обличчя поза ним стояли після останнього
/// з нього, тож новий точний, лише якщо закінчується не пізніше.
fn is_complete(new: &[Similar], old: &[Similar]) -> bool {
    if old.len() < MAX_PER_PERSON {
        return true;
    }
    let (Some(now), Some(last)) = (new.get(MAX_PER_PERSON - 1), old.last()) else {
        return false;
    };
    now.closest_first(*last).is_le()
}

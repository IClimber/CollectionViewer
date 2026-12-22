//! Групування облич поширенням міток.
//!
//! Кожне обличчя пов'язане з найсхожішими на нього і раз у раз бере мітку, якої серед них
//! найбільше за сумою схожості. Тому обличчя, схоже на двох людей, не зливає їхні групи, а
//! дістається одній із них. На одному фото двічі та сама людина не буває.
//!
//! Людей з іменем групування не чіпає: їхні обличчя лишаються, де є, а схожі на них лише
//! пропонуються. Обличчя груп без імені, віднесені користувачем, поширюють мітку своєї групи,
//! але бере її лише обличчя, схоже й на групу загалом: інакше одне нетипове обличчя тягнуло б
//! до неї чужих, а ті своїх.
//!
//! Обличчя й люди тут — номери в рядах [`Faces`]. Результат не залежить від того, як потоки
//! поділили роботу.

mod labels;
mod nearest;
mod suggestions;

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use cv_core::cancel::{Cancel, Cancelled};
use cv_media::faces::Vector;

use super::similarity::Targets;
use crate::number;
use crate::progress::Progress;
use labels::{Label, Spread};
use nearest::Graph;
pub(super) use suggestions::{Changes, Suggestions};

/// Людина, як її бачить групування.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Person {
    pub(super) is_named: bool,
    pub(super) is_hidden: bool,
}

/// Усі обличчя колекції.
#[derive(Debug)]
pub(super) struct Faces {
    pub(super) vectors: Vec<Vector>,
    /// Чиє обличчя зараз.
    pub(super) owners: Vec<Option<u32>>,
    /// Чи віднесено його до людини користувачем.
    pub(super) is_confirmed: Vec<bool>,
    pub(super) siblings: Siblings,
    pub(super) persons: Vec<Person>,
    /// «Це не він»: обличчя й людина.
    pub(super) rejections: HashSet<(u32, u32)>,
}

impl Faces {
    pub(super) fn len(&self) -> usize {
        self.vectors.len()
    }

    fn numbers(&self) -> impl Iterator<Item = u32> + use<> {
        0..number(self.len())
    }

    fn is_of_named(&self, face: u32) -> bool {
        self.owners[face as usize].is_some_and(|person| self.persons[person as usize].is_named)
    }

    /// Чи може групування змінити, чиє це обличчя.
    pub(super) fn is_movable(&self, face: u32) -> bool {
        !self.is_confirmed[face as usize] && !self.is_of_named(face)
    }
}

/// Які обличчя з одного фото.
#[derive(Debug)]
pub(super) struct Siblings {
    /// Обличчя за фото.
    faces: Vec<u32>,
    /// Де в цьому ряду обличчя того самого фото.
    ranges: Vec<(u32, u32)>,
}

impl Siblings {
    /// `photos` — фото кожного обличчя.
    pub(super) fn new(photos: &[i64]) -> Self {
        let mut faces: Vec<u32> = (0..number(photos.len())).collect();
        faces.sort_by_key(|&face| photos[face as usize]);
        let mut ranges = vec![(0, 0); photos.len()];
        let mut start = 0;
        for photo in faces.chunk_by(|&a, &b| photos[a as usize] == photos[b as usize]) {
            let end = start + number(photo.len());
            for &face in photo {
                ranges[face as usize] = (start, end);
            }
            start = end;
        }
        Self { faces, ranges }
    }

    /// Решта облич того самого фото.
    fn of(&self, face: u32) -> impl Iterator<Item = u32> {
        let (start, end) = self.ranges[face as usize];
        self.faces[start as usize..end as usize]
            .iter()
            .copied()
            .filter(move |&other| other != face)
    }
}

/// Наскільки схожими мають бути обличчя.
#[derive(Debug, Clone, Copy)]
pub(super) struct Options {
    /// Від якої схожості двоє облич можуть бути однією людиною.
    pub(super) threshold: f32,
    /// Від якої схожості обличчя пропонується людині з іменем.
    pub(super) suggestion_threshold: f32,
    /// Менші групи без імені не складаються.
    pub(super) min_group_size: usize,
}

/// Що групувати.
#[derive(Debug, Clone, Copy)]
pub(super) enum Scope<'a> {
    /// Усі обличчя наново.
    All,
    /// Лише ці, щойно знайдені, й обличчя без людини, схожі на них: з ними нові можуть
    /// скласти групу. Решта лишаються, де є.
    New(&'a [u32]),
}

/// Обличчя, схоже на інше або на людину.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Similar {
    pub(super) face: u32,
    pub(super) similarity: f32,
}

impl Similar {
    /// Схожіші першими, а з рівних — з меншим номером.
    pub(super) fn closest_first(self, other: Self) -> Ordering {
        other
            .similarity
            .total_cmp(&self.similarity)
            .then(self.face.cmp(&other.face))
    }
}

/// Чиє обличчя після групування.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Owner {
    Nobody,
    /// Людина з [`Faces::persons`].
    Person(u32),
    /// Група з [`Grouping::groups`].
    Group(u32),
}

/// Результат групування.
#[derive(Debug)]
pub(super) struct Grouping {
    pub(super) owners: Vec<Owner>,
    /// Складені групи без імені. Здебільшого група та сама, що й до групування: тоді тут
    /// людина, чиє місце вона займає.
    pub(super) groups: Vec<Option<u32>>,
    /// Пропозиції людям, яким вони змінилися.
    pub(super) suggestions: Suggestions,
}

/// Групує обличчя. `stored` — теперішні пропозиції.
pub(super) fn group(
    faces: &Faces,
    stored: &Suggestions,
    options: Options,
    scope: Scope<'_>,
    cancel: &Cancel,
    progress: &Progress<'_>,
) -> Result<Grouping, Cancelled> {
    // Без облич людей з іменем: вони були б найсхожішими на нові обличчя тієї самої людини, і
    // ті не зібралися б у групу, яку їй можна запропонувати цілою.
    let pool: Vec<u32> = faces
        .numbers()
        .filter(|&face| !faces.is_of_named(face))
        .collect();
    let targets = Targets::new(&faces.vectors, &pool);
    let search = nearest::Search {
        faces,
        targets: &targets,
        threshold: options.threshold,
        cancel,
    };
    let mut graph = Graph::new(faces.len());
    let mut moving: Vec<u32>;
    let grouped = match scope {
        Scope::All => {
            graph.add(&pool, search.of_all(progress.part(0.0, 0.8))?);
            moving = pool.clone();
            moving.retain(|&face| faces.is_movable(face));
            0.8
        }
        Scope::New(new) => {
            moving = new.to_vec();
            moving.retain(|&face| faces.is_movable(face));
            moving.sort_unstable();
            moving.dedup();
            let found = search.of(&moving, progress.part(0.0, 0.3))?;
            let around = around(faces, &moving, &found);
            graph.add(&moving, found);
            graph.add(&around, search.of(&around, progress.part(0.3, 0.6))?);
            moving.extend(around);
            moving.sort_unstable();
            0.6
        }
    };
    drop(targets);
    graph.make_mutual();

    let labels = Spread::new(faces, &graph, &moving, options.threshold).run(cancel)?;
    // Далі потрібне місце під порівняння з людьми, а граф уже ні.
    drop(graph);
    let (owners, groups) = interpret(faces, options.min_group_size, &labels, &moving);
    let known: Vec<Option<u32>> = owners
        .iter()
        .map(|owner| match owner {
            Owner::Person(person) => Some(*person),
            // Групи без імені для пропозицій — те саме, що обличчя без людини.
            Owner::Nobody | Owner::Group(_) => None,
        })
        .collect();
    let changes = match scope {
        Scope::All => Changes {
            renewed: (0..number(faces.persons.len())).collect(),
            ..Changes::default()
        },
        Scope::New(new) => Changes {
            // Вектори знайдених наново могли змінитися, хоч людина й та сама.
            weakened: new
                .iter()
                .filter_map(|&face| known[face as usize])
                .collect(),
            faces: new.iter().copied().chain(moving).collect(),
            ..Changes::default()
        },
    };
    let suggestions = suggestions::update(
        faces,
        &known,
        options.suggestion_threshold,
        stored,
        &changes,
        cancel,
        progress.part(grouped, 1.0),
    )?;
    Ok(Grouping {
        owners,
        groups,
        suggestions,
    })
}

/// Обличчя без людини серед сусідів `found` облич `moving`, крім них самих; за зростанням.
fn around(faces: &Faces, moving: &[u32], found: &[Vec<Similar>]) -> Vec<u32> {
    let mut around: Vec<u32> = found
        .iter()
        .flatten()
        .map(|neighbor| neighbor.face)
        .filter(|&face| {
            faces.owners[face as usize].is_none() && moving.binary_search(&face).is_err()
        })
        .collect();
    around.sort_unstable();
    around.dedup();
    around
}

/// Мітки облич `moving` — це люди й нові групи; решта облич лишаються, де є.
fn interpret(
    faces: &Faces,
    min_group_size: usize,
    labels: &[Label],
    moving: &[u32],
) -> (Vec<Owner>, Vec<Option<u32>>) {
    let mut is_moving = vec![false; faces.len()];
    let mut owners: Vec<Owner> = faces
        .owners
        .iter()
        .map(|owner| owner.map_or(Owner::Nobody, Owner::Person))
        .collect();
    let mut members: HashMap<u32, Vec<u32>> = HashMap::new();
    for &face in moving {
        is_moving[face as usize] = true;
        owners[face as usize] = match labels[face as usize] {
            Label::Person(person) => Owner::Person(person),
            Label::Face(root) => {
                members.entry(root).or_default().push(face);
                Owner::Nobody
            }
        };
    }

    let mut groups: Vec<Vec<u32>> = members
        .into_iter()
        .map(|(root, mut group)| {
            // Мітка обличчя, яке лишилося, де було: воно в тій самій групі.
            if !is_moving[root as usize] {
                group.push(root);
                group.sort_unstable();
            }
            group
        })
        .filter(|group| group.len() >= min_group_size)
        .collect();
    groups.sort_unstable_by_key(|group| group[0]);
    for (index, group) in groups.iter().enumerate() {
        for &face in group {
            owners[face as usize] = Owner::Group(number(index));
        }
    }

    let mut is_replaceable = automatic(faces);
    drop_small_groups(
        faces,
        min_group_size,
        &is_moving,
        &is_replaceable,
        &mut owners,
    );
    // Місце групи не займає ніхто, доки в ній лишається хоч одне обличчя.
    for (owner, is_moving) in faces.owners.iter().zip(&is_moving) {
        if let Some(person) = owner
            && !is_moving
        {
            is_replaceable[*person as usize] = false;
        }
    }
    let replaced = replaced(faces, &groups, &is_replaceable);
    (owners, replaced)
}

/// Групи, які склало саме групування: без імені, не приховані й без облич, віднесених
/// користувачем.
fn automatic(faces: &Faces) -> Vec<bool> {
    let mut is_automatic: Vec<bool> = faces
        .persons
        .iter()
        .map(|person| !person.is_named && !person.is_hidden)
        .collect();
    for (owner, is_confirmed) in faces.owners.iter().zip(&faces.is_confirmed) {
        if let Some(person) = owner
            && *is_confirmed
        {
            is_automatic[*person as usize] = false;
        }
    }
    is_automatic
}

/// Розпускає автоматичні групи, від яких пішли чи до яких прийшли обличчя і які тепер замалі.
/// Решта груп лишаються, навіть малі: вони такі після видалення фото.
fn drop_small_groups(
    faces: &Faces,
    min_group_size: usize,
    is_moving: &[bool],
    is_automatic: &[bool],
    owners: &mut [Owner],
) {
    let mut sizes = vec![0; faces.persons.len()];
    let mut is_touched = vec![false; faces.persons.len()];
    for (face, owner) in owners.iter().enumerate() {
        if let Owner::Person(person) = owner {
            sizes[*person as usize] += 1;
            is_touched[*person as usize] |= is_moving[face];
        }
        if let Some(person) = faces.owners[face] {
            is_touched[person as usize] |= is_moving[face];
        }
    }
    for owner in owners {
        if let Owner::Person(person) = owner {
            let person = *person as usize;
            if is_automatic[person] && is_touched[person] && sizes[person] < min_group_size {
                *owner = Owner::Nobody;
            }
        }
    }
}

/// Чиє місце займає кожна група: тієї людини з `is_replaceable`, з якою в неї найбільше
/// спільних облич, і кожне місце — лише одна.
fn replaced(faces: &Faces, groups: &[Vec<u32>], is_replaceable: &[bool]) -> Vec<Option<u32>> {
    let mut common: HashMap<(usize, u32), usize> = HashMap::new();
    for (index, group) in groups.iter().enumerate() {
        for &face in group {
            if let Some(person) = faces.owners[face as usize]
                && is_replaceable[person as usize]
            {
                *common.entry((index, person)).or_default() += 1;
            }
        }
    }
    let mut common: Vec<_> = common.into_iter().collect();
    common.sort_unstable_by_key(|&(pair, count)| (std::cmp::Reverse(count), pair));

    let mut replaced = vec![None; groups.len()];
    let mut taken = HashSet::new();
    for ((group, person), _) in common {
        if replaced[group].is_none() && taken.insert(person) {
            replaced[group] = Some(person);
        }
    }
    replaced
}

/// Пропозиції, що змінилися після `changes`, без перегрупування. Порожній список — людині
/// більше нічого не пропонується.
pub(super) fn update_suggestions(
    faces: &Faces,
    threshold: f32,
    stored: &Suggestions,
    changes: &Changes,
) -> Suggestions {
    let updated = suggestions::update(
        faces,
        &faces.owners,
        threshold,
        stored,
        changes,
        &Cancel::new(),
        Progress::new(&|_| ()).part(0.0, 1.0),
    );
    updated.unwrap_or_default()
}

#[cfg(test)]
mod tests;

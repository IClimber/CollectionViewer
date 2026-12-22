#![allow(clippy::unwrap_used)]

use std::collections::BTreeMap;

use cv_fixtures::faces::face;
use cv_fixtures::random::Random;

use super::nearest::{NEIGHBORS, Search};
use super::suggestions::MAX_PER_PERSON;
use super::*;

const OPTIONS: Options = Options {
    threshold: 0.5,
    suggestion_threshold: 0.4,
    min_group_size: 3,
};

/// Обличчя для групування. Вектор складається з «осей людей» (0–9) і власної осі на решту
/// довжини, тож схожість двох облич — сума добутків їхніх часток на спільних осях.
struct Setup {
    faces: Faces,
    /// Кожне обличчя на своєму фото, доки не сказано інакше.
    photos: Vec<i64>,
    next_axis: usize,
}

impl Setup {
    fn new() -> Self {
        Self {
            faces: Faces {
                vectors: Vec::new(),
                owners: Vec::new(),
                is_confirmed: Vec::new(),
                siblings: Siblings::new(&[]),
                persons: Vec::new(),
                rejections: HashSet::new(),
            },
            photos: Vec::new(),
            next_axis: 10,
        }
    }

    fn vector(&mut self, vector: &Vector) -> u32 {
        let face = number(self.faces.len());
        self.faces.vectors.push(*vector);
        self.faces.owners.push(None);
        self.faces.is_confirmed.push(false);
        self.photos.push(i64::from(face));
        self.faces.siblings = Siblings::new(&self.photos);
        face
    }

    fn mixed(&mut self, parts: &[(usize, f32)]) -> u32 {
        let mut vector = [0.0; 128];
        let mut rest = 1.0;
        for &(axis, share) in parts {
            vector[axis] = share;
            rest -= share * share;
        }
        if rest > 1e-6 {
            vector[self.next_axis] = rest.sqrt();
            self.next_axis += 1;
        }
        self.vector(&vector)
    }

    fn face(&mut self, axis: usize, share: f32) -> u32 {
        self.mixed(&[(axis, share)])
    }

    fn of_shares(&mut self, axis: usize, count: usize, share: f32) -> Vec<u32> {
        (0..count).map(|_| self.face(axis, share)).collect()
    }

    /// Стільки облич, схожих між собою на `similarity`.
    fn similar(&mut self, axis: usize, count: usize, similarity: f32) -> Vec<u32> {
        self.of_shares(axis, count, similarity.sqrt())
    }

    fn person(&mut self, is_named: bool) -> u32 {
        self.faces.persons.push(Person {
            is_named,
            is_hidden: false,
        });
        number(self.faces.persons.len() - 1)
    }

    fn give(&mut self, faces: &[u32], person: u32) {
        for &face in faces {
            self.faces.owners[face as usize] = Some(person);
        }
    }

    fn confirm(&mut self, faces: &[u32], person: u32) {
        self.give(faces, person);
        for &face in faces {
            self.faces.is_confirmed[face as usize] = true;
        }
    }

    fn take(&mut self, faces: &[u32]) {
        for &face in faces {
            self.faces.owners[face as usize] = None;
            self.faces.is_confirmed[face as usize] = false;
        }
    }

    fn put_on_photo_of(&mut self, face: u32, other: u32) {
        self.photos[face as usize] = self.photos[other as usize];
        self.faces.siblings = Siblings::new(&self.photos);
    }

    fn group(&self) -> Grouping {
        self.group_with(OPTIONS)
    }

    fn group_with(&self, options: Options) -> Grouping {
        self.run(&Suggestions::new(), options, Scope::All)
    }

    fn group_new(&self, new: &[u32]) -> Grouping {
        self.run(&Suggestions::new(), OPTIONS, Scope::New(new))
    }

    fn run(&self, stored: &Suggestions, options: Options, scope: Scope<'_>) -> Grouping {
        let progress = Progress::new(&|_| ());
        group(
            &self.faces,
            stored,
            options,
            scope,
            &Cancel::new(),
            &progress,
        )
        .unwrap()
    }

    /// Пропозиції всім, пораховані з нічого.
    fn suggestions(&self, threshold: f32) -> Suggestions {
        let changes = Changes {
            renewed: (0..number(self.faces.persons.len())).collect(),
            ..Changes::default()
        };
        update_suggestions(&self.faces, threshold, &Suggestions::new(), &changes)
    }

    /// Приймає результат групування нових облич.
    fn accept(&mut self, grouping: &Grouping) {
        for (owner, new) in self.faces.owners.iter_mut().zip(&grouping.owners) {
            *owner = match new {
                Owner::Person(person) => Some(*person),
                Owner::Nobody | Owner::Group(_) => None,
            };
        }
    }
}

/// Обличчя кожної складеної групи.
fn groups(grouping: &Grouping) -> Vec<Vec<u32>> {
    let mut groups = vec![Vec::new(); grouping.groups.len()];
    for (face, owner) in (0..).zip(&grouping.owners) {
        if let Owner::Group(group) = owner {
            groups[*group as usize].push(face);
        }
    }
    groups
}

/// Хто має які обличчя, за першим із них. Група на місці людини — це та людина, `None` — нова.
fn owners(grouping: &Grouping) -> Vec<(Option<u32>, Vec<u32>)> {
    let mut owners: BTreeMap<(Option<u32>, Option<u32>), Vec<u32>> = BTreeMap::new();
    for (face, owner) in (0..).zip(&grouping.owners) {
        let owner = match owner {
            Owner::Nobody => continue,
            Owner::Person(person) => (Some(*person), None),
            Owner::Group(group) => match grouping.groups[*group as usize] {
                Some(person) => (Some(person), None),
                None => (None, Some(*group)),
            },
        };
        owners.entry(owner).or_default().push(face);
    }
    let mut owners: Vec<_> = owners
        .into_iter()
        .map(|((person, _), faces)| (person, faces))
        .collect();
    owners.sort_by_key(|(_, faces)| faces[0]);
    owners
}

fn suggested(suggestions: &Suggestions, person: u32) -> Vec<u32> {
    let mut faces: Vec<u32> = suggestions
        .get(&person)
        .into_iter()
        .flatten()
        .map(|suggestion| suggestion.face)
        .collect();
    faces.sort_unstable();
    faces
}

/// `stored`, у якому замінено списки з `updated`.
fn merged(stored: &Suggestions, updated: &Suggestions) -> Suggestions {
    let mut merged = stored.clone();
    merged.extend(updated.clone());
    merged.retain(|_, list| !list.is_empty());
    merged
}

#[test]
fn similar_faces_form_groups_of_at_least_the_minimum_size() {
    let mut setup = Setup::new();
    let ann = setup.similar(0, 5, 0.7);
    let bob = setup.similar(1, 4, 0.7);
    let pair = setup.similar(2, 2, 0.7);
    for axis in 3..6 {
        setup.face(axis, 1.0);
    }

    let grouping = setup.group();
    assert_eq!(groups(&grouping), [ann.clone(), bob.clone()]);
    assert_eq!(grouping.groups, [None, None]);
    assert!(
        grouping.owners[pair[0] as usize..]
            .iter()
            .all(|owner| *owner == Owner::Nobody)
    );

    let options = |min_group_size| Options {
        min_group_size,
        ..OPTIONS
    };
    assert_eq!(groups(&setup.group_with(options(2))), [ann, bob, pair]);
    assert_eq!(setup.group_with(options(1)).groups.len(), 6);
}

#[test]
fn a_face_like_two_people_does_not_join_their_groups() {
    let mut setup = Setup::new();
    let ann = setup.similar(0, 4, 0.9);
    let bob = setup.similar(1, 4, 0.9);
    let bridge = setup.mixed(&[(0, 0.6), (1, 0.6)]);

    let mut found = groups(&setup.group());
    for group in &mut found {
        group.retain(|&face| face != bridge);
    }
    assert_eq!(found, [ann, bob]);
}

/// Обличчя, кожне схоже лише на сусідні, як людина, що міняється з роками.
fn add_chain(setup: &mut Setup) -> Vec<u32> {
    (0..6_u8)
        .map(|step| {
            let angle = 0.9 * f32::from(step);
            setup.mixed(&[(0, angle.cos()), (1, angle.sin())])
        })
        .collect()
}

#[test]
fn a_chain_of_similar_faces_is_one_group() {
    let mut setup = Setup::new();
    let chain = add_chain(&mut setup);
    assert_eq!(groups(&setup.group()), [chain]);
}

#[test]
fn confirmed_faces_do_not_pull_a_chain_into_their_group() {
    let mut setup = Setup::new();
    let chain = add_chain(&mut setup);
    let person = setup.person(false);
    setup.confirm(&chain[5..], person);

    // Сусіднє схоже на саму групу, а далі вже ні: решта — нова група.
    let grouping = setup.group();
    assert_eq!(
        owners(&grouping),
        [
            (None, chain[..4].to_vec()),
            (Some(person), chain[4..].to_vec())
        ]
    );
}

#[test]
fn faces_like_confirmed_ones_join_their_unnamed_group() {
    let mut setup = Setup::new();
    let ann = setup.similar(0, 6, 0.7);
    let bob = setup.similar(1, 4, 0.7);
    let person = setup.person(false);
    setup.confirm(&ann[..1], person);

    assert_eq!(owners(&setup.group()), [(Some(person), ann), (None, bob)]);
}

#[test]
fn a_named_person_stays_and_similar_faces_are_only_suggested() {
    let mut setup = Setup::new();
    let ann = setup.similar(0, 6, 0.7);
    let odd = setup.face(1, 1.0);
    let person = setup.person(true);
    setup.confirm(&ann[..2], person);
    // Колись додане до неї групуванням, хоч і зовсім несхоже.
    setup.give(&[odd], person);

    let grouping = setup.group();
    assert_eq!(
        owners(&grouping),
        [
            (Some(person), vec![ann[0], ann[1], odd]),
            (None, ann[2..].to_vec())
        ]
    );
    assert_eq!(suggested(&grouping.suggestions, person), ann[2..]);
}

#[test]
fn new_faces_of_a_named_person_group_together_though_hers_are_more_similar() {
    // Її обличчя схожі між собою на 0,90, нові на неї — на 0,71, а між собою лише на 0,56:
    // серед найсхожіших сусідів нового були б самі її обличчя.
    let mut setup = Setup::new();
    let ann = setup.of_shares(0, 2 * NEIGHBORS, 0.95);
    let fresh = setup.of_shares(0, 4, 0.75);
    let person = setup.person(true);
    setup.confirm(&ann, person);

    let grouping = setup.group();
    assert_eq!(
        owners(&grouping),
        [(Some(person), ann), (None, fresh.clone())]
    );
    assert_eq!(suggested(&grouping.suggestions, person), fresh);
}

#[test]
fn atypical_confirmed_faces_do_not_pull_strangers() {
    for count in [1, 2] {
        let mut setup = Setup::new();
        let ann = setup.similar(0, 5, 0.7);
        // На решту її облич ці схожі менше за поріг, а чужі на них — більше.
        for _ in 0..count {
            let odd = setup.mixed(&[(0, 0.5), (5, 0.6), (6, 0.6)]);
            let person = if setup.faces.persons.is_empty() {
                setup.person(false)
            } else {
                0
            };
            setup.confirm(&[odd], person);
        }
        setup.confirm(&ann, 0);
        let stranger = setup.of_shares(5, 4, 0.9);
        let loner = setup.face(6, 0.9);

        let grouping = setup.group();
        assert_eq!(groups(&grouping), [stranger]);
        assert_eq!(grouping.owners[loner as usize], Owner::Nobody);
    }
}

#[test]
fn confirmed_faces_stay_and_rejected_ones_never_join() {
    let mut setup = Setup::new();
    let ann = setup.similar(0, 5, 0.7);
    let stranger = setup.face(1, 1.0);
    let person = setup.person(false);
    setup.confirm(&[ann[0], ann[1], stranger], person);
    setup.faces.rejections.insert((ann[4], person));

    // Відхилене — ні до неї, ні в окрему групу.
    assert_eq!(
        owners(&setup.group()),
        [(Some(person), vec![ann[0], ann[1], ann[2], ann[3], stranger])]
    );
}

#[test]
fn a_face_like_two_people_joins_the_nearer_allowed_one() {
    let mut setup = Setup::new();
    let ann = setup.similar(0, 3, 0.81);
    let bob = setup.similar(1, 3, 0.81);
    let mixed = setup.mixed(&[(0, 0.65), (1, 0.6)]);
    let (first, second) = (setup.person(false), setup.person(false));
    setup.confirm(&ann, first);
    setup.confirm(&bob, second);

    let owner = |setup: &Setup| setup.group().owners[mixed as usize];
    assert_eq!(owner(&setup), Owner::Person(first));
    setup.faces.rejections.insert((mixed, first));
    assert_eq!(owner(&setup), Owner::Person(second));
}

#[test]
fn faces_of_one_photo_are_never_one_person() {
    // Близнюки: дуже схожі, але щоразу разом на фото.
    let mut setup = Setup::new();
    let first = setup.similar(0, 4, 0.8);
    let second = setup.similar(0, 4, 0.8);
    for (&one, &other) in first.iter().zip(&second) {
        setup.put_on_photo_of(other, one);
    }

    let grouping = setup.group();
    for (&one, &other) in first.iter().zip(&second) {
        assert_ne!(
            grouping.owners[one as usize],
            grouping.owners[other as usize]
        );
    }

    let person = setup.person(true);
    setup.confirm(&first, person);
    assert_eq!(suggested(&setup.group().suggestions, person), [0; 0]);
}

#[test]
fn a_hidden_person_takes_similar_faces() {
    let mut setup = Setup::new();
    let faces = setup.similar(0, 5, 0.7);
    let person = setup.person(false);
    setup.faces.persons[0].is_hidden = true;
    setup.confirm(&faces[..1], person);

    let grouping = setup.group();
    assert_eq!(owners(&grouping), [(Some(person), faces)]);
    assert_eq!(grouping.suggestions, Suggestions::new());
}

#[test]
fn a_group_takes_the_place_of_the_automatic_one_it_shares_most_faces_with() {
    let mut setup = Setup::new();
    let ann = setup.similar(0, 5, 0.7);
    let bob = setup.similar(1, 4, 0.7);
    let (old_ann, old_mixed) = (setup.person(false), setup.person(false));
    let named = setup.person(true);
    setup.give(&ann[..4], old_ann);
    setup.give(&ann[4..], old_mixed);
    setup.give(&bob[1..], old_mixed);
    // Обличчя людини з іменем лишається в неї, навіть непідтверджене.
    setup.give(&bob[..1], named);

    assert_eq!(
        owners(&setup.group()),
        [
            (Some(old_ann), ann),
            (Some(named), bob[..1].to_vec()),
            (Some(old_mixed), bob[1..].to_vec())
        ]
    );
}

#[test]
fn faces_near_a_named_person_are_suggested_unless_rejected() {
    let mut setup = Setup::new();
    let ann = setup.similar(0, 4, 0.7);
    // Схожість на її обличчя 0,45: між порогом пропозицій і порогом групи.
    let share = 0.45 / 0.7_f32.sqrt();
    let maybe = setup.face(0, share);
    let rejected = setup.face(0, share);
    setup.face(0, 0.3);
    let others = setup.of_shares(0, 3, share);
    let person = setup.person(true);
    setup.confirm(&ann, person);
    setup.faces.rejections.insert((rejected, person));

    let grouping = setup.group();
    assert_eq!(grouping.groups, []);
    let expected: Vec<u32> = std::iter::once(maybe).chain(others).collect();
    assert_eq!(suggested(&grouping.suggestions, person), expected);
    for suggestion in &grouping.suggestions[&person] {
        assert!((suggestion.similarity - 0.45).abs() < 0.01);
    }
}

#[test]
fn the_nearest_are_the_most_similar_even_in_a_large_group() {
    let count = 3000;
    let setup = crowd(count, 11);
    let pool: Vec<u32> = (0..number(count)).collect();
    let targets = Targets::new(&setup.faces.vectors, &pool);
    let cancel = Cancel::new();
    let search = Search {
        faces: &setup.faces,
        targets: &targets,
        threshold: 0.3,
        cancel: &cancel,
    };
    let progress = Progress::new(&|_| ());
    let all = search.of_all(progress.part(0.0, 1.0)).unwrap();
    let some = search.of(&pool[100..200], progress.part(0.0, 1.0)).unwrap();
    assert_eq!(all[100..200], some[..]);

    for (face, neighbors) in all.iter().enumerate().step_by(97) {
        let mut expected: Vec<Similar> = pool
            .iter()
            .filter(|&&other| other as usize != face)
            .map(|&other| Similar {
                face: other,
                similarity: super::super::similarity::similarity(
                    &setup.faces.vectors[face],
                    &setup.faces.vectors[other as usize],
                ),
            })
            .filter(|neighbor| neighbor.similarity >= 0.3)
            .collect();
        assert!(expected.len() > 10 * NEIGHBORS);
        expected.sort_by(|a, b| b.similarity.total_cmp(&a.similarity));
        assert_eq!(neighbors.len(), NEIGHBORS);
        for (found, expected) in neighbors.iter().zip(&expected) {
            assert!((found.similarity - expected.similarity).abs() < 1e-5);
        }
    }
}

/// Стільки облич, схожих на одне спільне.
fn crowd(count: usize, seed: u64) -> Setup {
    let mut setup = Setup::new();
    setup.faces.vectors = (0..count as u64)
        .map(|number| face(seed, number, 1.0))
        .collect();
    setup.faces.owners = vec![None; count];
    setup.faces.is_confirmed = vec![false; count];
    setup.photos = (0..i64::from(number(count))).collect();
    setup.faces.siblings = Siblings::new(&setup.photos);
    setup
}

/// Шість «людей» по 18 облич, трохи схожих і на сусідню: обличчя осі `a` починаються з `18a`.
fn neighbors(seed: u64) -> Setup {
    let mut random = Random::new(seed);
    let mut setup = Setup::new();
    for axis in 0..6 {
        for _ in 0..18 {
            let own = 0.3 + 0.6 * random.fraction();
            let next = 0.3 * random.fraction();
            setup.mixed(&[(axis, own), ((axis + 1) % 6, next)]);
        }
    }
    setup
}

fn range(range: std::ops::Range<u32>) -> Vec<u32> {
    range.collect()
}

/// Оновлені пропозиції — ті самі, що й пораховані з нічого. Повертає їх.
fn assert_updated(
    setup: &Setup,
    threshold: f32,
    before: &Suggestions,
    changes: &Changes,
) -> Suggestions {
    let updated = update_suggestions(&setup.faces, threshold, before, changes);
    let after = setup.suggestions(threshold);
    assert_eq!(merged(before, &updated), after);
    after
}

fn moved(faces: &[u32], weakened: &[u32]) -> Changes {
    Changes {
        faces: faces.to_vec(),
        weakened: weakened.iter().copied().collect(),
        renewed: HashSet::new(),
    }
}

#[test]
fn updated_suggestions_equal_recomputed_ones() {
    const THRESHOLD: f32 = 0.3;
    for seed in 1..=5 {
        let mut setup = neighbors(seed);
        let (ann, bob) = (setup.person(true), setup.person(true));
        setup.confirm(&range(0..12), ann);
        setup.confirm(&range(36..48), bob);
        setup.faces.rejections.insert((16, ann));
        // Це обличчя їй не пропонується, доки в неї є інше з того самого фото.
        setup.put_on_photo_of(15, 5);
        let before = setup.suggestions(THRESHOLD);
        assert!(!suggested(&before, ann).contains(&15));

        let added = [12, 13, 14, 20, 21];
        setup.confirm(&added, ann);
        let before = assert_updated(&setup, THRESHOLD, &before, &moved(&added, &[]));

        // Втрачені обличчя й самі стають кандидатами.
        let lost = [5, 6, 7, 20, 21];
        setup.take(&lost);
        let before = assert_updated(&setup, THRESHOLD, &before, &moved(&lost, &[ann]));
        assert!(suggested(&before, ann).contains(&15));

        // Без імені пропозицій немає, зате її обличчя пропонуються іншим.
        setup.faces.persons[ann as usize].is_named = false;
        let hers: Vec<u32> = setup
            .faces
            .numbers()
            .filter(|&face| setup.faces.owners[face as usize] == Some(ann))
            .collect();
        let before = assert_updated(&setup, THRESHOLD, &before, &moved(&hers, &[]));
        assert!(!before.contains_key(&ann));

        // Ім'я повернули: тепер навпаки.
        setup.faces.persons[ann as usize].is_named = true;
        let renamed = Changes {
            renewed: HashSet::from([ann]),
            ..Changes::default()
        };
        assert_updated(&setup, THRESHOLD, &before, &renamed);
    }
}

#[test]
fn new_candidates_are_suggested_to_everyone_they_resemble() {
    const THRESHOLD: f32 = 0.15;
    for seed in 1..=5 {
        let mut setup = neighbors(seed);
        let persons = [setup.person(true), setup.person(true), setup.person(true)];
        let [ann, bob, carl] = persons;
        setup.confirm(&range(0..12), ann);
        setup.confirm(&range(18..30), bob);
        setup.confirm(&range(90..102), carl);
        setup.faces.rejections.insert((20, ann));
        setup.put_on_photo_of(24, 5);

        let before = setup.suggestions(THRESHOLD);
        setup.faces.persons[bob as usize].is_named = false;
        let before = assert_updated(&setup, THRESHOLD, &before, &moved(&range(18..30), &[]));
        let to_ann = suggested(&before, ann);
        assert!(to_ann.iter().any(|face| (18..30).contains(face)));
        assert!(!to_ann.contains(&20) && !to_ann.contains(&24));

        // Разом із ними — обличчя, які кандидатами вже були: вони нічого не міняють.
        let lost = range(90..96);
        setup.take(&lost);
        let changed: Vec<u32> = lost.into_iter().chain(54..72).collect();
        let after = assert_updated(&setup, THRESHOLD, &before, &moved(&changed, &[carl]));
        assert!(suggested(&after, ann).iter().any(|face| *face >= 90));
    }
}

#[test]
fn updated_suggestions_equal_recomputed_ones_when_the_list_is_full() {
    const THRESHOLD: f32 = 0.3;
    for seed in 1..=2 {
        let mut setup = crowd(3200, seed);
        let ann = setup.person(true);
        setup.confirm(&range(0..200), ann);
        for face in 0..20 {
            setup.photos[200 + face] = setup.photos[face];
        }
        setup.faces.siblings = Siblings::new(&setup.photos);
        let before = setup.suggestions(THRESHOLD);
        assert_eq!(before[&ann].len(), MAX_PER_PERSON);

        let added = range(1000..1050);
        setup.give(&added, ann);
        let mut before = assert_updated(&setup, THRESHOLD, &before, &moved(&added, &[]));

        // Одне, кілька (сусіди по фото стають кандидатами), майже всі.
        let several = (0..10).chain(1002..1005).collect();
        for lost in [vec![1001], several, range(15..195)] {
            setup.take(&lost);
            before = assert_updated(&setup, THRESHOLD, &before, &moved(&lost, &[ann]));
        }
    }
}

#[test]
fn new_faces_join_groups_and_form_new_ones_as_in_a_full_grouping() {
    let mut setup = Setup::new();
    let ann = setup.similar(0, 7, 0.7);
    let bob = setup.similar(1, 4, 0.7);
    let carl = setup.similar(2, 3, 0.7);
    let dan = setup.similar(3, 3, 0.7);
    setup.face(4, 1.0);
    let stranger = setup.face(5, 1.0);
    let (first, second) = (setup.person(false), setup.person(false));
    setup.give(&ann[..5], first);
    setup.give(&bob, second);
    let new: Vec<u32> = ann[5..]
        .iter()
        .chain(&carl)
        .chain(&dan[2..])
        .chain(&[stranger])
        .copied()
        .collect();

    let grouping = setup.group_new(&new);
    // Двох облич без людини на групу було мало, а з новим третім — досить.
    assert_eq!(
        owners(&grouping),
        [
            (Some(first), ann),
            (Some(second), bob),
            (None, carl),
            (None, dan)
        ]
    );
    assert_eq!(owners(&setup.group()), owners(&grouping));
}

#[test]
fn new_faces_leave_old_ones_where_they_are() {
    let mut setup = Setup::new();
    let ann = setup.similar(0, 6, 0.7);
    let bob = setup.similar(1, 4, 0.7);
    let (first, second) = (setup.person(false), setup.person(false));
    setup.give(&ann[..5], first);
    setup.give(&bob[1..], second);
    // Повне групування повернуло б його до Bob.
    setup.give(&bob[..1], first);

    let everything = [(Some(first), ann.clone()), (Some(second), bob.clone())];
    assert_eq!(owners(&setup.group()), everything);
    let mut with_stranger = ann.clone();
    with_stranger.push(bob[0]);
    assert_eq!(
        owners(&setup.group_new(&ann[5..])),
        [
            (Some(first), with_stranger),
            (Some(second), bob[1..].to_vec())
        ]
    );
}

#[test]
fn new_faces_join_a_group_with_confirmed_ones_only_if_like_it_as_a_whole() {
    let mut setup = Setup::new();
    let ann = setup.similar(0, 5, 0.7);
    let odd = setup.mixed(&[(0, 0.5), (5, 0.6), (6, 0.6)]);
    let stranger = setup.of_shares(5, 4, 0.9);
    let new = setup.similar(0, 1, 0.7);
    let person = setup.person(false);
    setup.confirm(&ann, person);
    setup.confirm(&[odd], person);

    let added: Vec<u32> = stranger.iter().chain(&new).copied().collect();
    let grouping = setup.group_new(&added);
    assert_eq!(grouping.owners[new[0] as usize], Owner::Person(person));
    assert_eq!(groups(&grouping), [stranger]);
    assert_eq!(owners(&setup.group()), owners(&grouping));
}

#[test]
fn faces_of_a_group_found_again_keep_its_place() {
    let mut setup = Setup::new();
    let ann = setup.similar(0, 4, 0.7);
    let bob = setup.similar(1, 4, 0.7);
    let (first, second) = (setup.person(false), setup.person(false));
    setup.give(&ann, first);
    setup.give(&bob, second);
    assert_eq!(
        owners(&setup.group_new(&bob)),
        [(Some(first), ann), (Some(second), bob)]
    );
}

#[test]
fn a_group_does_not_take_the_place_of_one_whose_other_faces_stay() {
    let mut setup = Setup::new();
    let ann = setup.similar(0, 4, 0.7);
    let carl = setup.similar(2, 3, 0.7);
    let mixed = setup.person(false);
    setup.give(&ann, mixed);
    setup.give(&carl, mixed);
    assert_eq!(
        owners(&setup.group_new(&carl)),
        [(Some(mixed), ann), (None, carl)]
    );
}

#[test]
fn an_automatic_group_left_too_small_is_dropped() {
    let mut setup = Setup::new();
    let ann = setup.similar(0, 4, 0.7);
    let bob = setup.similar(1, 2, 0.7);
    let changed_bob = setup.face(5, 1.0);
    let carl = setup.similar(2, 2, 0.7);
    let changed_carl = setup.face(6, 1.0);
    let dan = setup.similar(3, 2, 0.7);
    let persons: Vec<u32> = (0..4).map(|_| setup.person(false)).collect();
    setup.give(&ann, persons[0]);
    setup.give(&bob, persons[1]);
    setup.give(&[changed_bob], persons[1]);
    setup.give(&carl, persons[2]);
    setup.give(&[changed_carl], persons[2]);
    setup.confirm(&carl[..1], persons[2]);
    setup.give(&dan, persons[3]);

    // Обличчя двох груп знайдено наново, і вони вже інші. Група з підтвердженим обличчям
    // лишається; мала, якої нові не торкнулися, теж.
    assert_eq!(
        owners(&setup.group_new(&[changed_bob, changed_carl])),
        [
            (Some(persons[0]), ann),
            (Some(persons[2]), carl),
            (Some(persons[3]), dan)
        ]
    );
}

#[test]
fn an_automatic_group_still_too_small_after_new_faces_is_dropped() {
    // Після видалення фото в групі лишилося одне обличчя.
    let mut setup = Setup::new();
    let bob = setup.similar(1, 2, 0.7);
    let person = setup.person(false);
    setup.give(&bob[..1], person);
    assert_eq!(owners(&setup.group_new(&bob[1..])), []);
    assert_eq!(owners(&setup.group()), []);
}

#[test]
fn suggestions_after_grouping_new_faces_equal_recomputed_ones() {
    const THRESHOLD: f32 = 0.3;
    let options = Options {
        suggestion_threshold: THRESHOLD,
        ..OPTIONS
    };
    for seed in 1..=5 {
        let mut setup = neighbors(seed);
        let (ann, bob) = (setup.person(true), setup.person(true));
        let carl = setup.person(false);
        setup.confirm(&range(0..12), ann);
        setup.confirm(&range(36..48), bob);
        setup.confirm(&range(72..78), carl);
        let added = [12, 13, 14, 15, 25, 26, 27, 28, 29, 95, 96, 97];
        setup.put_on_photo_of(13, 3);

        let mut stored = setup.suggestions(THRESHOLD);
        for list in stored.values_mut() {
            list.retain(|suggestion| !added.contains(&suggestion.face));
        }
        // Знайдене наново стало схожим на іншого: найсхожіше на Ann, обличчя самої Ann і
        // підтверджене обличчя групи без імені.
        let again = stored[&ann][0].face;
        let like_bob = stored[&bob][0].face;
        for (face, model) in [(again, like_bob), (3, 30), (72, 0)] {
            setup.faces.vectors[face as usize] = setup.faces.vectors[model as usize];
        }
        let new: Vec<u32> = added.into_iter().chain([again, 3, 72]).collect();
        let grouping = setup.run(&stored, options, Scope::New(&new));

        setup.accept(&grouping);
        let expected = setup.suggestions(THRESHOLD);
        assert_eq!(merged(&stored, &grouping.suggestions), expected);
        assert!(suggested(&expected, ann).contains(&30));
        assert!(suggested(&expected, ann).contains(&72));
        assert!(suggested(&expected, bob).contains(&again));
    }
}

#[test]
fn suggestions_after_grouping_new_faces_equal_recomputed_ones_when_the_list_is_full() {
    const THRESHOLD: f32 = 0.3;
    let options = Options {
        suggestion_threshold: THRESHOLD,
        ..OPTIONS
    };
    let mut setup = crowd(3200, 1);
    let ann = setup.person(true);
    setup.confirm(&range(0..200), ann);
    let mut stored = setup.suggestions(THRESHOLD);

    // Зовсім інші тепер найсхожіші на неї, а потім — її власні.
    let best: Vec<u32> = stored[&ann][..5].iter().map(|found| found.face).collect();
    for again in [best, range(0..30)] {
        for &face in &again {
            for value in &mut setup.faces.vectors[face as usize] {
                *value = -*value;
            }
        }
        let grouping = setup.run(&stored, options, Scope::New(&again));
        setup.accept(&grouping);
        let expected = setup.suggestions(THRESHOLD);
        assert_eq!(expected[&ann].len(), MAX_PER_PERSON);
        assert_eq!(merged(&stored, &grouping.suggestions), expected);
        stored = expected;
    }
}

#[test]
fn a_cancelled_grouping_stops() {
    let setup = neighbors(1);
    let cancel = Cancel::new();
    cancel.cancel();
    let result = group(
        &setup.faces,
        &Suggestions::new(),
        OPTIONS,
        Scope::All,
        &cancel,
        &Progress::new(&|_| ()),
    );
    assert_eq!(result.unwrap_err(), Cancelled);
}

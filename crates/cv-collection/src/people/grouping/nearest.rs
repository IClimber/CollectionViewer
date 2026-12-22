//! Найсхожіші сусіди облич і граф, у який вони складаються.

use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use cv_core::cancel::{Cancel, Cancelled};

use super::{Faces, Similar};
use crate::people::similarity::{Comparison, Targets};
use crate::progress::Part;
use crate::{lock, number};

/// Скільки найсхожіших пам'ятає кожне обличчя.
pub(super) const NEIGHBORS: usize = 24;

/// Де шукати сусідів.
pub(super) struct Search<'a> {
    pub(super) faces: &'a Faces,
    /// Серед яких облич; за зростанням.
    pub(super) targets: &'a Targets<'a>,
    pub(super) threshold: f32,
    pub(super) cancel: &'a Cancel,
}

impl Search<'_> {
    /// Сусіди кожного обличчя з `targets`, найсхожіші першими; з рівних — з меншим номером.
    pub(super) fn of_all(&self, progress: Part<'_>) -> Result<Vec<Vec<Similar>>, Cancelled> {
        let faces = self.targets.faces;
        let nearest = Nearest::new(faces.len());
        self.comparison(faces, true, progress).run(
            |(), left, right, similarity| {
                nearest.offer(left, faces[right], similarity);
                nearest.offer(right, faces[left], similarity);
            },
            |(), ()| (),
        )?;
        Ok(nearest.into_lists())
    }

    /// Те саме для кожного з облич `queries`.
    pub(super) fn of(
        &self,
        queries: &[u32],
        progress: Part<'_>,
    ) -> Result<Vec<Vec<Similar>>, Cancelled> {
        let nearest = Nearest::new(queries.len());
        self.comparison(queries, false, progress).run(
            |(), query, target, similarity| {
                let face = self.targets.faces[target];
                if face != queries[query] {
                    nearest.offer(query, face, similarity);
                }
            },
            |(), ()| (),
        )?;
        Ok(nearest.into_lists())
    }

    fn comparison<'a>(
        &'a self,
        queries: &'a [u32],
        is_same: bool,
        progress: Part<'a>,
    ) -> Comparison<'a> {
        Comparison {
            vectors: &self.faces.vectors,
            queries,
            targets: self.targets,
            is_same,
            threshold: self.threshold,
            cancel: self.cancel,
            progress,
        }
    }
}

/// Списки найсхожіших, які поповнюють усі потоки разом.
struct Nearest {
    lists: Vec<Mutex<Vec<Similar>>>,
    /// Найменша схожість повного списку: слабша пара відкидається ще до замка, а у великій
    /// групі такі майже всі. Вона лише росте, тож застаріла пропускає зайве, але не губить.
    floors: Vec<AtomicU32>,
}

impl Nearest {
    fn new(count: usize) -> Self {
        Self {
            lists: std::iter::repeat_with(Mutex::default).take(count).collect(),
            floors: std::iter::repeat_with(AtomicU32::default)
                .take(count)
                .collect(),
        }
    }

    fn offer(&self, list: usize, face: u32, similarity: f32) {
        let floor = &self.floors[list];
        if similarity < f32::from_bits(floor.load(Ordering::Relaxed)) {
            return;
        }
        let mut list = lock(&self.lists[list]);
        let found = Similar { face, similarity };
        let place = list.partition_point(|other| other.closest_first(found).is_lt());
        if place == NEIGHBORS {
            return;
        }
        list.truncate(NEIGHBORS - 1);
        list.insert(place, found);
        if list.len() == NEIGHBORS {
            floor.store(list[NEIGHBORS - 1].similarity.to_bits(), Ordering::Relaxed);
        }
    }

    fn into_lists(self) -> Vec<Vec<Similar>> {
        self.lists
            .into_iter()
            .map(|list| {
                list.into_inner()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
            })
            .collect()
    }
}

/// Хто з ким пов'язаний.
pub(super) struct Graph(Vec<Vec<Similar>>);

impl Graph {
    /// `count` облич без зв'язків.
    pub(super) fn new(count: usize) -> Self {
        Self(vec![Vec::new(); count])
    }

    /// Пов'язує кожне з облич `faces` із його сусідами.
    pub(super) fn add(&mut self, faces: &[u32], neighbors: Vec<Vec<Similar>>) {
        for (&face, neighbors) in faces.iter().zip(neighbors) {
            self.0[face as usize] = neighbors;
        }
    }

    /// Зв'язує обличчя і навзаєм: досить, щоб одне було серед найсхожіших на інше.
    pub(super) fn make_mutual(&mut self) {
        let counts: Vec<usize> = self.0.iter().map(Vec::len).collect();
        for (index, count) in counts.into_iter().enumerate() {
            let face = number(index);
            for place in 0..count {
                let Similar {
                    face: other,
                    similarity,
                } = self.0[index][place];
                let neighbors = &mut self.0[other as usize];
                // Власні сусіди стоять першими, а далі — ті, хто додався тут, кожен по разу.
                if !neighbors
                    .iter()
                    .take(NEIGHBORS)
                    .any(|known| known.face == face)
                {
                    neighbors.push(Similar { face, similarity });
                }
            }
        }
    }

    pub(super) fn neighbors(&self, face: u32) -> &[Similar] {
        &self.0[face as usize]
    }
}

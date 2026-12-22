//! Поширення міток графом схожості.

use cv_core::cancel::{Cancel, Cancelled};
use cv_media::faces::{VECTOR_LENGTH, Vector};

use super::Faces;
use super::nearest::Graph;
use crate::people::similarity::{add, normalize, similarity};

/// Зазвичай мітки встановлюються за кілька проходів; більше — лише якщо вони ходять по колу.
const MAX_PASSES: usize = 50;
/// Однакова за змістом схожість, порахована з різних облич, різниться в останніх бітах.
const TIE_TOLERANCE: f32 = 1e-4;

/// Чиє обличчя. Порядок — це перевага, коли схожість рівна: спершу люди, далі менший номер.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Label {
    /// Людини з цим номером.
    Person(u32),
    /// Групи без імені, яку почало це обличчя.
    Face(u32),
}

/// Усе, що треба, щоб поширити мітки.
pub(super) struct Spread<'a> {
    faces: &'a Faces,
    graph: &'a Graph,
    /// Обличчя, які беруть мітки; решта тримають свої.
    moving: &'a [u32],
    threshold: f32,
    /// Середнє облич, які користувач відніс до групи без імені; `None` — таких немає.
    centers: Vec<Option<Box<Vector>>>,
    labels: Vec<Label>,
}

impl<'a> Spread<'a> {
    pub(super) fn new(
        faces: &'a Faces,
        graph: &'a Graph,
        moving: &'a [u32],
        threshold: f32,
    ) -> Self {
        let mut labels: Vec<Label> = faces
            .numbers()
            .zip(&faces.owners)
            .map(|(face, owner)| owner.map_or(Label::Face(face), Label::Person))
            .collect();
        for &face in moving {
            labels[face as usize] = Label::Face(face);
        }
        Self {
            faces,
            graph,
            moving,
            threshold,
            centers: centers(faces),
            labels,
        }
    }

    /// Мітка кожного обличчя, коли вони перестали мінятися.
    pub(super) fn run(mut self, cancel: &Cancel) -> Result<Vec<Label>, Cancelled> {
        for _ in 0..MAX_PASSES {
            cancel.check()?;
            let mut is_changed = false;
            for &face in self.moving {
                let label = self.choose(face);
                is_changed |= label != self.labels[face as usize];
                self.labels[face as usize] = label;
            }
            if !is_changed {
                break;
            }
        }
        Ok(self.labels)
    }

    /// Мітка, якої найбільше серед сусідів; якщо жодна не підходить, обличчя саме по собі.
    fn choose(&self, face: u32) -> Label {
        // Різних міток серед сусідів мало: простий ряд швидший за словник.
        let mut votes: Vec<(Label, f32)> = Vec::new();
        for neighbor in self.graph.neighbors(face) {
            let label = self.labels[neighbor.face as usize];
            match votes.iter_mut().find(|(known, _)| *known == label) {
                Some((_, weight)) => *weight += neighbor.similarity,
                None if self.is_allowed(face, label) => votes.push((label, neighbor.similarity)),
                None => {}
            }
        }

        let mut best = Label::Face(face);
        let mut best_weight = 0.0_f32;
        for (label, weight) in votes {
            let is_better = weight > best_weight + TIE_TOLERANCE
                || (weight >= best_weight - TIE_TOLERANCE && label < best);
            if is_better && self.is_like(face, label) {
                best = label;
                best_weight = best_weight.max(weight);
            }
        }
        best
    }

    /// Чи може обличчя взяти цю мітку: користувач не казав, що це не та людина, і її немає на
    /// тому самому фото.
    fn is_allowed(&self, face: u32, label: Label) -> bool {
        let is_rejected = matches!(label, Label::Person(person)
            if self.faces.rejections.contains(&(face, person)));
        !is_rejected
            && self
                .faces
                .siblings
                .of(face)
                .all(|sibling| self.labels[sibling as usize] != label)
    }

    /// Чи схоже обличчя на групу загалом, якщо її склав користувач.
    fn is_like(&self, face: u32, label: Label) -> bool {
        let Label::Person(person) = label else {
            return true;
        };
        self.centers[person as usize].as_ref().is_none_or(|center| {
            similarity(&self.faces.vectors[face as usize], center) >= self.threshold
        })
    }
}

fn centers(faces: &Faces) -> Vec<Option<Box<Vector>>> {
    let mut centers: Vec<Option<Box<Vector>>> = vec![None; faces.persons.len()];
    for (face, vector) in faces.vectors.iter().enumerate() {
        if let Some(person) = faces.owners[face]
            && faces.is_confirmed[face]
            && !faces.persons[person as usize].is_named
        {
            let center =
                centers[person as usize].get_or_insert_with(|| Box::new([0.0; VECTOR_LENGTH]));
            add(center, vector);
        }
    }
    for center in centers.iter_mut().flatten() {
        normalize(center);
    }
    centers
}

//! Вигадані вектори облич.

use crate::random::Random;

/// Вектор обличчя одиничної довжини.
pub type Vector = [f32; 128];

/// Обличчя людини `person`. `noise` — наскільки воно відрізняється від решти її облич, `number`
/// — чим саме.
#[must_use]
pub fn face(person: u64, number: u64, noise: f32) -> Vector {
    let mut vector = values(person);
    // Однакові числа людини й обличчя мають давати різні ряди.
    for (value, other) in vector.iter_mut().zip(values(number ^ 0xFACE_0000_0000)) {
        *value += noise * other;
    }
    normalized(vector)
}

/// Обличчя зі схожістю рівно `similarity` на `face(person, 0, 0.0)`; решта в ньому від людини
/// `other`, для кожного `number` трохи інша.
#[must_use]
pub fn like(similarity: f32, person: u64, other: u64, number: u64) -> Vector {
    let person = face(person, 0, 0.0);
    let mut rest = face(other, number, 0.05);
    let common = dot(&person, &rest);
    for (value, own) in rest.iter_mut().zip(person) {
        *value -= common * own;
    }
    let mut mixed = normalized(rest);
    let share = (1.0 - similarity * similarity).sqrt();
    for (value, own) in mixed.iter_mut().zip(person) {
        *value = similarity * own + share * *value;
    }
    mixed
}

/// Той самий напрямок, але довжиною 1.
#[must_use]
pub fn normalized(mut vector: Vector) -> Vector {
    let length = dot(&vector, &vector).sqrt();
    for value in &mut vector {
        *value /= length;
    }
    vector
}

/// Схожість двох облич.
#[must_use]
pub fn dot(left: &Vector, right: &Vector) -> f32 {
    left.iter().zip(right).map(|(a, b)| a * b).sum()
}

fn values(seed: u64) -> Vector {
    let mut random = Random::new(seed);
    std::array::from_fn(|_| random.fraction() * 2.0 - 1.0)
}

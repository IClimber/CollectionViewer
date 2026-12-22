//! Випадкові числа для тестів.

/// Найпростіший генератор: тести мають щоразу отримувати ті самі числа.
#[derive(Debug)]
pub struct Random(u64);

impl Random {
    /// Ряд чисел, який задає `seed`.
    #[must_use]
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Наступне число.
    pub fn number(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mixed = (self.0 ^ self.0 >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let mixed = (mixed ^ mixed >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        mixed ^ mixed >> 31
    }

    /// Число, менше за `limit`.
    pub fn below(&mut self, limit: u64) -> u64 {
        self.number() % limit
    }

    /// Число від 0 до 1.
    #[allow(clippy::cast_precision_loss)]
    pub fn fraction(&mut self) -> f32 {
        (self.number() >> 40) as f32 / (1_u64 << 24) as f32
    }
}

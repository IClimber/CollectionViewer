//! Скасування довгої операції.
//!
//! Один знак на всі потоки операції: кнопка в діалозі ставить його, а сама операція час від
//! часу перевіряє й зупиняється. Нічого не чекає й не блокує.

use std::sync::atomic::{AtomicBool, Ordering};

/// Операцію скасовано.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

impl std::fmt::Display for Cancelled {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Operation was cancelled.")
    }
}

impl std::error::Error for Cancelled {}

/// Знак скасування, спільний для всіх, хто робить одну операцію.
#[derive(Debug, Default)]
pub struct Cancel(AtomicBool);

impl Cancel {
    /// Нескасована операція.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Просить зупинитися. Поставлений знак уже не знімається.
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }

    /// Чи просили зупинитися.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Relaxed)
    }

    /// Перевірка посеред роботи: `Err`, якщо просили зупинитися.
    ///
    /// # Errors
    ///
    /// [`Cancelled`], якщо знак поставлено.
    pub fn check(&self) -> Result<(), Cancelled> {
        if self.is_cancelled() {
            Err(Cancelled)
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sign_is_set_once_and_stays() {
        let cancel = Cancel::new();
        assert_eq!(cancel.check(), Ok(()));

        cancel.cancel();
        assert!(cancel.is_cancelled());
        assert_eq!(cancel.check(), Err(Cancelled));
    }
}

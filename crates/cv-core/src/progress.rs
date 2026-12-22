//! Поступ довгої операції для діалогу.
//!
//! Операція над тисячами дрібних файлів звітує сотні разів на секунду, а діалог стільки
//! оновлень не потребує. Тому звіт лише лишає тут останні значення, а діалог сам бере їх,
//! коли малює.

use std::sync::{Mutex, PoisonError};

/// Те, що показує діалог.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Values {
    /// Частка виконаного від 0 до 1; `None` — поступ невідомий.
    pub fraction: Option<f64>,
    /// Що саме зараз обробляється.
    pub item: String,
}

/// Поступ операції: пише її потік, читає діалог.
#[derive(Debug, Default)]
pub struct Progress(Mutex<Values>);

impl Progress {
    /// Новий поступ: нічого ще не звітовано.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Приймає звіт операції.
    pub fn report(&self, fraction: Option<f64>, item: &str) {
        let mut values = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        values.fraction = fraction;
        item.clone_into(&mut values.item);
    }

    /// Останнє, про що звітувала операція.
    #[must_use]
    pub fn latest(&self) -> Values {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dialog_sees_the_last_report() {
        let progress = Progress::new();
        assert_eq!(progress.latest(), Values::default());

        progress.report(Some(0.1), "first");
        progress.report(None, "second");

        let latest = progress.latest();
        assert_eq!(latest.item, "second");
        assert_eq!(latest.fraction, None);
    }
}

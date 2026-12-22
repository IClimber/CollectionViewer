//! Поступ довгої роботи.

use std::sync::Mutex;

use crate::lock;

/// Каже про поступ, коли зростає відсоток зробленого. Звіти йдуть із різних потоків, і
/// запізнілі пропускаються.
pub(crate) struct Progress<'a> {
    report: &'a (dyn Fn(f64) + Sync),
    reported: Mutex<Option<u32>>,
}

/// Частина роботи: від `from` до `to` всієї.
#[derive(Clone, Copy)]
pub(crate) struct Part<'a> {
    whole: &'a Progress<'a>,
    from: f64,
    to: f64,
}

impl<'a> Progress<'a> {
    pub(crate) fn new(report: &'a (dyn Fn(f64) + Sync)) -> Self {
        Self {
            report,
            reported: Mutex::default(),
        }
    }

    /// Зроблено частку `done` усієї роботи.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub(crate) fn report(&self, done: f64) {
        let percent = Some((done * 100.0) as u32);
        let mut reported = lock(&self.reported);
        if percent > *reported {
            *reported = percent;
            (self.report)(done);
        }
    }

    pub(crate) fn part(&'a self, from: f64, to: f64) -> Part<'a> {
        Part {
            whole: self,
            from,
            to,
        }
    }
}

impl Part<'_> {
    /// Частина цієї частини.
    pub(crate) fn part(&self, from: f64, to: f64) -> Self {
        let length = self.to - self.from;
        Self {
            whole: self.whole,
            from: self.from + length * from,
            to: self.from + length * to,
        }
    }

    /// Зроблено `done` із `count` однакових кроків цієї частини.
    #[allow(clippy::cast_precision_loss)]
    pub(crate) fn report(&self, done: usize, count: usize) {
        let done = done as f64 / count as f64;
        self.whole.report(self.from + (self.to - self.from) * done);
    }
}

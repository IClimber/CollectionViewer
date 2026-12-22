//! Поступ операції: у байтах даних, які копіюються, або в кроках, якщо не копіюється нічого.

use std::path::Path;

use cv_core::{path, size};

use crate::copy::CopyProgress;
use crate::operation::Report;

/// Поступ однієї операції.
pub(crate) struct Meter<'a> {
    report: &'a Report<'a>,
    size_unit_limit: u64,
    /// Що робить операція: «Copying».
    verb: &'a str,
    steps: usize,
    total: u64,
    total_text: String,

    steps_done: usize,
    /// Байти кроків, які вже позаду.
    before: u64,
    step_size: u64,
    step_done: u64,
    /// Тека, у якій лежить елемент кроку.
    step_directory: &'a str,
    item: String,
}

impl<'a> Meter<'a> {
    /// `total` — скільки байтів скопіюють усі кроки разом.
    pub(crate) fn new(
        report: &'a Report<'a>,
        size_unit_limit: u64,
        verb: &'a str,
        steps: usize,
        total: u64,
    ) -> Self {
        Self {
            report,
            size_unit_limit,
            verb,
            steps,
            total,
            total_text: size::format(total, size_unit_limit),
            steps_done: 0,
            before: 0,
            step_size: 0,
            step_done: 0,
            step_directory: "",
            item: String::new(),
        }
    }

    /// Починається крок з елементом `path`, який копіює `size` байтів.
    pub(crate) fn step_started(&mut self, path: &'a str, size: u64) {
        self.step_directory = path::parent(path);
        self.step_size = size;
        self.step_done = 0;
        path::file_name(path).clone_into(&mut self.item);
        self.show();
    }

    /// Крок позаду, вдалий чи ні.
    pub(crate) fn step_finished(&mut self) {
        self.steps_done += 1;
        self.before += self.step_size;
        self.step_size = 0;
        self.step_done = 0;
        self.show();
    }

    #[allow(clippy::cast_precision_loss)] // Лише смужка в діалозі.
    pub(crate) fn show(&self) {
        let (verb, item) = (self.verb, &self.item);
        if self.total == 0 {
            let fraction = self.steps_done as f64 / self.steps.max(1) as f64;
            (self.report)(Some(fraction), &format!("{verb}: \"{item}\""));
            return;
        }

        // Файл, що виріс після підрахунку, не виводить смужку за межі свого кроку.
        let done = self.before + self.step_done.min(self.step_size);
        let of = &self.total_text;
        let done_text = size::format(done, self.size_unit_limit);
        (self.report)(
            Some(done as f64 / self.total as f64),
            &format!("{verb}: \"{item}\"  ({done_text} of {of})"),
        );
    }
}

impl CopyProgress for Meter<'_> {
    fn file_started(&mut self, path: &Path) {
        // Файл у теці показуємо разом із нею: «Videos/day 1/clip.mp4».
        let shown = path.strip_prefix(self.step_directory).unwrap_or(path);
        self.item = shown.display().to_string();
        self.show();
    }

    fn copied(&mut self, bytes: u64) {
        self.step_done += bytes;
        self.show();
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// Що показано останнім.
    #[derive(Default)]
    struct Shown(RefCell<(f64, String)>);

    impl Shown {
        fn set(&self, fraction: Option<f64>, item: &str) {
            self.0.replace((fraction.unwrap_or(-1.0), item.to_owned()));
        }

        fn assert(&self, fraction: f64, item: &str) {
            let shown = self.0.borrow();
            assert!((shown.0 - fraction).abs() < 1e-9, "{shown:?}");
            assert_eq!(shown.1, item);
        }
    }

    #[test]
    fn the_bar_moves_by_bytes_within_a_folder_and_shows_its_files() {
        let shown = Shown::default();
        let report = |fraction: Option<f64>, item: &str| shown.set(fraction, item);
        let mut meter = Meter::new(&report, 512, "Copying", 2, 4096);

        meter.step_started("/src/Videos", 3072);
        meter.file_started(Path::new("/src/Videos/day 1/clip.mp4"));
        meter.copied(1024);
        shown.assert(0.25, "Copying: \"Videos/day 1/clip.mp4\"  (1 KiB of 4 KiB)");
        meter.copied(4096);
        shown.assert(0.75, "Copying: \"Videos/day 1/clip.mp4\"  (3 KiB of 4 KiB)");
        meter.step_finished();

        meter.step_started("/src/a.txt", 1024);
        meter.file_started(Path::new("/src/a.txt"));
        meter.copied(512);
        shown.assert(0.875, "Copying: \"a.txt\"  (3.5 KiB of 4 KiB)");
        meter.step_finished();
        shown.assert(1.0, "Copying: \"a.txt\"  (4 KiB of 4 KiB)");
    }

    #[test]
    fn a_failed_step_moves_the_bar_past_it() {
        let shown = Shown::default();
        let report = |fraction: Option<f64>, item: &str| shown.set(fraction, item);
        let mut meter = Meter::new(&report, 512, "Moving", 2, 2048);
        meter.step_started("/a", 1024);
        meter.copied(100);
        meter.step_finished();
        shown.assert(0.5, "Moving: \"a\"  (1 KiB of 2 KiB)");
    }

    #[test]
    fn without_data_to_copy_the_bar_moves_by_steps() {
        let shown = Shown::default();
        let report = |fraction: Option<f64>, item: &str| shown.set(fraction, item);
        let mut meter = Meter::new(&report, 512, "Moving", 4, 0);
        meter.step_started("/a", 0);
        shown.assert(0.0, "Moving: \"a\"");
        meter.step_finished();
        shown.assert(0.25, "Moving: \"a\"");
    }
}

//! Поступ довгої операції для діалогу.
//!
//! Операція над тисячами дрібних файлів звітує сотні разів на секунду, а діалог стільки
//! оновлень не потребує й не витримає. Тому останні значення зберігаються тут, а показ іде
//! не частіше ніж раз на 50 мс. Останній звіт ніколи не губиться: відкладений показ віддає
//! саме його.
//!
//! Годинника тут немає навмисно: час приходить ззовні, тож перевіряти все можна без
//! очікувань.

use std::sync::Mutex;
use std::time::Duration;

/// Не частіше ніж раз на стільки оновлюється діалог.
pub const MIN_INTERVAL: Duration = Duration::from_millis(50);

/// Що робити зі звітом, який щойно прийняли.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    /// Показати одразу.
    Now,
    /// Показати, коли мине цей час.
    After(Duration),
    /// Нічого не робити: показ уже замовлено, і він візьме найсвіжіші значення.
    Scheduled,
}

/// Значення, які бачить діалог.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Values {
    /// Частка виконаного від 0 до 1; `None` — поступ невідомий.
    pub fraction: Option<f64>,
    /// Що саме зараз обробляється.
    pub item: Option<String>,
}

/// Поступ операції.
#[derive(Debug, Default)]
pub struct Progress {
    pending: Mutex<Pending>,
}

#[derive(Debug, Default)]
struct Pending {
    latest: Values,
    scheduled: bool,
    /// Поки показу не було, перший звіт показується одразу.
    last_shown: Option<Duration>,
}

impl Progress {
    /// Новий поступ: нічого ще не звітовано.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Приймає звіт і каже, коли його показувати. `now` — час від початку операції.
    pub fn report(&self, now: Duration, fraction: Option<f64>, item: Option<&str>) -> Show {
        let Ok(mut pending) = self.pending.lock() else {
            return Show::Scheduled;
        };

        pending.latest = Values {
            fraction,
            item: item.map(ToOwned::to_owned),
        };

        if pending.scheduled {
            return Show::Scheduled;
        }
        pending.scheduled = true;

        let wait = pending.last_shown.map_or(Duration::ZERO, |last| {
            MIN_INTERVAL.saturating_sub(now.saturating_sub(last))
        });
        if wait.is_zero() {
            Show::Now
        } else {
            Show::After(wait)
        }
    }

    /// Віддає значення для показу й відмічає, що показ відбувся.
    pub fn take(&self, now: Duration) -> Values {
        let Ok(mut pending) = self.pending.lock() else {
            return Values::default();
        };

        pending.scheduled = false;
        pending.last_shown = Some(now);
        pending.latest.clone()
    }

    /// Найсвіжіші звітовані значення, зокрема ті, яких діалог ще не показав.
    #[must_use]
    pub fn latest(&self) -> Values {
        self.pending
            .lock()
            .map_or_else(|_| Values::default(), |pending| pending.latest.clone())
    }
}

/// Лічильник оброблених елементів: перетворює «скільки зроблено» на частку.
///
/// Частка — дробове число, тож дуже великі кількості втрачали б точність; для кількості
/// файлів це недосяжно, а показує вона смужку поступу, де й точність ні до чого.
#[derive(Debug)]
pub struct Counting {
    total: f64,
    finished: u64,
}

#[allow(clippy::cast_precision_loss)]
impl Counting {
    /// Лічильник на `total` елементів. Нуль елементів не ділить на нуль.
    #[must_use]
    pub fn new(total: u64) -> Self {
        Self {
            total: if total == 0 { 1.0 } else { total as f64 },
            finished: 0,
        }
    }

    /// Частка перед обробкою наступного елемента: перший звіт — нуль.
    pub fn next_fraction(&mut self) -> f64 {
        let fraction = self.finished as f64 / self.total;
        self.finished += 1;
        fraction
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::cast_precision_loss)]

    use super::*;

    fn ms(value: u64) -> Duration {
        Duration::from_millis(value)
    }

    #[test]
    fn the_first_report_is_shown_at_once_and_the_next_one_replaces_it() {
        let progress = Progress::new();

        assert_eq!(progress.report(ms(0), Some(0.1), Some("first")), Show::Now);
        // Другий звіт прийшов до показу, тож окремого показу не замовляє.
        assert_eq!(
            progress.report(ms(0), Some(0.2), Some("second")),
            Show::Scheduled
        );

        let shown = progress.take(ms(0));
        assert_eq!(shown.item.as_deref(), Some("second"));
        assert_eq!(shown.fraction, Some(0.2));
    }

    #[test]
    fn a_report_right_after_an_update_waits_out_the_interval() {
        let progress = Progress::new();
        progress.report(ms(0), Some(0.1), Some("first"));
        progress.take(ms(0));

        assert_eq!(
            progress.report(ms(10), Some(0.3), Some("third")),
            Show::After(ms(40))
        );
        assert_eq!(progress.latest().item.as_deref(), Some("third"));
    }

    #[test]
    fn a_thousand_reports_in_three_hundred_milliseconds_are_shown_a_few_times() {
        let progress = Progress::new();
        let mut shows = 0;
        let mut next_show: Option<Duration> = None;

        for step in 1..=1000_u64 {
            let now = Duration::from_micros(step * 300);
            if next_show.is_some_and(|due| due <= now) {
                progress.take(now);
                next_show = None;
                shows += 1;
            }

            match progress.report(now, Some(step as f64 / 1000.0), Some("item")) {
                Show::Now => {
                    progress.take(now);
                    next_show = None;
                    shows += 1;
                }
                Show::After(wait) => next_show = Some(now + wait),
                Show::Scheduled => {}
            }
        }

        // 300 мс операції — не більше ніж сім показів, і останні значення не загубилися.
        assert!((2..=7).contains(&shows), "показів: {shows}");
        assert_eq!(progress.latest().fraction, Some(1.0));
    }

    #[test]
    fn counting_starts_at_zero_and_an_empty_total_does_not_divide_by_zero() {
        let mut counting = Counting::new(4);
        assert_eq!(counting.next_fraction(), 0.0);
        assert_eq!(counting.next_fraction(), 0.25);

        let mut empty = Counting::new(0);
        assert_eq!(empty.next_fraction(), 0.0);
    }
}

//! Дата й час так, як їх прийнято писати мовою системи.

use std::cell::OnceCell;
use std::time::SystemTime;

use gtk::glib;

thread_local! {
    /// Формат короткого часу: на 12 чи на 24 години.
    static SHORT_TIME: OnceCell<&'static str> = const { OnceCell::new() };
}

/// Коротка дата з годиною й хвилиною — для списку.
#[must_use]
pub fn short(time: SystemTime) -> String {
    let format = SHORT_TIME.with(|format| *format.get_or_init(short_time_format));
    text(time, &format!("%x {format}"))
}

/// Повна дата з днем тижня й секундами.
#[must_use]
pub fn long(time: SystemTime) -> String {
    text(time, "%A, %-e %B %Y, %X")
}

/// Окремого формату без секунд локаль не має, але з повного видно, скільки годин на її
/// годиннику.
fn short_time_format() -> &'static str {
    let is_24_hour = glib::DateTime::from_utc(2000, 1, 1, 13, 0, 0.0)
        .and_then(|afternoon| afternoon.format("%X"))
        .is_ok_and(|text| text.starts_with("13"));
    if is_24_hour { "%H:%M" } else { "%-I:%M %p" }
}

fn text(time: SystemTime, format: &str) -> String {
    let seconds = match time.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_secs()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_secs()).map_or(i64::MIN, |past| -past),
    };
    glib::DateTime::from_unix_local(seconds)
        .and_then(|time| time.format(format))
        .map_or_default(Into::into)
}

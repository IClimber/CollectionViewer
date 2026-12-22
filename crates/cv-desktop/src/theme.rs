//! Світла чи темна тема системи. Її каже портал стільниці, спільний для GNOME і Cinnamon.

use gio::glib::{self, VariantTy, prelude::*};

const PORTAL: &str = "org.freedesktop.portal.Desktop";
const OBJECT: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.Settings";
const NAMESPACE: &str = "org.freedesktop.appearance";
const KEY: &str = "color-scheme";
/// Решта значень — «байдуже» і «світла».
const PREFER_DARK: u32 = 1;
/// Скільки чекати на відповідь, мілісекунди: доти вікно не з'явиться.
const TIMEOUT: i32 = 1000;

/// Чи просить система темну тему.
///
/// # Errors
///
/// Порталу немає або він не відповів.
pub fn is_dark(bus: &gio::DBusConnection) -> Result<bool, glib::Error> {
    let reply = bus.call_sync(
        Some(PORTAL),
        OBJECT,
        INTERFACE,
        "ReadOne",
        Some(&(NAMESPACE, KEY).to_variant()),
        VariantTy::new("(v)").ok(),
        gio::DBusCallFlags::NONE,
        TIMEOUT,
        gio::Cancellable::NONE,
    )?;
    Ok(asks_for_dark(&reply.child_value(0)))
}

/// Кличе `changed`, коли в системі змінили тему, доки живе підписка.
pub fn connect_changed(
    bus: &gio::DBusConnection,
    changed: impl Fn(bool) + 'static,
) -> gio::SignalSubscription {
    bus.subscribe_to_signal(
        Some(PORTAL),
        Some(INTERFACE),
        Some("SettingChanged"),
        Some(OBJECT),
        Some(NAMESPACE),
        gio::DBusSignalFlags::NONE,
        move |signal| {
            // Тема — одне з кількох значень цього розділу.
            if signal.parameters.type_() == "(ssv)"
                && signal.parameters.child_value(1).str() == Some(KEY)
            {
                changed(asks_for_dark(&signal.parameters.child_value(2)));
            }
        },
    )
}

fn asks_for_dark(value: &glib::Variant) -> bool {
    value.as_variant().and_then(|value| value.get()) == Some(PREFER_DARK)
}

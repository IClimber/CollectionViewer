//! Тема системи від підробленого порталу: тест запускає себе ще раз в окремому сеансі D-Bus.

#![allow(clippy::unwrap_used, missing_docs)]

mod common;

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use cv_desktop::theme::{connect_changed, is_dark};
use gio::glib::{self, prelude::*};

const CHILD: &str = "THEME_TEST_CHILD";
const PORTAL: &str = "org.freedesktop.portal.Desktop";
const OBJECT: &str = "/org/freedesktop/portal/desktop";
const INTERFACE: &str = "org.freedesktop.portal.Settings";
const APPEARANCE: &str = "org.freedesktop.appearance";
const METHODS: &str = "<node><interface name='org.freedesktop.portal.Settings'>
    <method name='ReadOne'>
        <arg type='s' direction='in'/><arg type='s' direction='in'/><arg type='v' direction='out'/>
    </method>
</interface></node>";

fn wait_until(condition: impl Fn() -> bool) {
    while !condition() {
        glib::MainContext::default().iteration(true);
    }
}

/// Питає з іншого потоку: у цьому відповідає портал.
fn asked(bus: &gio::DBusConnection) -> Result<bool, glib::Error> {
    let bus = bus.clone();
    let question = gio::spawn_blocking(move || is_dark(&bus));
    glib::MainContext::default().block_on(question).unwrap()
}

/// Не тест, а процес в окремому сеансі.
#[test]
fn child() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE).unwrap();
    // Ім'я — перше: без нього шина запустила б справжній портал.
    let is_there = Rc::new(Cell::new(false));
    let _name = gio::bus_own_name_on_connection(
        &bus,
        PORTAL,
        gio::BusNameOwnerFlags::NONE,
        {
            let is_there = Rc::clone(&is_there);
            move |_, _| is_there.set(true)
        },
        |_, _| {},
    );
    wait_until(|| is_there.get());
    assert!(asked(&bus).is_err());

    let scheme = Rc::new(Cell::new(1_u32));
    let methods = gio::DBusNodeInfo::for_xml(METHODS).unwrap();
    bus.register_object(OBJECT, &methods.lookup_interface(INTERFACE).unwrap())
        .method_call({
            let scheme = Rc::clone(&scheme);
            move |_, _, _, _, _, question, invocation| {
                assert_eq!(question, (APPEARANCE, "color-scheme").to_variant());
                invocation.return_value(Some(&(scheme.get().to_variant(),).to_variant()));
            }
        })
        .build()
        .unwrap();
    for (value, expected) in [(0, false), (1, true), (2, false)] {
        scheme.set(value);
        assert_eq!(asked(&bus).unwrap(), expected, "{value}");
    }

    let heard = Rc::new(RefCell::new(Vec::new()));
    let subscription = connect_changed(&bus, {
        let heard = Rc::clone(&heard);
        move |is_dark| heard.borrow_mut().push(is_dark)
    });
    let say = |key: &str, value: glib::Variant| {
        let change = (APPEARANCE, key, value).to_variant();
        bus.emit_signal(None, OBJECT, INTERFACE, "SettingChanged", Some(&change))
            .unwrap();
    };
    say("contrast", 1_u32.to_variant());
    say("color-scheme", 1_u32.to_variant());
    say("color-scheme", "dark".to_variant());
    wait_until(|| heard.borrow().len() == 2);
    assert_eq!(*heard.borrow(), [true, false]);
    drop(subscription);
}

#[test]
fn the_theme_is_the_one_the_desktop_portal_tells() {
    common::run_child(&[(CHILD, Path::new("1"))]);
}

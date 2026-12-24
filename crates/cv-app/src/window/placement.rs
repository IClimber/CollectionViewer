//! Місце головного вікна на екрані.

use std::error::Error;

use gdk_x11::{X11Monitor, X11Surface};
use gtk::gdk;
use gtk::prelude::*;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{ClientMessageEvent, ConnectionExt, EventMask, Gravity};

use super::MainWindow;

impl MainWindow {
    /// Показує вікно посередині екрана, на якому вказівник.
    ///
    /// На X11 менеджер вікон Cinnamon сам ставить нове вікно на вільне місце біля інших, щоразу
    /// інше, тож програма просить його про середину. Решту вікон він сам ставить над головним.
    /// На Wayland місце вибирає лише система.
    pub fn present_in_center(&self) {
        self.present();
        if let Some(surface) = self.surface().and_downcast::<X11Surface>()
            && let Err(error) = self.center(&surface)
        {
            log::warn!("Failed to center the main window: {error}");
        }
    }

    fn center(&self, surface: &X11Surface) -> Result<(), Box<dyn Error>> {
        let display = surface.display();
        // Прохання йде іншим з'єднанням, а менеджер вікон має дістати його після самого вікна.
        display.sync();
        let (server, screen) = x11rb::connect(Some(&display.name()))?;
        let root = server.setup().roots[screen].root;

        let scale = surface.scale_factor();
        let pointer = server.query_pointer(root)?.reply()?;
        let (x, y) = (
            i32::from(pointer.root_x) / scale,
            i32::from(pointer.root_y) / scale,
        );
        let Some(monitor) = display
            .monitors()
            .iter::<gdk::Monitor>()
            .filter_map(Result::ok)
            .find(|monitor| monitor.geometry().contains_point(x, y))
            .and_downcast::<X11Monitor>()
        else {
            return Ok(());
        };

        // Після `present` це розмір, з яким вікно відкривається: GTK уже вмістив його в екран.
        let (width, height) = self.default_size();
        let area = monitor.workarea();
        // Вікно на весь екран менеджер вікон розгортає сам, але лише поки місця для нього не просили.
        if width >= area.width() && height >= area.height() {
            return Ok(());
        }
        let left = (area.x() + (area.width() - width) / 2) * scale;
        let top = (area.y() + (area.height() - height) / 2) * scale;

        // Рамку додає менеджер вікон: з `CENTER` посередині стоїть вікно разом із нею.
        let (has_x, has_y, from_application) = (1 << 8, 1 << 9, 1 << 12);
        let flags = u32::from(Gravity::CENTER) | has_x | has_y | from_application;
        let message = ClientMessageEvent::new(
            32,
            u32::try_from(surface.xid())?,
            server
                .intern_atom(false, b"_NET_MOVERESIZE_WINDOW")?
                .reply()?
                .atom,
            [flags, left.cast_unsigned(), top.cast_unsigned(), 0, 0],
        );
        let listeners = EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY;
        server
            .send_event(false, root, listeners, message)?
            .check()?;
        Ok(())
    }
}

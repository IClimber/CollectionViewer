//! Картинка вікна.

use std::path::Path;

use gtk::prelude::*;
use gtk::{gdk, graphene, gsk};

pub(crate) fn wait_for_frames(widget: &impl IsA<gtk::Widget>) {
    for _ in 0..4 {
        gtk::test_widget_wait_for_draw(widget);
    }
}

pub(crate) fn save(widget: &gtk::Widget, file: &Path) {
    let paintable = gtk::WidgetPaintable::new(Some(widget));
    let snapshot = gtk::Snapshot::new();
    paintable.snapshot(
        &snapshot,
        f64::from(widget.width()),
        f64::from(widget.height()),
    );
    add_popups(&snapshot, widget);
    let node = snapshot.to_node().unwrap();
    let renderer = gsk::CairoRenderer::new();
    renderer.realize(None::<&gdk::Surface>).unwrap();
    renderer
        .render_texture(node, None)
        .save_to_png(file)
        .unwrap();
    renderer.unrealize();
}

/// Меню й списки — окремі поверхні: у картинку вікна вони самі не потрапляють.
#[allow(clippy::cast_precision_loss)]
fn add_popups(snapshot: &gtk::Snapshot, widget: &gtk::Widget) {
    for child in std::iter::successors(widget.first_child(), gtk::Widget::next_sibling) {
        if let Some(popover) = child.downcast_ref::<gtk::Popover>()
            && let Some(surface) = popover.surface().and_downcast::<gdk::Popup>()
            && popover.is_mapped()
        {
            let place =
                graphene::Point::new(surface.position_x() as f32, surface.position_y() as f32);
            snapshot.save();
            snapshot.translate(&place);
            let (width, height) = (f64::from(surface.width()), f64::from(surface.height()));
            gtk::WidgetPaintable::new(Some(popover)).snapshot(snapshot, width, height);
            snapshot.restore();
        }
        add_popups(snapshot, &child);
    }
}

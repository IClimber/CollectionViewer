//! Сітка плиток за дизайном: усі притиснуто ліворуч, а не розтягнуто на ширину вікна.
//!
//! `GridView` ділить на колонки всю ширину, яку отримала, тож сама плитки розтягує.
//! `TileArea` стоїть між нею і `ScrolledWindow` і дає їй рівно стільки ширини, скільки
//! займають цілі плитки; прокрутка лишається справою самої сітки.

use gtk::glib;

use crate::tokens::{SIZE_TILE, SPACE_2, SPACE_3};

/// Відступи списку файлів ліворуч і праворуч.
const PADDING: i32 = 2 * SPACE_3;

/// Скільки цілих плиток стає в `width`.
fn columns(width: i32) -> i32 {
    ((width - PADDING + SPACE_2) / (SIZE_TILE + SPACE_2)).max(1)
}

/// Ширина, яку займають `columns` плиток.
fn width_of(columns: i32) -> i32 {
    PADDING + columns * (SIZE_TILE + SPACE_2) - SPACE_2
}

mod imp {
    use std::cell::OnceCell;
    use std::marker::PhantomData;

    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    use super::{columns, width_of};
    use crate::tokens::SIZE_TILE;

    /// Властивості прокрутки — це властивості самої сітки: своїх копій область не має.
    #[derive(Debug, Default, glib::Properties)]
    #[properties(wrapper_type = super::TileArea)]
    pub struct TileArea {
        /// Сама сітка.
        #[property(construct_only)]
        grid: OnceCell<gtk::GridView>,
        #[property(name = "hadjustment", override_interface = gtk::Scrollable, type = Option<gtk::Adjustment>,
            get = |area: &Self| area.grid().hadjustment(),
            set = |area: &Self, value: Option<gtk::Adjustment>| area.grid().set_hadjustment(value.as_ref()))]
        _hadjustment: PhantomData<Option<gtk::Adjustment>>,
        #[property(name = "vadjustment", override_interface = gtk::Scrollable, type = Option<gtk::Adjustment>,
            get = |area: &Self| area.grid().vadjustment(),
            set = |area: &Self, value: Option<gtk::Adjustment>| area.grid().set_vadjustment(value.as_ref()))]
        _vadjustment: PhantomData<Option<gtk::Adjustment>>,
        #[property(name = "hscroll-policy", override_interface = gtk::Scrollable, type = gtk::ScrollablePolicy,
            get = |area: &Self| area.grid().hscroll_policy(),
            set = |area: &Self, value: gtk::ScrollablePolicy| area.grid().set_hscroll_policy(value))]
        _hscroll_policy: PhantomData<gtk::ScrollablePolicy>,
        #[property(name = "vscroll-policy", override_interface = gtk::Scrollable, type = gtk::ScrollablePolicy,
            get = |area: &Self| area.grid().vscroll_policy(),
            set = |area: &Self, value: gtk::ScrollablePolicy| area.grid().set_vscroll_policy(value))]
        _vscroll_policy: PhantomData<gtk::ScrollablePolicy>,
    }

    impl TileArea {
        #[allow(clippy::expect_used)]
        fn grid(&self) -> &gtk::GridView {
            self.grid.get().expect("the constructor sets the grid")
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TileArea {
        const NAME: &'static str = "CvTileArea";
        type Type = super::TileArea;
        type ParentType = gtk::Widget;
        type Interfaces = (gtk::Scrollable,);
    }

    #[glib::derived_properties]
    impl ObjectImpl for TileArea {
        fn constructed(&self) {
            self.parent_constructed();
            self.grid().set_parent(&*self.obj());
        }

        fn dispose(&self) {
            self.grid().unparent();
        }
    }

    impl WidgetImpl for TileArea {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            // Найменше — одна плитка; далі скільки дадуть.
            match orientation {
                gtk::Orientation::Horizontal => (width_of(1), width_of(1), -1, -1),
                _ => (0, SIZE_TILE, -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let columns = columns(width);
            let grid = self.grid();
            // Кількість колонок вирішує область, а не сітка. Межа «з запасом» не годиться:
            // віджети `GridView` створює наперед на найбільшу дозволену кількість.
            grid.set_min_columns(columns.unsigned_abs());
            grid.set_max_columns(columns.unsigned_abs());
            grid.measure(gtk::Orientation::Horizontal, -1);
            grid.allocate(width_of(columns), height, baseline, None);
        }
    }

    impl ScrollableImpl for TileArea {}
}

glib::wrapper! {
    /// Область, що дає сітці ширину рівно під цілі плитки.
    pub struct TileArea(ObjectSubclass<imp::TileArea>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Scrollable;
}

impl TileArea {
    /// Обгортає сітку.
    #[must_use]
    pub fn new(grid: &gtk::GridView) -> Self {
        glib::Object::builder().property("grid", grid).build()
    }
}

#[cfg(test)]
mod tests {
    use super::{columns, width_of};

    #[test]
    fn as_many_whole_tiles_as_fit() {
        assert_eq!(columns(100), 1);
        assert_eq!(width_of(2), 12 + 216 + 8 + 216 + 12);
        assert_eq!(columns(width_of(2) - 1), 1);
        assert_eq!(columns(width_of(2)), 2);
        assert_eq!(columns(width_of(3)), 3);
    }
}

//! Сітка плиток за дизайном: усі притиснуто ліворуч, а не розтягнуто на ширину вікна.
//!
//! `GridView` ділить на колонки всю ширину, яку отримала, тож сама плитки розтягує.
//! `TileArea` стоїть між нею і `ScrolledWindow` і дає їй рівно стільки ширини, скільки
//! займають цілі плитки; прокрутка лишається справою самої сітки.

use cv_core::settings::IconSize;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use crate::tokens::{SPACE_2, SPACE_3};
use crate::widgets::picture::thumbnail_side;

/// Розміри сітки.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Tiles {
    /// Ширина плитки.
    pub(crate) size: i32,
    /// Відступи сітки ліворуч і праворуч разом.
    pub(crate) padding: i32,
}

impl Tiles {
    /// Плитки файлів такого розміру: мініатюра з відступами з обох боків.
    pub(crate) fn files(size: IconSize) -> Self {
        Self {
            size: thumbnail_side(size) + 2 * SPACE_2,
            padding: 2 * SPACE_3,
        }
    }

    /// Скільки цілих плиток стає в `width`.
    fn columns(self, width: i32) -> i32 {
        ((width - self.padding + SPACE_2) / (self.size + SPACE_2)).max(1)
    }

    /// Ширина, яку займають `columns` плиток.
    fn width_of(self, columns: i32) -> i32 {
        self.padding + columns * (self.size + SPACE_2) - SPACE_2
    }
}

mod imp {
    use std::cell::{Cell, OnceCell};
    use std::marker::PhantomData;

    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    use super::Tiles;

    /// Властивості прокрутки — це властивості самої сітки: своїх копій область не має.
    #[derive(Debug, Default, glib::Properties)]
    #[properties(wrapper_type = super::TileArea)]
    pub struct TileArea {
        /// Сама сітка.
        #[property(construct_only)]
        grid: OnceCell<gtk::GridView>,
        pub(super) tiles: Cell<Tiles>,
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
            let tiles = self.tiles.get();
            match orientation {
                gtk::Orientation::Horizontal => (tiles.width_of(1), tiles.width_of(1), -1, -1),
                _ => (0, tiles.size, -1, -1),
            }
        }

        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            let tiles = self.tiles.get();
            let columns = tiles.columns(width);
            let grid = self.grid();
            // Кількість колонок вирішує область, а не сітка. Межа «з запасом» не годиться:
            // віджети `GridView` створює наперед на найбільшу дозволену кількість.
            grid.set_min_columns(columns.unsigned_abs());
            grid.set_max_columns(columns.unsigned_abs());
            grid.measure(gtk::Orientation::Horizontal, -1);
            grid.allocate(tiles.width_of(columns), height, baseline, None);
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
    /// Обгортає сітку, у якої такі плитки.
    #[must_use]
    pub(crate) fn new(grid: &gtk::GridView, tiles: Tiles) -> Self {
        let area: Self = glib::Object::builder().property("grid", grid).build();
        area.set_tiles(tiles);
        area
    }

    /// Розкладає сітку під інші плитки.
    pub(crate) fn set_tiles(&self, tiles: Tiles) {
        self.imp().tiles.set(tiles);
        self.queue_resize();
    }
}

#[cfg(test)]
mod tests {
    use super::{IconSize, Tiles};

    #[test]
    fn as_many_whole_tiles_as_fit() {
        let tiles = Tiles::files(IconSize::Largest);
        assert_eq!(tiles.columns(100), 1);
        assert_eq!(tiles.width_of(2), 12 + 216 + 8 + 216 + 12);
        assert_eq!(tiles.columns(tiles.width_of(2) - 1), 1);
        assert_eq!(tiles.columns(tiles.width_of(2)), 2);
        assert_eq!(tiles.columns(tiles.width_of(3)), 3);

        let width = tiles.width_of(5);
        let columns = IconSize::ALL.map(|size| Tiles::files(size).columns(width));
        assert_eq!(columns, [11, 9, 7, 6, 5, 5]);
    }
}

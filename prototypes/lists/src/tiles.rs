//! Сітка плиток за дизайном: плитка 216, проміжок 8, усе притиснуто ліворуч.
//!
//! `GridView` ділить на колонки всю ширину, яку отримала, тож сама плитки розтягує.
//! `TileArea` стоїть між нею і `ScrolledWindow` і дає їй рівно стільки ширини, скільки
//! займають цілі плитки; прокрутка лишається справою самої сітки.

use std::sync::Once;

use gtk::glib;
use gtk::prelude::*;

/// Ширина й висота плитки з дизайну.
pub const TILE: i32 = 216;
/// Проміжок між плитками з дизайну.
pub const GAP: i32 = 8;

/// Скільки цілих плиток стає в `width`.
#[must_use]
pub fn columns(width: i32) -> i32 {
    ((width + GAP) / (TILE + GAP)).max(1)
}

mod imp {
    use std::cell::OnceCell;
    use std::marker::PhantomData;

    use super::{GAP, TILE, columns};
    use gtk::glib;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;

    /// Властивості прокрутки — це властивості самої сітки: своїх копій область не має.
    #[derive(Default, glib::Properties)]
    #[properties(wrapper_type = super::TileArea)]
    pub struct TileArea {
        #[property(get, construct_only)]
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
        fn grid(&self) -> &gtk::GridView {
            self.grid.get().expect("сітка задається при створенні")
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TileArea {
        const NAME: &'static str = "CvPrototypeTileArea";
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
                gtk::Orientation::Horizontal => (TILE, TILE, -1, -1),
                _ => (0, TILE, -1, -1),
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
            grid.allocate(columns * TILE + (columns - 1) * GAP, height, baseline, None);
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
        static STYLE: Once = Once::new();
        STYLE.call_once(|| add_style(&grid.display()));
        grid.add_css_class("tiles");

        glib::Object::builder().property("grid", grid).build()
    }
}

/// Без власних відступів теми: розмір плитки задає її вміст, проміжок — `border-spacing`.
fn add_style(display: &gtk::gdk::Display) {
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&format!(
        "gridview.tiles {{ padding: 0; border-spacing: {GAP}px; }} \
         gridview.tiles > child {{ padding: 0; margin: 0; border: none; }}"
    ));
    gtk::style_context_add_provider_for_display(
        display,
        &provider,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

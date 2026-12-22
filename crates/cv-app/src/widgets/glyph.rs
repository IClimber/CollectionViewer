//! Значок зі шрифту значків.

use gtk::glib;
use gtk::prelude::*;

/// Значки, якими користується програма. Назва каже, що значок означає, а не що намальовано.
pub mod icon {
    /// Прибрати, закрити, забути.
    pub const CLOSE: &str = "\u{f00d}";
    /// Пошук.
    pub const SEARCH: &str = "\u{f002}";
    /// Випадне меню, історія.
    pub const DROP_DOWN: &str = "\u{eab4}";
    /// Назад.
    pub const BACK: &str = "\u{f053}";
    /// Вперед.
    pub const FORWARD: &str = "\u{f054}";
    /// Прочитати теку ще раз.
    pub const RELOAD: &str = "\u{f01e}";
    /// Термінал.
    pub const TERMINAL: &str = "\u{ebc7}";
    /// Колекція.
    pub const COLLECTION: &str = "\u{eaf7}";
    /// Мініатюри.
    pub const THUMBNAILS: &str = "\u{f03e}";
    /// Дублікати.
    pub const DUPLICATES: &str = "\u{f02f9}";
    /// Люди.
    pub const PEOPLE: &str = "\u{f0c0}";
    /// Теги.
    pub const TAGS: &str = "\u{f02c}";
    /// Новий файл.
    pub const NEW_FILE: &str = "\u{ea7f}";
    /// Нова тека.
    pub const NEW_FOLDER: &str = "\u{ea80}";
    /// Вирізати.
    pub const CUT: &str = "\u{f0190}";
    /// Копіювати.
    pub const COPY: &str = "\u{f0c5}";
    /// Вставити.
    pub const PASTE: &str = "\u{f0192}";
    /// Перейменувати.
    pub const RENAME: &str = "\u{f0455}";
    /// У смітник.
    pub const TRASH: &str = "\u{f014}";
    /// Упорядковано за зростанням.
    pub const ASCENDING: &str = "\u{f176}";
    /// Упорядковано за спаданням.
    pub const DESCENDING: &str = "\u{f175}";
    /// Меню решти команд.
    pub const MORE: &str = "\u{f01d8}";
    /// Вигляд списком.
    pub const LIST_VIEW: &str = "\u{f0571}";
    /// Вигляд значками.
    pub const ICON_VIEW: &str = "\u{f0573}";
    /// Так.
    pub const ACCEPT: &str = "\u{f00c}";
    /// Обличчя на обкладинці людини.
    pub const COVER: &str = "\u{f005}";
    /// Тека.
    pub const FOLDER: &str = "\u{ea83}";
}

mod imp {
    use std::cell::{OnceCell, RefCell};

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{glib, graphene, pango};

    #[derive(Debug, Default, glib::Properties)]
    #[properties(wrapper_type = super::Glyph)]
    pub struct Glyph {
        /// Який значок показано.
        #[property(get, set = Self::set_text)]
        text: RefCell<String>,
        layout: OnceCell<pango::Layout>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Glyph {
        const NAME: &'static str = "CvGlyph";
        type Type = super::Glyph;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("glyph");
            // Що робить кнопка зі значком, каже підказка кнопки, а не код символу.
            class.set_accessible_role(gtk::AccessibleRole::Presentation);
        }
    }

    #[glib::derived_properties]
    impl ObjectImpl for Glyph {}

    impl Glyph {
        fn set_text(&self, text: String) {
            self.layout().set_text(&text);
            self.text.replace(text);
            self.obj().queue_resize();
        }

        fn layout(&self) -> &pango::Layout {
            self.layout
                .get_or_init(|| self.obj().create_pango_layout(None))
        }

        /// Розмір шрифту в пікселях.
        fn font_size(&self) -> f32 {
            let font = self.obj().pango_context().font_description();
            pixels(font.map_or(0, |font| font.size()))
        }

        /// Те, що справді намальовано, відносно початку рядка.
        fn ink(&self) -> graphene::Rect {
            let (ink, _) = self.layout().extents();
            graphene::Rect::new(
                pixels(ink.x()),
                pixels(ink.y()),
                pixels(ink.width()),
                pixels(ink.height()),
            )
        }
    }

    #[allow(clippy::cast_possible_truncation)] // Розміри значків — десятки пікселів.
    fn pixels(units: i32) -> f32 {
        pango::units_to_double(units) as f32
    }

    impl WidgetImpl for Glyph {
        #[allow(clippy::cast_possible_truncation)]
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let size = match orientation {
                gtk::Orientation::Horizontal => self.font_size().max(self.ink().width().ceil()),
                _ => self.font_size(),
            };
            (size as i32, size as i32, -1, -1)
        }

        #[allow(clippy::cast_precision_loss)]
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let ink = self.ink();
            // Цілі пікселі: інакше прямі краї значка розмиваються на два.
            let x = ((widget.width() as f32 - ink.width()) / 2.0 - ink.x()).round();
            let y = ((widget.height() as f32 - ink.height()) / 2.0 - ink.y()).round();
            snapshot.translate(&graphene::Point::new(x, y));
            snapshot.append_layout(self.layout(), &widget.color());
        }
    }
}

glib::wrapper! {
    /// Значок зі шрифту значків: квадрат зі стороною в розмір шрифту, а в ньому посередині — те,
    /// що намальовано.
    ///
    /// Значки цього шрифту ширші за свою клітинку й починаються від її лівого краю, тож звичайний
    /// напис зсував би їх праворуч.
    pub struct Glyph(ObjectSubclass<imp::Glyph>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Glyph {
    /// Значок `text` (один із [`icon`]).
    #[must_use]
    pub fn new(text: &str) -> Self {
        glib::Object::builder()
            .property("text", text)
            .property("valign", gtk::Align::Center)
            .build()
    }

    /// Малий значок: у полях, чипах і рядку стану.
    #[must_use]
    pub fn small(text: &str) -> Self {
        let glyph = Self::new(text);
        glyph.add_css_class("sm");
        glyph
    }
}

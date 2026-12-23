//! Мініатюра чи значок файла, позначка посилання й аватар.

use cv_core::settings::IconSize;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk};

use crate::tokens::{
    RADIUS_SM, SIZE_ICON, SIZE_THUMB_LG, SIZE_THUMB_MD, SIZE_THUMB_SM, SIZE_THUMB_XL,
    SIZE_THUMB_XS, SIZE_THUMB_XXL,
};

/// Сторона місця під мініатюру на плитці такого розміру.
pub(crate) fn thumbnail_side(size: IconSize) -> i32 {
    match size {
        IconSize::ExtraSmall => SIZE_THUMB_XS,
        IconSize::Small => SIZE_THUMB_SM,
        IconSize::Medium => SIZE_THUMB_MD,
        IconSize::Large => SIZE_THUMB_LG,
        IconSize::ExtraLarge => SIZE_THUMB_XL,
        IconSize::Largest => SIZE_THUMB_XXL,
    }
}

/// Малює `paintable` у прямокутнику `place`.
///
/// Зменшена текстура бере трилінійний фільтр: лінійний на великому зменшенні дає драбинку. Решті
/// він зайвий: рівні зменшення забирали б пам'ять відеокарти для кожної мініатюри.
pub(crate) fn draw(snapshot: &gtk::Snapshot, paintable: &gdk::Paintable, place: &graphene::Rect) {
    if let Some(texture) = paintable.downcast_ref::<gdk::Texture>() {
        #[allow(clippy::cast_precision_loss)]
        let is_shrunk =
            texture.width() as f32 > place.width() || texture.height() as f32 > place.height();
        let filter = if is_shrunk {
            gsk::ScalingFilter::Trilinear
        } else {
            gsk::ScalingFilter::Linear
        };
        snapshot.append_scaled_texture(texture, filter, place);
        return;
    }
    snapshot.save();
    snapshot.translate(&place.top_left());
    paintable.snapshot(
        snapshot,
        f64::from(place.width()),
        f64::from(place.height()),
    );
    snapshot.restore();
}

/// Те саме із заокругленими кутами.
#[allow(clippy::cast_precision_loss)]
pub(crate) fn draw_rounded(
    snapshot: &gtk::Snapshot,
    paintable: &gdk::Paintable,
    place: &graphene::Rect,
) {
    snapshot.push_rounded_clip(&gsk::RoundedRect::from_rect(*place, RADIUS_SM as f32));
    draw(snapshot, paintable, place);
    snapshot.pop();
}

/// Найбільший прямокутник із пропорціями `paintable`, який стає в `width`×`height`, посередині.
/// `None`, якщо пропорції невідомі.
#[allow(clippy::cast_possible_truncation)]
pub(crate) fn fit(
    paintable: &gdk::Paintable,
    width: f32,
    height: f32,
    enlarge: bool,
) -> Option<graphene::Rect> {
    let (own_width, own_height) = (paintable.intrinsic_width(), paintable.intrinsic_height());
    let (own_width, own_height) = (f64::from(own_width) as f32, f64::from(own_height) as f32);
    if own_width <= 0.0 || own_height <= 0.0 {
        return None;
    }
    let mut scale = (width / own_width).min(height / own_height);
    if !enlarge {
        scale = scale.min(1.0);
    }
    let (fitted_width, fitted_height) = (own_width * scale, own_height * scale);
    Some(graphene::Rect::new(
        ((width - fitted_width) / 2.0).round(),
        ((height - fitted_height) / 2.0).round(),
        fitted_width,
        fitted_height,
    ))
}

mod imp {
    use std::cell::{Cell, OnceCell, RefCell};

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{gdk, glib, graphene, gsk};

    use super::{IconSize, draw, draw_rounded, fit, thumbnail_side};
    use crate::tokens::{
        BORDER_2, SIZE_CONTROL, SIZE_CONTROL_SM, SPACE_1, SPACE_2, SPACE_3, SPACE_4,
    };

    /// Стрілка посилання на полі 16×16 (`LinkEmblem` у дизайн-системі).
    const LINK_ARROW: &str = "M 2,13 C 2,7 5,5 9,5 L 9,2 L 14,7 L 9,12 L 9,9 C 6,9 4,10 2,13 Z";
    const LINK_ARROW_FIELD: f32 = 16.0;

    thread_local! {
        static ARROW: Option<gsk::Path> = gsk::Path::parse(LINK_ARROW).ok();
    }

    #[derive(Debug, Default)]
    pub struct Emblem {
        /// Частка позначки, яку займає стрілка.
        arrow_part: Cell<f32>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Emblem {
        const NAME: &'static str = "CvLinkEmblem";
        type Type = super::Emblem;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("emblem");
        }
    }

    impl ObjectImpl for Emblem {}

    impl WidgetImpl for Emblem {
        #[allow(clippy::cast_precision_loss)]
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let (width, height) = (widget.width() as f32, widget.height() as f32);
            let part = self.arrow_part.get();
            let scale = width * part / LINK_ARROW_FIELD;
            let margin = (1.0 - part) / 2.0;
            snapshot.translate(&graphene::Point::new(width * margin, height * margin));
            snapshot.scale(scale, scale);
            ARROW.with(|arrow| {
                if let Some(arrow) = arrow {
                    snapshot.append_fill(arrow, gsk::FillRule::Winding, &widget.color());
                }
            });
        }
    }

    /// Що показує [`super::Picture`].
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) enum Kind {
        /// Мініатюра на плитці: із заокругленими кутами, меншої за своє місце не розтягує.
        Thumbnail(IconSize),
        /// Значок чи обличчя з такою стороною: займає все своє місце.
        Icon(i32),
    }

    impl Default for Kind {
        fn default() -> Self {
            Self::Icon(0)
        }
    }

    impl Kind {
        /// Сторона місця під зображення.
        pub(super) fn side(self) -> i32 {
            match self {
                Self::Thumbnail(size) => thumbnail_side(size),
                Self::Icon(side) => side,
            }
        }
    }

    /// Сторона позначки посилання на плитці й відступ від кута зображення.
    fn emblem_on_tile(size: IconSize) -> (i32, i32) {
        match size {
            IconSize::Largest | IconSize::ExtraLarge | IconSize::Large => (SIZE_CONTROL, SPACE_2),
            IconSize::Medium | IconSize::Small => (SIZE_CONTROL_SM, SPACE_1),
            IconSize::ExtraSmall => (SPACE_4, BORDER_2),
        }
    }

    #[derive(Debug, Default)]
    pub struct Picture {
        pub(super) kind: Cell<Kind>,
        pub(super) paintable: RefCell<Option<gdk::Paintable>>,
        /// З'являється з першим посиланням, а далі лише ховається: елементи списку переходять від
        /// файла до файла, і новий віджет щоразу тягнув би за собою розкладку.
        pub(super) emblem: OnceCell<super::Emblem>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Picture {
        const NAME: &'static str = "CvPicture";
        type Type = super::Picture;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("picture");
            class.set_accessible_role(gtk::AccessibleRole::Presentation);
        }
    }

    impl ObjectImpl for Picture {
        fn dispose(&self) {
            if let Some(emblem) = self.emblem.get() {
                emblem.unparent();
            }
        }
    }

    impl Picture {
        fn is_thumbnail(&self) -> bool {
            matches!(self.kind.get(), Kind::Thumbnail(_))
        }

        #[allow(clippy::cast_precision_loss)]
        fn place(&self) -> Option<graphene::Rect> {
            let widget = self.obj();
            let paintable = self.paintable.borrow();
            fit(
                paintable.as_ref()?,
                widget.width() as f32,
                widget.height() as f32,
                !self.is_thumbnail(),
            )
        }
    }

    impl WidgetImpl for Picture {
        fn measure(&self, _: gtk::Orientation, _: i32) -> (i32, i32, i32, i32) {
            let side = self.kind.get().side();
            (side, side, -1, -1)
        }

        #[allow(clippy::cast_precision_loss)]
        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let Some(emblem) = self.emblem.get() else {
                return;
            };
            // На плитці — у куті самого зображення, у рядку — у куті місця під значок.
            let whole = graphene::Rect::new(0.0, 0.0, width as f32, height as f32);
            let ((size, inside), arrow_part, corner) = match self.kind.get() {
                Kind::Thumbnail(tile) => (emblem_on_tile(tile), 0.8, self.place().unwrap_or(whole)),
                Kind::Icon(_) => ((SPACE_3, -BORDER_2), 0.7, whole),
            };
            emblem.imp().arrow_part.set(arrow_part);
            let shift = -(inside + size) as f32;
            let corner = corner.bottom_right();
            let position = graphene::Point::new(corner.x() + shift, corner.y() + shift);
            emblem.measure(gtk::Orientation::Horizontal, -1);
            emblem.allocate(
                size,
                size,
                -1,
                Some(gsk::Transform::new().translate(&position)),
            );
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let Some(place) = self.place() else {
                return;
            };
            if let Some(paintable) = &*self.paintable.borrow() {
                if self.is_thumbnail() {
                    draw_rounded(snapshot, paintable, &place);
                } else {
                    draw(snapshot, paintable, &place);
                }
            }
            if let Some(emblem) = self.emblem.get() {
                self.obj().snapshot_child(emblem, snapshot);
            }
        }
    }
}

glib::wrapper! {
    /// Позначка символічного посилання.
    pub struct Emblem(ObjectSubclass<imp::Emblem>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

glib::wrapper! {
    /// Мініатюра, значок чи обличчя у квадраті; пропорції зберігаються.
    pub struct Picture(ObjectSubclass<imp::Picture>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Picture {
    /// Порожнє місце під мініатюру на плитці такого розміру.
    #[must_use]
    pub fn thumbnail(size: IconSize) -> Self {
        Self::of(imp::Kind::Thumbnail(size))
    }

    /// Робить із місця місце під мініатюру на плитці такого розміру.
    pub(crate) fn set_thumbnail_size(&self, size: IconSize) {
        let kind = imp::Kind::Thumbnail(size);
        if self.imp().kind.replace(kind) != kind {
            self.queue_resize();
        }
    }

    /// Порожнє місце під значок у рядку.
    #[must_use]
    pub fn icon() -> Self {
        Self::new(SIZE_ICON)
    }

    /// Порожнє місце під зображення з такою стороною.
    pub(crate) fn new(side: i32) -> Self {
        Self::of(imp::Kind::Icon(side))
    }

    fn of(kind: imp::Kind) -> Self {
        let picture: Self = glib::Object::builder()
            .property("halign", gtk::Align::Center)
            .property("valign", gtk::Align::Center)
            .build();
        picture.imp().kind.set(kind);
        picture
    }

    /// Обличчя в колі діаметром `size`.
    #[must_use]
    pub fn avatar(size: i32) -> Self {
        let avatar = Self::new(size);
        avatar.add_css_class("avatar");
        avatar.set_overflow(gtk::Overflow::Hidden);
        avatar
    }

    /// Сторона місця під зображення.
    #[must_use]
    pub fn side(&self) -> i32 {
        self.imp().kind.get().side()
    }

    /// Зображення, яке показано.
    #[must_use]
    pub fn paintable(&self) -> Option<gdk::Paintable> {
        self.imp().paintable.borrow().clone()
    }

    /// Показує інше зображення; `None` — жодного.
    pub fn set_paintable(&self, paintable: Option<gdk::Paintable>) {
        self.imp().paintable.replace(paintable);
        if self.imp().emblem.get().is_some() {
            self.queue_allocate();
        }
        self.queue_draw();
    }

    /// Ставить чи знімає позначку посилання.
    pub fn set_link(&self, is_link: bool) {
        let imp = self.imp();
        if is_link || imp.emblem.get().is_some() {
            let emblem = imp.emblem.get_or_init(|| {
                let emblem: Emblem = glib::Object::new();
                emblem.set_parent(self);
                emblem
            });
            emblem.set_child_visible(is_link);
        }
    }
}

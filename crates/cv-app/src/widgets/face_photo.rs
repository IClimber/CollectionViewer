//! Фото з рамкою на кожному обличчі (`FaceBox` у дизайн-системі).

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene};

use super::{Picture, show_text};
use crate::tokens::SIZE_AVATAR_SM;

/// Скільки облич можна вибрати.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selecting {
    /// Рівно одне: повторний клік вибору не знімає.
    One,
    /// Скільки завгодно.
    Many,
}

mod imp {
    use std::cell::RefCell;
    use std::sync::OnceLock;

    use gtk::glib::subclass::Signal;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{gdk, glib, graphene, gsk};

    use crate::widgets::picture::{draw_rounded, fit};

    #[derive(Debug, Default)]
    pub struct FacePhoto {
        pub(super) photo: RefCell<Option<gdk::Paintable>>,
        /// Рамка й місце її обличчя в частках від ширини й висоти фото.
        pub(super) faces: RefCell<Vec<(gtk::ToggleButton, graphene::Rect)>>,
        pub(super) message: gtk::Label,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for FacePhoto {
        const NAME: &'static str = "CvFacePhoto";
        type Type = super::FacePhoto;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("face-photo");
        }
    }

    impl ObjectImpl for FacePhoto {
        fn constructed(&self) {
            self.parent_constructed();
            let message = &self.message;
            message.set_css_classes(&["text-small", "muted", "pad-4"]);
            message.set_wrap(true);
            message.set_justify(gtk::Justification::Center);
            message.set_visible(false);
            message.set_parent(&*self.obj());
            // На самій рамці другого кліку поспіль не буває: перший забирає собі кнопка.
            let click = gtk::GestureClick::builder()
                .propagation_phase(gtk::PropagationPhase::Capture)
                .build();
            click.connect_pressed(glib::clone!(
                #[weak(rename_to = photo)]
                self,
                move |_, presses, x, y| {
                    if presses == 2
                        && let Some(face) = photo.face_at(x, y)
                    {
                        photo.obj().emit_by_name::<()>("face-activated", &[&face]);
                    }
                }
            ));
            self.obj().add_controller(click);
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    Signal::builder("face-toggled")
                        .param_types([u32::static_type(), bool::static_type()])
                        .build(),
                    Signal::builder("face-activated")
                        .param_types([u32::static_type()])
                        .build(),
                ]
            })
        }

        fn dispose(&self) {
            for (button, _) in self.faces.take() {
                button.unparent();
            }
            self.message.unparent();
        }
    }

    impl FacePhoto {
        /// Номер обличчя, у рамку якого влучили.
        fn face_at(&self, x: f64, y: f64) -> Option<u32> {
            let hit = self.obj().pick(x, y, gtk::PickFlags::DEFAULT)?;
            let faces = self.faces.borrow();
            let mut faces = (0_u32..).zip(&*faces);
            faces
                .find(|(_, (button, _))| *button == hit || hit.is_ancestor(button))
                .map(|(index, _)| index)
        }

        /// Де фото лежить зараз.
        #[allow(clippy::cast_precision_loss)]
        fn place(&self) -> Option<graphene::Rect> {
            let (width, height) = (self.obj().width(), self.obj().height());
            fit(
                self.photo.borrow().as_ref()?,
                width as f32,
                height as f32,
                true,
            )
        }
    }

    impl WidgetImpl for FacePhoto {
        /// Фото займає, скільки дадуть: просить воно лише місце під напис.
        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            let (min, natural, _, _) = self.message.measure(orientation, for_size);
            (min, natural, -1, -1)
        }

        #[allow(clippy::cast_possible_truncation)]
        fn size_allocate(&self, width: i32, height: i32, baseline: i32) {
            self.message.allocate(width, height, baseline, None);

            let place = self.place();

            for (button, face) in &*self.faces.borrow() {
                button.set_child_visible(place.is_some());
                let Some(place) = place else {
                    continue;
                };
                let position = graphene::Point::new(
                    (place.x() + face.x() * place.width()).round(),
                    (place.y() + face.y() * place.height()).round(),
                );
                let (min_width, ..) = button.measure(gtk::Orientation::Horizontal, -1);
                let (min_height, ..) = button.measure(gtk::Orientation::Vertical, -1);
                button.allocate(
                    ((face.width() * place.width()).round() as i32).max(min_width),
                    ((face.height() * place.height()).round() as i32).max(min_height),
                    -1,
                    Some(gsk::Transform::new().translate(&position)),
                );
            }
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            if let (Some(photo), Some(place)) = (&*self.photo.borrow(), self.place()) {
                draw_rounded(snapshot, photo, &place);
            }
            self.parent_snapshot(snapshot);
        }
    }
}

glib::wrapper! {
    /// Фото, вписане без спотворень, і рамки облич на ньому. Без фото видно лише напис.
    ///
    /// Сигнали: `face-toggled(номер, вибрано)` і `face-activated(номер)` — по рамці двічі
    /// клацнули.
    pub struct FacePhoto(ObjectSubclass<imp::FacePhoto>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for FacePhoto {
    fn default() -> Self {
        glib::Object::new()
    }
}

impl FacePhoto {
    /// Показує інше фото; `None` — жодного.
    pub fn set_photo(&self, photo: Option<gdk::Paintable>) {
        self.imp().photo.replace(photo);
        self.queue_allocate();
        self.queue_draw();
    }

    /// Напис посередині: куди покласти фото чи чому його нема; порожній не показується.
    pub fn set_message(&self, text: &str) {
        show_text(&self.imp().message, text);
    }

    /// Ставить рамки на обличчя: `faces` — їхні місця в частках від ширини й висоти фото.
    pub fn set_faces(&self, faces: &[graphene::Rect], selecting: Selecting) {
        let old = self.imp().faces.take();
        for (button, _) in old {
            button.unparent();
        }

        let mut new: Vec<(gtk::ToggleButton, graphene::Rect)> = Vec::with_capacity(faces.len());
        for (index, face) in (0_u32..).zip(faces) {
            // Фокус рамка не бере: Enter після кліку по обличчю діє на вікно.
            let button = gtk::ToggleButton::builder()
                .css_classes(["face-box"])
                .focusable(false)
                .build();
            if selecting == Selecting::One
                && let Some((first, _)) = new.first()
            {
                button.set_group(Some(first));
            }
            button.connect_toggled(glib::clone!(
                #[weak(rename_to = photo)]
                self,
                move |button| {
                    photo.emit_by_name::<()>("face-toggled", &[&index, &button.is_active()]);
                }
            ));
            button.set_parent(self);
            new.push((button, *face));
        }
        self.imp().faces.replace(new);
        self.queue_allocate();
    }

    /// Рамки в порядку облич.
    #[must_use]
    pub fn boxes(&self) -> Vec<gtk::ToggleButton> {
        let faces = self.imp().faces.borrow();
        faces.iter().map(|(button, _)| button.clone()).collect()
    }
}

/// Обличчя-перемикач під фото.
#[must_use]
pub fn face_avatar(face: Option<gdk::Paintable>) -> gtk::ToggleButton {
    let avatar = Picture::avatar(SIZE_AVATAR_SM);
    avatar.set_paintable(face);
    gtk::ToggleButton::builder()
        .child(&avatar)
        .focusable(false)
        .halign(gtk::Align::Center)
        .valign(gtk::Align::Center)
        .css_classes(["face-avatar"])
        .build()
}

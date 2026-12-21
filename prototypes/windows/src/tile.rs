//! Плитка: мініатюра й назва. Мініатюра вантажиться, лише доки плитка прив'язана до файла.

use std::path::Path;

use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib};
use lists::tiles::TILE;

use crate::loader::Loader;

mod imp {
    use std::cell::{Cell, RefCell};

    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{gdk, glib, graphene};

    /// Мініатюра. Не `gtk::Picture`: та з кожним новим зображенням просить нову розкладку
    /// всього вікна, а розмір плитки сталий, тож досить перемалювати.
    #[derive(Default)]
    pub struct Thumbnail {
        pub texture: RefCell<Option<gdk::Texture>>,
        /// Завантаження скінчилося, навіть якщо файл не прочитався.
        pub settled: Cell<bool>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Thumbnail {
        const NAME: &'static str = "CvPrototypeThumbnail";
        type Type = super::Thumbnail;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for Thumbnail {}

    impl WidgetImpl for Thumbnail {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let texture = self.texture.borrow();
            let Some(texture) = texture.as_ref() else {
                return;
            };
            let (width, height) = (self.obj().width() as f32, self.obj().height() as f32);
            let (natural_width, natural_height) = (texture.width() as f32, texture.height() as f32);
            let scale = (width / natural_width).min(height / natural_height);
            let (drawn_width, drawn_height) = (natural_width * scale, natural_height * scale);
            let place = graphene::Rect::new(
                (width - drawn_width) / 2.0,
                (height - drawn_height) / 2.0,
                drawn_width,
                drawn_height,
            );
            snapshot.append_texture(texture, &place);
        }
    }

    #[derive(Default)]
    pub struct Tile {
        pub thumbnail: super::Thumbnail,
        pub name: gtk::Inscription,
        pub loading: RefCell<Option<glib::JoinHandle<()>>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Tile {
        const NAME: &'static str = "CvPrototypeTile";
        type Type = super::Tile;
        type ParentType = gtk::Box;
    }

    impl ObjectImpl for Tile {}
    impl WidgetImpl for Tile {}
    impl BoxImpl for Tile {}
}

glib::wrapper! {
    pub struct Thumbnail(ObjectSubclass<imp::Thumbnail>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for Thumbnail {
    fn default() -> Self {
        glib::Object::builder().property("vexpand", true).build()
    }
}

impl Thumbnail {
    /// Завантаження скінчилося; `None` — файл не прочитався.
    fn finish(&self, texture: Option<gdk::Texture>) {
        self.imp().settled.set(true);
        self.imp().texture.replace(texture);
        self.queue_draw();
    }

    fn clear(&self) {
        self.imp().settled.set(false);
        self.imp().texture.replace(None);
        self.queue_draw();
    }
}

glib::wrapper! {
    pub struct Tile(ObjectSubclass<imp::Tile>)
        @extends gtk::Box, gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget, gtk::Orientable;
}

impl Tile {
    pub fn new() -> Self {
        let tile: Self = glib::Object::builder()
            .property("orientation", gtk::Orientation::Vertical)
            .build();
        let parts = tile.imp();
        tile.set_size_request(TILE, TILE);
        tile.set_overflow(gtk::Overflow::Hidden);
        parts
            .name
            .set_text_overflow(gtk::InscriptionOverflow::EllipsizeEnd);
        parts.name.set_xalign(0.5);
        tile.append(&parts.thumbnail);
        tile.append(&parts.name);
        tile
    }

    pub fn bind(&self, loader: &Loader, position: u32, path: &Path) {
        let parts = self.imp();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        parts.name.set_text(Some(&name));

        let texture = loader.load(position, path.to_owned());
        let thumbnail = parts.thumbnail.clone();
        let loading = glib::spawn_future_local(async move {
            thumbnail.finish(texture.await.ok());
        });
        parts.loading.replace(Some(loading));
    }

    pub fn unbind(&self) {
        let parts = self.imp();
        if let Some(loading) = parts.loading.take() {
            loading.abort();
        }
        parts.thumbnail.clear();
    }

    /// Чи завантаження скінчилося, навіть якщо файл не прочитався.
    pub fn is_settled(&self) -> bool {
        self.imp().thumbnail.imp().settled.get()
    }

    /// Чи вже видно мініатюру.
    pub fn is_loaded(&self) -> bool {
        self.imp().thumbnail.imp().texture.borrow().is_some()
    }
}

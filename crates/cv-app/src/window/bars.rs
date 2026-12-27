//! Поля й кнопки панелей і сам список: що роблять Enter, Escape та клацання.

use cv_core::path;
use gtk::glib;
use gtk::prelude::*;
use gtk::subclass::prelude::*;

use super::MainWindow;
use crate::widgets::SearchChip;

impl MainWindow {
    pub(super) fn connect_bars(&self) {
        self.connect_menus();
        self.connect_new_name();
        let layout = self.layout();

        layout.path.field().input().connect_activate(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |typed| {
                let typed = typed.text();
                window.spawn(async move |window| window.go_to_typed(&typed).await);
            }
        ));
        layout.path.connect_open_folder(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, folder| {
                let folder = folder.to_owned();
                window.spawn(async move |window| {
                    window.climb(&window.directory(), &folder).await;
                    window.layout().files.grab_focus();
                });
            }
        ));
        layout.path.connect_done(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| {
                window.layout().files.grab_focus();
            }
        ));
        // Недописаний шлях не лишається: на його місці знову теки.
        self.connect_leave(&layout.path, |window| window.layout().path.stop_editing());

        let search = layout.search.input();
        search.connect_activate(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |search| {
                let text = search.text();
                if !text.trim().is_empty() {
                    window.search_name(text.trim());
                }
            }
        ));
        self.connect_escape(search, Self::escape);

        layout.chip.connect_closure(
            "show-results",
            false,
            glib::closure_local!(
                #[weak(rename_to = window)]
                self,
                move |_: SearchChip| window.show_search()
            ),
        );
        layout.chip.connect_closure(
            "forget",
            false,
            glib::closure_local!(
                #[weak(rename_to = window)]
                self,
                move |_: SearchChip| {
                    window.forget_search();
                    window.layout().files.grab_focus();
                }
            ),
        );
    }

    /// Іде за набраним шляхом. Якщо тека не відкрилася, шлях лишається в полі, щоб його виправити.
    async fn go_to_typed(&self, typed: &str) {
        let typed = typed.trim();
        let directory = path::normalize(typed, &self.directory());
        if typed.is_empty() || self.open_directory(&directory).await {
            self.layout().files.grab_focus();
        }
    }

    pub(super) fn connect_files(&self) {
        let files = &self.layout().files;
        files.set_model(&self.imp().folder);
        files.connect_open_entry(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_| window.spawn(async |window| window.open_selected().await)
        ));
        files.connect_show_menu(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, place| window.show_files_menu(place)
        ));
        files.connect_zoom(glib::clone!(
            #[weak(rename_to = window)]
            self,
            move |_, is_in| window.zoom(is_in)
        ));
    }

    /// Робить плитки на один розмір більшими чи меншими.
    fn zoom(&self, is_in: bool) {
        let current = self.settings().icon_size;
        let size = if is_in {
            current.larger()
        } else {
            current.smaller()
        };
        if size != current {
            self.change_settings(|settings| settings.icon_size = size);
            self.layout().files.set_icon_size(size);
        }
    }
}

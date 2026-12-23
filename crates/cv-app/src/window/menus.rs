//! Меню: порядок, решта команд, контекстні меню файлів і теки, історія переходів.

use cv_core::settings::SortBy;
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, gio, glib, pango};

use super::MainWindow;
use super::commands::menu_item;
use super::navigation::Direction;
use crate::files::search::UNNAMED;
use crate::widgets::{Glyph, hide_hints_behind, icon, line, stack};

/// Меню з груп команд, поділених лініями.
fn menu(groups: &[&[&str]]) -> gio::Menu {
    let menu = gio::Menu::new();
    for group in groups {
        let section = gio::Menu::new();
        for command in *group {
            section.append_item(&menu_item(command));
        }
        menu.append_section(None, &section);
    }
    menu
}

impl MainWindow {
    pub(super) fn connect_menus(&self) {
        let layout = self.layout();
        layout.more.set_menu_model(Some(&menu(&[
            &["undo", "redo"],
            &["select-all", "select-none", "invert-selection"],
            &["show-special-folders", "show-hidden-files"],
            &["settings"],
        ])));
        layout.more_scans().connect_clicked(show_scans);
        for (button, direction) in [
            (&layout.back_history, Direction::Back),
            (&layout.forward_history, Direction::Forward),
        ] {
            button.connect_clicked(glib::clone!(
                #[weak(rename_to = window)]
                self,
                move |button| window.show_history(button, direction)
            ));
            // Права кнопка на самій стрілці переходу — те саме.
            if let Some(split) = button.parent() {
                let click = gtk::GestureClick::builder()
                    .button(gdk::BUTTON_SECONDARY)
                    .build();
                click.connect_pressed(glib::clone!(
                    #[weak(rename_to = window)]
                    self,
                    #[weak]
                    button,
                    move |_, _, _, _| {
                        if button.is_sensitive() {
                            window.show_history(&button, direction);
                        }
                    }
                ));
                split.add_controller(click);
            }
        }
    }

    /// Меню порядку: біля чинного стоїть стрілка.
    pub(super) fn show_sort_menu(&self) {
        let menu = gio::Menu::new();
        let settings = self.settings();
        for by in SortBy::ALL {
            let name = by.name();
            let arrow = match (settings.sorting_mode == by, settings.sort_reversed) {
                (false, _) => "",
                (true, false) => " ↑",
                (true, true) => " ↓",
            };
            menu.append_item(&gio::MenuItem::new(
                Some(&format!("{name}{arrow}")),
                Some(&format!("win.sort::{name}")),
            ));
        }
        self.layout().sort.set_menu_model(Some(&menu));
    }

    /// Контекстне меню виділеного, а без нього — теки.
    pub(super) fn show_files_menu(&self, place: &gdk::Rectangle) {
        // Звичайне оновлення відкладено, а меню показує, що доступно, вже зараз.
        self.update_commands();
        let menu = if self.shown_files().selected_count() > 0 {
            let menu = menu(&[
                &["open", "open-in-editor", "add-to-quick-access"],
                &["archive", "extract"],
                &["copy-path", "cut", "copy", "create-shortcut"],
                &["trash", "delete", "rename"],
            ]);
            menu.append_section(None, &self.collection_section());
            let last = gio::Menu::new();
            last.append_item(&menu_item("properties"));
            menu.append_section(None, &last);
            menu
        } else {
            let paste = menu_item("paste");
            paste.set_label(Some("Paste here"));
            let menu = menu(&[&["add-to-quick-access"], &["copy-path"]]);
            let section = gio::Menu::new();
            section.append_item(&paste);
            section.append_item(&menu_item("paste-as-link"));
            menu.append_section(None, &section);
            menu
        };
        popup(&menu, &self.layout().files, Some(place));
    }

    /// Що можна зробити з виділеним у колекції.
    fn collection_section(&self) -> gio::Menu {
        let section = gio::Menu::new();
        for command in [
            "edit-tags",
            "find-similar",
            "people-in-photo",
            "assign-person",
        ] {
            section.append_item(&menu_item(command));
        }
        let results = self.results_on_screen();
        if let Some(person) = results.as_ref().and_then(|results| results.person()) {
            let remove = menu_item("remove-from-person");
            let name = person.name.as_deref().unwrap_or(UNNAMED);
            let label = format!("Remove from “{}”", plain(name));
            remove.set_label(Some(&label));
            section.append_item(&remove);
        }
        section
    }

    fn show_history(&self, button: &gtk::Button, direction: Direction) {
        let list = gtk::ListBox::new();
        {
            let history = self.imp().history.borrow();
            let places: Vec<_> = match direction {
                Direction::Back => history.back().collect(),
                Direction::Forward => history.forward().collect(),
            };
            for place in places {
                let row = stack(gtk::Orientation::Horizontal, &["gap-2"]);
                row.append(&Glyph::small(icon::FOLDER));
                let text = line(place, pango::EllipsizeMode::Start, &[]);
                text.set_max_width_chars(HISTORY_WIDTH_CHARS);
                row.append(&text);
                list.append(&row);
            }
        }
        let popover = gtk::Popover::builder().child(&list).build();
        popover.set_has_arrow(false);
        popover.set_halign(gtk::Align::Start);
        list.connect_row_activated(glib::clone!(
            #[weak(rename_to = window)]
            self,
            #[weak]
            popover,
            move |_, row| {
                popover.popdown();
                let steps = usize::try_from(row.index()).unwrap_or(0) + 1;
                window.spawn(async move |window| {
                    window.travel(direction.offset(steps)).await;
                });
            }
        ));
        show_popover(&popover, button.upcast_ref());
    }

    /// Додає виділене (або саму теку) у Quick Access.
    pub(super) fn add_to_quick_access(&self) {
        self.pin(&[self.main_path()]);
    }
}

/// Напис пункту з іменем чи назвою: підкреслення в них — це літера, а не позначка клавіші.
pub(super) fn plain(text: &str) -> String {
    text.replace('_', "__")
}

/// Показує меню біля віджета чи місця в ньому; довгі вкладені меню прокручуються. Закрите меню
/// зникає. Сама прокрутка (`ScrolledWindow`) за `parent` не годиться: стрілки вона віддала б своєму
/// вмісту, а не меню.
pub(super) fn popup(
    menu: &gio::Menu,
    parent: &impl IsA<gtk::Widget>,
    place: Option<&gdk::Rectangle>,
) -> gtk::PopoverMenu {
    // Вкладене меню відкривається поруч, а не замість основного.
    let popover = gtk::PopoverMenu::from_model_full(menu, gtk::PopoverMenuFlags::NESTED);
    popover.set_has_arrow(false);
    popover.set_halign(gtk::Align::Start);
    popover.set_pointing_to(place);
    limit_submenus(popover.upcast_ref(), false);
    close_on_press_outside(&popover);
    show_popover(popover.upcast_ref(), parent.upcast_ref());
    popover
}

/// Закриває меню натисканням поза ним. GTK робить це й сам, але лише доки не відкривалося вкладене
/// меню: закриваючись, воно забирає з собою й захоплення миші основного. Ввід вікна меню тримає й
/// далі, тож натискання у вікні доходять до меню, а не до вікна.
fn close_on_press_outside(menu: &gtk::PopoverMenu) {
    let presses = gtk::EventControllerLegacy::new();
    presses.set_propagation_phase(gtk::PropagationPhase::Capture);
    presses.connect_event(glib::clone!(
        #[weak]
        menu,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |_, event| {
            let is_press = matches!(
                event.event_type(),
                gdk::EventType::ButtonPress | gdk::EventType::TouchBegin
            );
            if !is_press || event.surface() == menu.surface() {
                return glib::Propagation::Proceed;
            }
            menu.popdown();
            glib::Propagation::Stop
        }
    ));
    menu.add_controller(presses);
}

/// Своєї межі в меню GTK немає: довге зайняло б увесь екран.
fn limit_submenus(widget: &gtk::Widget, is_inside: bool) {
    if is_inside && let Some(scrolled) = widget.downcast_ref::<gtk::ScrolledWindow>() {
        scrolled.set_max_content_height(MAX_SUBMENU_HEIGHT);
    }
    let mut child = widget.first_child();
    while let Some(inside) = child {
        limit_submenus(&inside, is_inside || inside.is::<gtk::PopoverMenu>());
        child = inside.next_sibling();
    }
}

const MAX_SUBMENU_HEIGHT: i32 = 480;

/// Найдовший шлях у списку історії.
const HISTORY_WIDTH_CHARS: i32 = 70;

/// Показує спливну панель, яка зникне, коли її закриють.
fn show_popover(popover: &gtk::Popover, parent: &gtk::Widget) {
    popover.set_parent(parent);
    popover.connect_closed(|popover| {
        // Не одразу: дія натиснутого пункту йде вже після закриття.
        glib::idle_add_local_once(glib::clone!(
            #[weak]
            popover,
            move || popover.unparent()
        ));
    });
    hide_hints_behind(popover);
    // Лінії між групами GTK додає в меню наступним кроком циклу, з тим самим пріоритетом. Меню, яке
    // відкрилося раніше за них, на Wayland уже не росте, і останні пункти лишилися б за краєм.
    glib::spawn_future_local(glib::clone!(
        #[weak]
        popover,
        async move { popover.popup() }
    ));
}

/// Решта способів створити мініатюри: короткі назви, бо де саме, каже кнопка.
fn show_scans(button: &gtk::Button) {
    let menu = gio::Menu::new();
    for group in [
        &[
            ("generate", "Thumbnails and hashes"),
            ("generate-with-faces", "Thumbnails, hashes and faces"),
        ][..],
        &[("find-faces-again", "Find faces again")],
    ] {
        let section = gio::Menu::new();
        for (command, name) in group {
            section.append(Some(name), Some(&format!("win.{command}")));
        }
        menu.append_section(None, &section);
    }
    popup(&menu, button, None);
}

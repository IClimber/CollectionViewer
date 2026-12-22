//! Поле тегів чи людей: вибрані стоять чипами перед текстом, а під полем — підказки.

mod tags;

use gtk::glib;
use gtk::subclass::prelude::*;

mod imp {
    use std::cell::RefCell;
    use std::sync::OnceLock;

    use gtk::glib::subclass::Signal;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{gdk, glib, graphene, gsk};

    use super::tags::Tags;
    use crate::tokens::{SIZE_CONTROL, SPACE_1};
    use crate::widgets::select::text_rows;
    use crate::widgets::text_field::focus_on_click;
    use crate::widgets::{Size, icon, icon_button, label, stack};

    /// Стільки підказок видно без прокрутки.
    const VISIBLE_SUGGESTIONS: i32 = 8;

    #[derive(Debug, Default)]
    pub struct TagField {
        pub(super) text: gtk::Text,
        pub(super) tags: RefCell<Tags>,
        chips: RefCell<Vec<gtk::Box>>,
        popup: gtk::Popover,
        suggestions: gtk::StringList,
        pub(super) highlighted: gtk::SingleSelection,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TagField {
        const NAME: &'static str = "CvTagField";
        type Type = super::TagField;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("tag-field");
            class.set_accessible_role(gtk::AccessibleRole::Group);
        }
    }

    impl ObjectImpl for TagField {
        fn constructed(&self) {
            self.parent_constructed();
            let field = self.obj();
            field.add_css_class("field");
            self.text.set_parent(&*field);
            self.text.set_activates_default(true);
            focus_on_click(&*field, &self.text);

            self.build_popup();
            self.text.connect_changed(glib::clone!(
                #[weak]
                field,
                move |_| field.imp().suggest()
            ));

            let keys = gtk::EventControllerKey::new();
            // Раніше за сам текст: він забирає собі Enter, стрілки й Backspace.
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            keys.connect_key_pressed(glib::clone!(
                #[weak]
                field,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |_, key, _, _| field.imp().key_pressed(key)
            ));
            self.text.add_controller(keys);

            let focus = gtk::EventControllerFocus::new();
            focus.connect_leave(glib::clone!(
                #[weak]
                field,
                move |_| field.imp().popup.popdown()
            ));
            self.text.add_controller(focus);
        }

        fn signals() -> &'static [Signal] {
            static SIGNALS: OnceLock<Vec<Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| vec![Signal::builder("changed").build()])
        }

        fn dispose(&self) {
            for chip in self.chips.take() {
                chip.unparent();
            }
            self.popup.unparent();
            self.text.unparent();
        }
    }

    impl WidgetImpl for TagField {
        fn grab_focus(&self) -> bool {
            self.text.grab_focus()
        }

        fn request_mode(&self) -> gtk::SizeRequestMode {
            gtk::SizeRequestMode::HeightForWidth
        }

        fn measure(&self, orientation: gtk::Orientation, for_size: i32) -> (i32, i32, i32, i32) {
            if orientation == gtk::Orientation::Horizontal {
                let widths = self.children().map(|child| self.size_of(&child).0);
                let min = widths.max().unwrap_or(0);
                return (min, min, -1, -1);
            }
            // Ширина невідома: усе стає в один рядок.
            let width = if for_size < 0 { i32::MAX / 2 } else { for_size };
            let height = self.lay_out(width, |_, _| ());
            (height, height, -1, -1)
        }

        fn size_allocate(&self, width: i32, _height: i32, _baseline: i32) {
            self.lay_out(width, |child, place| {
                #[allow(clippy::cast_precision_loss)]
                let position = graphene::Point::new(place.x() as f32, place.y() as f32);
                child.allocate(
                    place.width(),
                    place.height(),
                    -1,
                    Some(gsk::Transform::new().translate(&position)),
                );
            });
            self.popup.set_size_request(self.obj().width(), -1);
            self.popup.present();
        }
    }

    impl TagField {
        /// Скільки місця просить чип чи текст. Текст просить найменше: решту рядка він займе й так.
        fn size_of(&self, child: &gtk::Widget) -> (i32, i32) {
            let (min, natural) = child.preferred_size();
            if child == &self.text {
                (min.width(), min.height())
            } else {
                (natural.width(), natural.height())
            }
        }

        /// Чипи й текст після них.
        fn children(&self) -> impl Iterator<Item = gtk::Widget> {
            let chips = self.chips.borrow().clone();
            chips
                .into_iter()
                .map(Cast::upcast)
                .chain([self.text.clone().upcast()])
        }

        /// Розставляє чипи рядками; текст займає решту свого рядка, а коли йому тісно — увесь
        /// наступний. Повертає висоту.
        fn lay_out(&self, width: i32, place: impl Fn(&gtk::Widget, gdk::Rectangle)) -> i32 {
            let (mut x, mut y, mut line_height) = (0, 0, 0);
            for child in self.children() {
                let (child_min, height) = self.size_of(&child);
                if x > 0 && child_min > width - x {
                    y += line_height + SPACE_1;
                    (x, line_height) = (0, 0);
                }
                let child_width = if child == self.text {
                    child_min.max(width - x)
                } else {
                    child_min
                };
                place(&child, gdk::Rectangle::new(x, y, child_width, height));
                x += child_width + SPACE_1;
                line_height = line_height.max(height);
            }
            y + line_height
        }

        fn build_popup(&self) {
            let field = self.obj();
            self.highlighted.set_autoselect(false);
            self.highlighted.set_can_unselect(true);
            self.highlighted.set_model(Some(&self.suggestions));

            // Не `single-click-activate`: він виділяє рядок уже під вказівником, тож Enter додавав
            // би його замість набраного, а на X11 GTK ще й губить клік.
            let rows = text_rows();
            rows.connect_setup(glib::clone!(
                #[weak]
                field,
                move |_, item| field.imp().add_on_click(item)
            ));
            let list = gtk::ListView::new(Some(self.highlighted.clone()), Some(rows));

            let scrolled = gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .max_content_height(VISIBLE_SUGGESTIONS * SIZE_CONTROL)
                .child(&list)
                .build();
            self.popup.set_child(Some(&scrolled));
            // Фокус лишається в тексті: підказки не заважають набирати далі.
            self.popup.set_autohide(false);
            self.popup.set_can_focus(false);
            self.popup.set_has_arrow(false);
            self.popup.set_position(gtk::PositionType::Bottom);
            self.popup.set_offset(0, SPACE_1);
            self.popup.set_parent(&*field);
        }

        fn add_on_click(&self, item: &glib::Object) {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let click = gtk::GestureClick::new();
            click.connect_released(glib::clone!(
                #[weak(rename_to = field)]
                self.obj(),
                #[weak]
                item,
                move |_, _, _, _| {
                    if let Some(tag) = item.item().and_downcast::<gtk::StringObject>() {
                        field.imp().add(&tag.string());
                    }
                }
            ));
            if let Some(text) = item.child() {
                text.add_controller(click);
            }
        }

        fn suggest(&self) {
            // Підказки — тому, хто набирає, а не тоді, коли текст поставила програма.
            if !self.text.has_focus() {
                self.popup.popdown();
                return;
            }
            let tags = self.tags.borrow();
            let suggestions = tags.suggestions(&self.text.text());
            self.suggestions
                .splice(0, self.suggestions.n_items(), &suggestions);
            self.highlighted.set_selected(gtk::INVALID_LIST_POSITION);
            if suggestions.is_empty() {
                self.popup.popdown();
            } else {
                self.popup.popup();
            }
        }

        fn key_pressed(&self, key: gdk::Key) -> glib::Propagation {
            let handled = match key {
                gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter => self.accept(),
                gdk::Key::Down | gdk::Key::KP_Down => self.highlight(1),
                gdk::Key::Up | gdk::Key::KP_Up => self.highlight(-1),
                gdk::Key::Escape => {
                    let open = self.popup.is_visible();
                    self.popup.popdown();
                    open
                }
                gdk::Key::BackSpace if self.text.text().is_empty() => {
                    let removed = self.tags.borrow_mut().remove_last();
                    if removed {
                        self.chosen_changed();
                    }
                    removed
                }
                _ => false,
            };
            if handled {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }

        /// Enter: підсвічена підказка, а без неї — те, що набрано. Порожнє поле Enter не
        /// забирає: він підтверджує діалог.
        fn accept(&self) -> bool {
            let highlighted = self.suggestions.string(self.highlighted.selected());
            let tag = match highlighted.filter(|_| self.popup.is_visible()) {
                Some(tag) => tag,
                None => self.text.text(),
            };
            if tag.trim().is_empty() {
                return false;
            }
            self.add(&tag);
            true
        }

        fn highlight(&self, step: i32) -> bool {
            if !self.popup.is_visible() {
                return false;
            }
            let last = self.suggestions.n_items().saturating_sub(1);
            let selected = self.highlighted.selected();
            let next = match (selected, step) {
                (gtk::INVALID_LIST_POSITION, 1..) => 0,
                (gtk::INVALID_LIST_POSITION, _) => last,
                _ => selected.saturating_add_signed(step).min(last),
            };
            self.highlighted.set_selected(next);
            true
        }

        /// Набране стає вибраним, якщо щось набрано.
        pub(super) fn accept_typed(&self) {
            let typed = self.text.text();
            if !typed.trim().is_empty() {
                self.add(&typed);
            }
        }

        fn add(&self, tag: &str) {
            let added = self.tags.borrow_mut().add(tag);
            if added {
                self.text.set_text("");
                self.chosen_changed();
            }
            self.popup.popdown();
        }

        /// Показує вибране й каже, що воно змінилося.
        fn chosen_changed(&self) {
            self.show_chosen();
            self.obj().emit_by_name::<()>("changed", &[]);
        }

        pub(super) fn show_chosen(&self) {
            let field = self.obj();
            for chip in self.chips.take() {
                chip.unparent();
            }
            let tags = self.tags.borrow();
            let chips = tags.chosen().map(|tag| self.chip(tag)).collect();
            for chip in &chips {
                let chip: &gtk::Box = chip;
                chip.insert_before(&*field, Some(&self.text));
            }
            self.chips.replace(chips);
            field.queue_resize();
        }

        fn chip(&self, tag: &str) -> gtk::Box {
            let field = self.obj();
            let chip = stack(gtk::Orientation::Horizontal, &["tag"]);
            let name = label(tag, &[]);
            let remove = icon_button(icon::CLOSE, Size::Small, "Remove");
            chip.append(&name);
            chip.append(&remove);

            let tag = tag.to_owned();
            // Подвійний клік повертає тег у текст: виправити легше, ніж набрати знову.
            let edit = gtk::GestureClick::new();
            edit.connect_pressed(glib::clone!(
                #[weak]
                field,
                #[strong]
                tag,
                move |_, presses, _, _| {
                    if presses == 2 {
                        field.grab_focus();
                        field.imp().text.set_text(&tag);
                        field.imp().text.set_position(-1);
                    }
                }
            ));
            name.add_controller(edit);
            remove.connect_clicked(glib::clone!(
                #[weak]
                field,
                move |_| {
                    let removed = field.imp().tags.borrow_mut().remove(&tag);
                    if removed {
                        field.imp().chosen_changed();
                    }
                    field.grab_focus();
                }
            ));
            chip
        }
    }
}

glib::wrapper! {
    /// Поле тегів чи людей. Сигнал `changed` — вибрано чи прибрано тег.
    pub struct TagField(ObjectSubclass<imp::TagField>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl TagField {
    /// Порожнє поле; `placeholder` підказує, що сюди писати.
    #[must_use]
    pub fn new(placeholder: &str) -> Self {
        let field: Self = glib::Object::new();
        field.input().set_placeholder_text(Some(placeholder));
        field
    }

    /// Те, з чого можна вибрати, у тому порядку, у якому підказувати.
    pub fn set_options(&self, options: &[String]) {
        self.imp().tags.borrow_mut().set_options(options);
    }

    /// Що вибрано.
    #[must_use]
    pub fn chosen(&self) -> Vec<String> {
        let tags = self.imp().tags.borrow();
        tags.chosen().map(ToOwned::to_owned).collect()
    }

    /// Набране, але ще не підтверджене, теж стає вибраним: кнопку діалогу натискають і одразу.
    pub fn accept_typed(&self) {
        self.imp().accept_typed();
    }

    /// Вибирає рівно ці теги. Сигналу немає: змінив не користувач.
    pub fn set_chosen(&self, tags: impl IntoIterator<Item = String>) {
        self.imp().tags.borrow_mut().set_chosen(tags);
        self.imp().show_chosen();
    }

    /// Набране, але ще не вибране.
    #[must_use]
    pub fn input(&self) -> &gtk::Text {
        &self.imp().text
    }
}

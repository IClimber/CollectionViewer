//! Поле тегів чи людей: вибрані стоять чипами перед текстом, а під полем — підказки.

mod tags;

use gtk::glib;
use gtk::subclass::prelude::*;

mod imp {
    use std::cell::{Cell, RefCell};
    use std::sync::OnceLock;

    use gtk::glib::subclass::Signal;
    use gtk::prelude::*;
    use gtk::subclass::prelude::*;
    use gtk::{gdk, glib, graphene, gsk};

    use super::tags::Tags;
    use crate::tokens::SPACE_1;
    use crate::widgets::suggestions::Suggestions;
    use crate::widgets::text_field::focus_on_click;
    use crate::widgets::{Size, icon, icon_button, label, stack};

    #[derive(Debug, Default)]
    pub struct TagField {
        pub(super) text: gtk::Text,
        pub(super) tags: RefCell<Tags>,
        chips: RefCell<Vec<gtk::Box>>,
        suggestions: Suggestions,
        /// GTK не каже, чи натискання — повтор утримуваної клавіші.
        is_backspace_held: Cell<bool>,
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

            self.suggestions.attach(
                &*field,
                glib::clone!(
                    #[weak]
                    field,
                    move |tag| field.imp().add(tag)
                ),
            );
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
            keys.connect_key_released(glib::clone!(
                #[weak]
                field,
                move |_, key, _, _| {
                    if key == gdk::Key::BackSpace {
                        field.imp().is_backspace_held.set(false);
                    }
                }
            ));
            self.text.add_controller(keys);

            let focus = gtk::EventControllerFocus::new();
            focus.connect_leave(glib::clone!(
                #[weak]
                field,
                move |_| {
                    field.imp().suggestions.hide();
                    // Про відпускання дізнається вже той, у кого клавіатура.
                    field.imp().is_backspace_held.set(false);
                }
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
            self.suggestions.detach();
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
            self.suggestions.place();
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

        fn suggest(&self) {
            // Підказки — тому, хто набирає, а не тоді, коли текст поставила програма.
            if !self.text.has_focus() {
                self.suggestions.hide();
                return;
            }
            let tags = self.tags.borrow();
            self.suggestions.show(&tags.suggestions(&self.text.text()));
        }

        fn key_pressed(&self, key: gdk::Key) -> glib::Propagation {
            let handled = match key {
                gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter => self.accept(),
                gdk::Key::Escape => self.suggestions.hide(),
                gdk::Key::BackSpace => self.backspace(),
                _ => self.suggestions.key_pressed(key),
            };
            if handled {
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        }

        /// Backspace у порожньому полі прибирає останній тег. Одне натискання — один тег: утриманий,
        /// щоб стерти набране, він не йде далі й на теги.
        fn backspace(&self) -> bool {
            let is_repeated = self.is_backspace_held.replace(true);
            let removed =
                !is_repeated && self.text.text().is_empty() && self.tags.borrow_mut().remove_last();
            if removed {
                self.chosen_changed();
            }
            removed
        }

        /// Enter: підсвічена підказка, а без неї — те, що набрано. Порожнє поле Enter не
        /// забирає: він підтверджує діалог.
        fn accept(&self) -> bool {
            let highlighted = self.suggestions.highlighted();
            let tag = highlighted.unwrap_or_else(|| self.text.text());
            if tag.trim().is_empty() {
                return false;
            }
            self.add(&tag);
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
            self.suggestions.hide();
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

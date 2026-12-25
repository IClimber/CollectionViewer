use std::cell::RefCell;
use std::rc::Rc;
use std::time::Duration;

use cv_app::tokens::BORDER_2;
use cv_app::widgets::face_photo::Selecting;
use cv_app::widgets::{Choice, FacePhoto, TagField, TextField, number_field, stack};
use gtk::prelude::*;
use gtk::{gdk, glib, graphene};

use crate::screen::{
    Screen, caption, descendants, find, key, pause, settle, wait_until, with_class,
};

struct Choices {
    screen: Rc<Screen>,
    window: gtk::Window,
    choice: Choice,
    changes: Rc<RefCell<Vec<u32>>>,
}

impl Choices {
    fn open() -> Self {
        let screen = Screen::get();
        let choice = Choice::new(&["One", "Two", "Three"]);
        let changes = Rc::new(RefCell::new(Vec::new()));
        choice.connect_selected_notify({
            let changes = Rc::clone(&changes);
            move |choice| changes.borrow_mut().push(choice.selected())
        });
        let window = screen.show(&choice);
        Self {
            screen,
            window,
            choice,
            changes,
        }
    }

    fn click(&self, index: usize) {
        self.screen.click(&self.choice.buttons()[index]);
    }

    fn active(&self) -> Vec<bool> {
        let buttons = self.choice.buttons();
        buttons.iter().map(gtk::ToggleButton::is_active).collect()
    }

    /// Де у вікні стоїть кожен перемикач.
    fn places(&self) -> Vec<graphene::Rect> {
        settle(&self.window);
        let buttons = self.choice.buttons();
        let places = buttons
            .iter()
            .map(|button| button.compute_bounds(&self.window));
        places.map(Option::unwrap).collect()
    }
}

impl Drop for Choices {
    fn drop(&mut self) {
        self.window.destroy();
    }
}

#[gtk::test]
fn first_option_is_chosen_at_start() {
    let choices = Choices::open();

    assert_eq!(choices.choice.selected(), 0);
    assert_eq!(choices.active(), [true, false, false]);
}

#[gtk::test]
fn click_chooses_only_that_option() {
    let choices = Choices::open();

    choices.click(2);

    assert_eq!(choices.active(), [false, false, true]);
    assert_eq!(*choices.changes.borrow(), [2]);
}

#[gtk::test]
fn click_on_the_chosen_option_keeps_it() {
    let choices = Choices::open();

    choices.click(1);
    choices.click(1);

    assert_eq!(choices.active(), [false, true, false]);
    assert_eq!(*choices.changes.borrow(), [1]);
}

#[gtk::test]
fn choice_from_code_is_shown_and_reported() {
    let choices = Choices::open();

    choices.choice.set_selected(1);

    assert_eq!(choices.active(), [false, true, false]);
    assert_eq!(*choices.changes.borrow(), [1]);
}

#[gtk::test]
fn click_focuses_the_whole_choice() {
    let choices = Choices::open();

    choices.click(1);

    assert!(choices.choice.has_focus());
}

#[gtk::test]
fn arrows_choose_the_neighbour_and_stop_at_the_ends() {
    let choices = Choices::open();
    choices.choice.grab_focus();

    choices.screen.press(key::LEFT);
    assert_eq!(choices.choice.selected(), 0);
    for _ in 0..3 {
        choices.screen.press(key::RIGHT);
    }
    assert_eq!(choices.active(), [false, false, true]);
    choices.screen.press(key::LEFT);

    assert_eq!(*choices.changes.borrow(), [1, 2, 1]);
    assert!(choices.choice.has_focus());
}

/// Вибраний напис жирніший, а перемикачі лишаються на місці.
#[gtk::test]
fn options_do_not_move_when_the_choice_changes() {
    let choices = Choices::open();
    let places = [0, 1, 2].map(|selected| {
        choices.choice.set_selected(selected);
        choices.places()
    });

    assert_eq!(places[0], places[1]);
    assert_eq!(places[0], places[2]);
}

/// Вибраний перемикач — блок усередині рамки, який не торкається ні її, ні сусіднього.
#[gtk::test]
fn options_stand_apart_inside_the_frame() {
    #[allow(clippy::cast_precision_loss)]
    let gap = BORDER_2 as f32;
    let choices = Choices::open();
    let places = choices.places();
    let frame = choices.choice.compute_bounds(&choices.window).unwrap();

    assert_eq!(places[0].union(&places[2]), frame.inset_r(gap, gap));
    for pair in places.windows(2) {
        assert_eq!(pair[1].x() - pair[0].top_right().x(), gap);
    }
}

/// Числа в написах міняються самі, зокрема й тоді, коли кнопку миші вже натиснуто.
#[gtk::test]
fn a_click_survives_new_texts() {
    let choices = Choices::open();
    choices.screen.point_at(&choices.choice.buttons()[1]);
    choices.screen.button_down(1);
    settle(&choices.window);

    let texts = ["One · 1", "Two · 2", "Three · 3"].map(String::from);
    choices.choice.set_texts(&texts);
    settle(&choices.window);
    choices.screen.button_up(1);
    settle(&choices.window);

    assert_eq!(choices.active(), [false, true, false]);
    let shown = choices
        .choice
        .buttons()
        .into_iter()
        .map(|button| caption(&button).unwrap());
    assert_eq!(shown.collect::<Vec<_>>(), texts);
}

struct Tags {
    screen: Rc<Screen>,
    window: gtk::Window,
    field: TagField,
}

impl Tags {
    fn open() -> Self {
        let screen = Screen::get();
        let field = TagField::new("Select tags…");
        // Порядок, у якому теги віддає база.
        field.set_options(&["homework", "workflow", "work_1", "work", "sea"].map(String::from));
        field.set_chosen(["work_1"].map(String::from));
        let page = stack(gtk::Orientation::Vertical, &[]);
        page.append(&field);
        let window = screen.show(&page);
        field.grab_focus();
        Self {
            screen,
            window,
            field,
        }
    }

    fn popup(&self) -> gtk::Popover {
        find(&self.field)
    }

    fn suggestions(&self) -> Vec<String> {
        if !self.popup().is_visible() {
            return Vec::new();
        }
        settle(&self.popup());
        descendants(self.popup().upcast_ref())
            .into_iter()
            .filter_map(|widget| widget.downcast::<gtk::Label>().ok())
            .filter(gtk::Label::is_mapped)
            .map(|label| label.label().into())
            .collect()
    }

    fn text(&self) -> glib::GString {
        self.field.input().text()
    }
}

impl Drop for Tags {
    fn drop(&mut self) {
        self.window.destroy();
    }
}

#[gtk::test]
fn suggestions_that_start_with_the_text_come_first() {
    let tags = Tags::open();

    // «o» ні з чого не починається — лишається порядок бази; вибраного work_1 тут уже немає.
    tags.screen.type_text("o");
    assert_eq!(tags.suggestions(), ["homework", "workflow", "work"]);

    tags.screen.press(key::BACKSPACE);
    tags.screen.type_text("w");
    assert_eq!(tags.suggestions(), ["workflow", "work", "homework"]);
}

#[gtk::test]
fn typed_and_suggested_tags_are_added() {
    let tags = Tags::open();
    tags.screen.click(&tags.field);

    tags.screen.type_text("new tag");
    tags.screen.press(key::ENTER);
    assert_eq!(tags.field.chosen(), ["work_1", "new tag"]);
    assert_eq!(tags.text(), "");

    tags.screen.type_text("se");
    tags.screen.press(key::DOWN);
    tags.screen.press(key::ENTER);
    assert_eq!(tags.field.chosen(), ["work_1", "new tag", "sea"]);

    tags.screen.type_text("home");
    settle(&tags.popup());
    let row = descendants(tags.popup().upcast_ref())
        .into_iter()
        .find(|widget| widget.is::<gtk::Label>() && widget.is_mapped())
        .unwrap();
    tags.screen.click(&row);
    assert!(wait_until(
        || tags.field.chosen().last().unwrap() == "homework"
    ));
    assert_eq!(tags.suggestions(), [""; 0]);
}

#[gtk::test]
fn tags_are_removed_and_taken_back_for_editing() {
    let tags = Tags::open();
    tags.field
        .set_chosen(["one", "two", "three", "four"].map(String::from));

    tags.screen.press(key::BACKSPACE);
    tags.screen.press(key::BACKSPACE);
    assert_eq!(tags.field.chosen(), ["one", "two"]);

    tags.screen
        .click(&with_class(&with_class(&tags.field, "tag"), "icon-btn"));
    assert_eq!(tags.field.chosen(), ["two"]);

    let name = with_class(&tags.field, "tag").first_child().unwrap();
    tags.screen.click_times(&name, 2);
    assert_eq!(tags.text(), "two");
}

#[gtk::test]
fn backspace_held_to_erase_the_text_keeps_the_tags() {
    let tags = Tags::open();

    // Утримувану клавішу екран повторює сам.
    tags.screen.type_text("ab");
    tags.screen.key_down(&[key::BACKSPACE]);
    let erased = wait_until(|| tags.text().is_empty());
    pause(Duration::from_millis(300));
    tags.screen.key_up(&[key::BACKSPACE]);
    assert!(erased);
    assert_eq!(tags.field.chosen(), ["work_1"]);

    tags.screen.press(key::BACKSPACE);
    assert_eq!(tags.field.chosen(), [""; 0]);
}

#[gtk::test]
fn backspace_released_outside_the_field_is_not_held_any_more() {
    let tags = Tags::open();

    tags.screen.type_text("a");
    tags.screen.key_down(&[key::BACKSPACE]);
    gtk::prelude::GtkWindowExt::set_focus(&tags.window, None::<&gtk::Widget>);
    tags.screen.key_up(&[key::BACKSPACE]);
    tags.field.grab_focus();
    assert_eq!(tags.field.chosen(), ["work_1"]);

    tags.screen.press(key::BACKSPACE);
    assert_eq!(tags.field.chosen(), [""; 0]);
}

#[gtk::test]
fn tag_field_grows_by_whole_lines() {
    let tags = Tags::open();
    let one_line = tags.field.height();

    tags.field
        .set_chosen((0..40).map(|number| format!("a rather long tag {number}")));
    settle(&tags.window);

    assert!(tags.field.height() > 3 * one_line);
    let input = tags.field.input();
    let bottom = input.compute_bounds(&tags.field).unwrap();
    let bottom = bottom.y() + bottom.height();
    #[allow(clippy::cast_precision_loss)]
    let height = tags.field.height() as f32;
    assert!(
        bottom <= height,
        "текст вийшов за поле: {bottom} > {height}"
    );
}

#[gtk::test]
fn number_field_keeps_the_limits() {
    let screen = Screen::get();
    let field = number_field(0, 99);
    let window = screen.show(&field);
    field.set_value(98.0);

    let up = with_class(&field, "up");
    screen.click(&up);
    screen.click(&up);

    assert_eq!(field.value_as_int(), 99);
    window.destroy();
}

#[gtk::test]
fn click_beside_the_text_focuses_the_field() {
    let screen = Screen::get();
    let page = stack(gtk::Orientation::Vertical, &[]);
    let (first, second) = (TextField::default(), TextField::new("Search"));
    second.set_leading_icon(cv_app::widgets::icon::SEARCH);
    page.append(&first);
    page.append(&second);
    let window = screen.show(&page);
    first.grab_focus();

    screen.click(&find::<gtk::Image>(&second));

    assert!(second.input().has_focus());
    window.destroy();
}

fn photo(width: i32, height: i32) -> gdk::Paintable {
    gdk::Paintable::new_empty(width, height)
}

fn faces() -> [graphene::Rect; 2] {
    [
        graphene::Rect::new(0.1, 0.2, 0.2, 0.4),
        graphene::Rect::new(0.6, 0.2, 0.2, 0.4),
    ]
}

#[gtk::test]
fn face_boxes_follow_the_photo() {
    let screen = Screen::get();
    let view = FacePhoto::default();
    view.set_photo(Some(photo(4000, 2000)));
    view.set_faces(&faces(), Selecting::Many);
    let window = screen.show(&view);
    window.set_default_size(600, 500);
    assert!(wait_until(|| view.width() == 600));
    settle(&window);

    // Фото вдвічі ширше, ніж заввишки, тож над ним і під ним лишається порожнє місце.
    #[allow(clippy::cast_precision_loss)]
    let top = (view.height() as f32 - 300.0) / 2.0;
    let place = view.boxes()[0].compute_bounds(&view).unwrap();
    assert!((place.x() - 60.0).abs() <= 1.0, "{place:?}");
    assert!((place.y() - (top + 60.0)).abs() <= 1.0, "{place:?}");
    assert!((place.width() - 120.0).abs() <= 1.0, "{place:?}");
    assert!((place.height() - 120.0).abs() <= 1.0, "{place:?}");
    window.destroy();
}

#[gtk::test]
fn faces_are_selected_by_click() {
    let screen = Screen::get();
    for (selecting, after_both) in [
        (Selecting::Many, [true, true]),
        (Selecting::One, [false, true]),
    ] {
        let view = FacePhoto::default();
        view.set_photo(Some(photo(400, 300)));
        view.set_faces(&faces(), selecting);
        let toggled = Rc::new(RefCell::new(Vec::new()));
        view.connect_local("face-toggled", false, {
            let toggled = Rc::clone(&toggled);
            move |values| {
                let index = values[1].get::<u32>().unwrap();
                toggled
                    .borrow_mut()
                    .push((index, values[2].get::<bool>().unwrap()));
                None
            }
        });
        let window = screen.show(&view);

        let boxes = view.boxes();
        screen.click(&boxes[0]);
        screen.click(&boxes[1]);

        assert_eq!([boxes[0].is_active(), boxes[1].is_active()], after_both);
        assert_eq!(toggled.borrow().first(), Some(&(0, true)));
        assert!(toggled.borrow().contains(&(1, true)));
        window.destroy();
    }
}

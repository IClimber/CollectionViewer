//! Значки кнопок, полів і списків.
//!
//! Кожен — файл із `resources/icons/scalable/actions`. Суфікс `-symbolic` у назві каже GTK малювати
//! його кольором тексту, а префікс `cv-` відрізняє від значків системи. Назва сталої каже, що
//! значок означає, а не що намальовано.

use crate::tokens::{ICON_MD, ICON_SM};

/// Значок і розмір, для якого його намальовано: в іншому він був би розмитий.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Icon {
    name: &'static str,
    side: i32,
}

impl Icon {
    /// Для кнопок на панелях.
    const fn large(name: &'static str) -> Self {
        Self {
            name,
            side: ICON_MD,
        }
    }

    /// Для полів, чипів, меню, списків і рядка стану.
    const fn small(name: &'static str) -> Self {
        Self {
            name,
            side: ICON_SM,
        }
    }

    /// Назва, за якою значок знаходить GTK.
    #[must_use]
    pub fn name(self) -> &'static str {
        self.name
    }

    /// Зображення для вікна.
    #[must_use]
    pub fn image(self) -> gtk::Image {
        gtk::Image::builder()
            .icon_name(self.name)
            .pixel_size(self.side)
            .valign(gtk::Align::Center)
            .css_classes(["icon"])
            // Що робить кнопка зі значком, каже її підказка.
            .accessible_role(gtk::AccessibleRole::Presentation)
            .build()
    }
}

/// Прибрати, закрити, забути.
pub const CLOSE: Icon = Icon::small("cv-close-symbolic");
/// Пошук.
pub const SEARCH: Icon = Icon::small("cv-search-symbolic");
/// Випадне меню, історія.
pub const DROP_DOWN: Icon = Icon::small("cv-drop-down-symbolic");
/// Назад.
pub const BACK: Icon = Icon::large("cv-back-symbolic");
/// Вперед.
pub const FORWARD: Icon = Icon::large("cv-forward-symbolic");
/// Прочитати теку ще раз.
pub const RELOAD: Icon = Icon::large("cv-reload-symbolic");
/// Термінал.
pub const TERMINAL: Icon = Icon::large("cv-terminal-symbolic");
/// Відкрити колекцію.
pub const OPEN_COLLECTION: Icon = Icon::large("cv-open-collection-symbolic");
/// Закрити колекцію.
pub const CLOSE_COLLECTION: Icon = Icon::large("cv-close-collection-symbolic");
/// Мініатюри.
pub const THUMBNAILS: Icon = Icon::large("cv-thumbnails-symbolic");
/// Дублікати.
pub const DUPLICATES: Icon = Icon::large("cv-duplicates-symbolic");
/// Люди.
pub const PEOPLE: Icon = Icon::large("cv-people-symbolic");
/// Теги.
pub const TAGS: Icon = Icon::large("cv-tags-symbolic");
/// Новий файл.
pub const NEW_FILE: Icon = Icon::large("cv-new-file-symbolic");
/// Нова тека.
pub const NEW_FOLDER: Icon = Icon::large("cv-new-folder-symbolic");
/// Вирізати.
pub const CUT: Icon = Icon::large("cv-cut-symbolic");
/// Копіювати.
pub const COPY: Icon = Icon::large("cv-copy-symbolic");
/// Вставити.
pub const PASTE: Icon = Icon::large("cv-paste-symbolic");
/// Перейменувати.
pub const RENAME: Icon = Icon::large("cv-rename-symbolic");
/// У смітник.
pub const TRASH: Icon = Icon::large("cv-trash-symbolic");
/// Упорядковано за зростанням.
pub const ASCENDING: Icon = Icon::small("cv-ascending-symbolic");
/// Упорядковано за спаданням.
pub const DESCENDING: Icon = Icon::small("cv-descending-symbolic");
/// Меню решти команд.
pub const MORE: Icon = Icon::large("cv-more-symbolic");
/// Вигляд списком.
pub const LIST_VIEW: Icon = Icon::small("cv-list-view-symbolic");
/// Вигляд значками.
pub const ICON_VIEW: Icon = Icon::small("cv-icon-view-symbolic");
/// Так.
pub const ACCEPT: Icon = Icon::small("cv-accept-symbolic");
/// Обличчя на обкладинці людини.
pub const COVER: Icon = Icon::small("cv-cover-symbolic");
/// Тека.
pub const FOLDER: Icon = Icon::small("cv-folder-symbolic");
/// Домашня тека.
pub const HOME: Icon = Icon::small("cv-home-symbolic");
/// Диск.
pub const DRIVE: Icon = Icon::small("cv-drive-symbolic");

/// Стрілка порядку: звичайного чи зворотного.
#[must_use]
pub fn sorting(is_reversed: bool) -> Icon {
    if is_reversed { DESCENDING } else { ASCENDING }
}

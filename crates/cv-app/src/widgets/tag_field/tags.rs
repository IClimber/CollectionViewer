//! Що вибрано в полі тегів і що підказувати. Без віджетів.

use std::collections::HashSet;

/// Вибрані теги й усі, з яких можна вибрати.
#[derive(Debug, Default)]
pub(super) struct Tags {
    options: Vec<Tag>,
    chosen: Vec<Tag>,
}

#[derive(Debug, Clone)]
struct Tag {
    text: String,
    /// Те, за чим теги порівнюються: регістр не важить. Порахований раз, бо тегів — тисячі.
    key: String,
}

impl Tag {
    fn new(text: &str) -> Self {
        let text = text.trim();
        Self {
            text: text.to_owned(),
            key: text.to_lowercase(),
        }
    }
}

impl Tags {
    pub(super) fn set_options(&mut self, options: &[String]) {
        self.options = options.iter().map(|option| Tag::new(option)).collect();
    }

    pub(super) fn chosen(&self) -> impl Iterator<Item = &str> {
        self.chosen.iter().map(|tag| tag.text.as_str())
    }

    pub(super) fn set_chosen(&mut self, tags: impl IntoIterator<Item = String>) {
        self.chosen.clear();
        let options = keys(&self.options);
        let mut chosen = HashSet::new();
        let mut new_options = Vec::new();
        for tag in tags {
            let tag = Tag::new(&tag);
            if tag.text.is_empty() || !chosen.insert(tag.key.clone()) {
                continue;
            }
            if !options.contains(tag.key.as_str()) {
                new_options.push(tag.clone());
            }
            self.chosen.push(tag);
        }
        self.options.append(&mut new_options);
    }

    /// Вибирає тег; `false`, якщо він порожній чи вже вибраний.
    ///
    /// Новий тег потрапляє й до підказок: якщо його прибрати, набирати знову не доведеться.
    pub(super) fn add(&mut self, tag: &str) -> bool {
        let tag = Tag::new(tag);
        if tag.text.is_empty() || contains(&self.chosen, &tag) {
            return false;
        }
        if !contains(&self.options, &tag) {
            self.options.push(tag.clone());
        }
        self.chosen.push(tag);
        true
    }

    pub(super) fn remove(&mut self, tag: &str) -> bool {
        let count = self.chosen.len();
        self.chosen.retain(|chosen| chosen.text != tag);
        self.chosen.len() < count
    }

    pub(super) fn remove_last(&mut self) -> bool {
        self.chosen.pop().is_some()
    }

    /// Невибрані теги з набраним текстом: спершу ті, що з нього починаються. Далі порядок той,
    /// у якому їх задано.
    pub(super) fn suggestions(&self, typed: &str) -> Vec<&str> {
        let typed = typed.trim().to_lowercase();
        if typed.is_empty() {
            return Vec::new();
        }
        let chosen = keys(&self.chosen);

        let mut starting = Vec::new();
        let mut containing = Vec::new();
        for option in &self.options {
            if chosen.contains(option.key.as_str()) {
                continue;
            }
            if option.key.starts_with(&typed) {
                starting.push(option.text.as_str());
            } else if option.key.contains(&typed) {
                containing.push(option.text.as_str());
            }
        }
        starting.append(&mut containing);
        starting
    }
}

fn keys(tags: &[Tag]) -> HashSet<&str> {
    tags.iter().map(|tag| tag.key.as_str()).collect()
}

fn contains(tags: &[Tag], tag: &Tag) -> bool {
    tags.iter().any(|other| other.key == tag.key)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn owned(tags: &[&str]) -> Vec<String> {
        tags.iter().map(ToString::to_string).collect()
    }

    fn tags(options: &[&str], chosen: &[&str]) -> Tags {
        let mut state = Tags::default();
        state.set_options(&owned(options));
        state.set_chosen(owned(chosen));
        state
    }

    #[test]
    fn suggestions_starting_with_the_typed_text_come_first_and_keep_their_order() {
        let tags = tags(
            &["homework", "workflow", "work_1", "work", "sea"],
            &["work_1"],
        );

        assert_eq!(tags.suggestions("o"), ["homework", "workflow", "work"]);
        assert_eq!(tags.suggestions("W"), ["workflow", "work", "homework"]);
        assert_eq!(tags.suggestions(" "), [""; 0]);
    }

    #[test]
    fn a_tag_is_chosen_once_whatever_its_case() {
        let mut tags = tags(&["Sea"], &[]);

        assert!(tags.add(" sea "));
        assert!(!tags.add("SEA"));
        assert!(!tags.add("  "));
        assert_eq!(tags.chosen().collect::<Vec<_>>(), ["sea"]);
    }

    #[test]
    fn a_new_tag_is_suggested_after_it_is_removed() {
        let mut tags = tags(&[], &[]);

        tags.add("sunset");
        assert_eq!(tags.suggestions("sun"), [""; 0]);
        assert!(tags.remove("sunset"));
        assert_eq!(tags.suggestions("sun"), ["sunset"]);
        assert!(!tags.remove_last());
    }
}

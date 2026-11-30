//! LiteLLM tags: short labels a LiteLLM proxy routes and budgets requests by (tag-based routing,
//! for example a `restricted` tag). A provider connection has default tags, and a chat may
//! replace them; every request of a turn sends the effective list as `x-litellm-tags: a,b,c`
//! (<https://docs.litellm.ai/docs/proxy/tag_routing>). A header, not a body field, because a
//! body field such as `metadata` is refused by strict servers like api.openai.com.

use std::collections::HashSet;

use crate::shared::errors::{DomainError, DomainResult};

/// The header LiteLLM reads tags from, comma-separated. Adapters set it; a custom header of this
/// name is refused (`ProviderHeaders::reserved`).
pub const TAGS_HEADER: &str = "x-litellm-tags";
/// At most this many tags per connection or chat.
pub const TAGS_MAX: usize = 16;
/// The longest tag, in characters.
pub const TAG_MAX_CHARS: usize = 64;

/// A checked tag list: each tag 1 to [`TAG_MAX_CHARS`] ASCII letters, digits, `-`, `_`, `.`,
/// `:`, or `/` (so a comma never splits one), at most [`TAGS_MAX`], in the order entered,
/// without duplicates (compared case-sensitively).
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Tags(Vec<String>);

impl Tags {
    /// Checks tags as the user entered them: each is trimmed, and a repeated tag is kept once.
    /// Errors name the `tags` field.
    pub fn parse(input: &[String]) -> DomainResult<Self> {
        let mut seen = HashSet::new();
        let mut tags = Vec::new();
        for tag in input {
            let tag = tag.trim();
            check(tag)?;
            if seen.insert(tag) {
                tags.push(tag.to_owned());
            }
        }
        if tags.len() > TAGS_MAX {
            return Err(
                DomainError::validation(format!("Enter at most {TAGS_MAX} tags."))
                    .with_field("tags")
                    .with_context("max", TAGS_MAX),
            );
        }
        Ok(Self(tags))
    }

    /// Tags read back from storage, which were checked when they were saved.
    pub fn restore(tags: Vec<String>) -> Self {
        Self(tags)
    }

    /// The connection's tags unless the chat names its own: `None` takes `connection`, and an
    /// empty list sends none.
    pub fn effective(chat: Option<&Self>, connection: &Self) -> Self {
        chat.unwrap_or(connection).clone()
    }

    pub fn as_slice(&self) -> &[String] {
        &self.0
    }

    pub fn to_vec(&self) -> Vec<String> {
        self.0.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The `x-litellm-tags` value, `None` without tags.
    pub fn header(&self) -> Option<String> {
        (!self.0.is_empty()).then(|| self.0.join(","))
    }
}

fn check(tag: &str) -> DomainResult<()> {
    if tag.is_empty() {
        return Err(DomainError::validation("Tags may not be empty.").with_field("tags"));
    }
    if tag.chars().count() > TAG_MAX_CHARS {
        return Err(DomainError::validation(format!(
            "Tags may be at most {TAG_MAX_CHARS} characters long."
        ))
        .with_field("tags")
        .with_context("max", TAG_MAX_CHARS));
    }
    let valid = tag
        .chars()
        .all(|character| character.is_ascii_alphanumeric() || "-_.:/".contains(character));
    if valid {
        Ok(())
    } else {
        Err(DomainError::validation(format!(
            "The tag \"{tag}\" may contain only ASCII letters, digits, and - _ . : /."
        ))
        .with_field("tags"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(tags: &[&str]) -> Vec<String> {
        tags.iter().map(|tag| (*tag).to_owned()).collect()
    }

    fn message(tags: &[&str]) -> String {
        let error = Tags::parse(&input(tags)).unwrap_err();
        assert!(
            matches!(error, DomainError::Validation { field: Some(ref field), .. } if field == "tags"),
            "{error:?}"
        );
        error.to_string()
    }

    #[test]
    fn keeps_valid_tags_in_order_trimmed_and_once() {
        let tags = Tags::parse(&input(&[
            " restricted ",
            "team:core",
            "Restricted",
            "restricted",
        ]))
        .unwrap();
        assert_eq!(tags.as_slice(), ["restricted", "team:core", "Restricted"]);
        let all = Tags::parse(&input(&["a-b_c.d:e/f", "0"])).unwrap();
        assert_eq!(all.header().as_deref(), Some("a-b_c.d:e/f,0"));
    }

    #[test]
    fn refuses_empty_long_and_odd_tags() {
        assert_eq!(message(&["ok", "  "]), "Tags may not be empty.");
        let long = "t".repeat(TAG_MAX_CHARS + 1);
        assert_eq!(message(&[&long]), "Tags may be at most 64 characters long.");
        assert!(Tags::parse(&input(&[&"t".repeat(TAG_MAX_CHARS)])).is_ok());
        for odd in ["a,b", "a b", "ä", "a;b", "a\nb"] {
            assert!(
                message(&[odd]).contains("may contain only ASCII letters, digits"),
                "{odd}"
            );
        }
    }

    #[test]
    fn counts_tags_after_dropping_repeats() {
        let many: Vec<String> = (0..=TAGS_MAX).map(|index| format!("t{index}")).collect();
        let error = Tags::parse(&many).unwrap_err();
        assert_eq!(error.to_string(), "Enter at most 16 tags.");
        let mut repeated: Vec<String> = (0..TAGS_MAX).map(|index| format!("t{index}")).collect();
        repeated.push("t0".to_owned());
        assert_eq!(Tags::parse(&repeated).unwrap().as_slice().len(), TAGS_MAX);
    }

    #[test]
    fn a_chat_list_replaces_the_connection_defaults() {
        let connection = Tags::parse(&input(&["team"])).unwrap();
        let chat = Tags::parse(&input(&["restricted"])).unwrap();
        assert_eq!(Tags::effective(None, &connection), connection);
        assert_eq!(Tags::effective(Some(&chat), &connection), chat);
        let none = Tags::default();
        let sent = Tags::effective(Some(&none), &connection);
        assert!(sent.is_empty());
        assert_eq!(sent.header(), None);
    }
}

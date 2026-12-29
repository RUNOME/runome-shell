//! Turns the marked up text of messages into plain text.

const ENTITIES: [(&str, char); 6] = [
    ("&lt;", '<'),
    ("&gt;", '>'),
    ("&quot;", '"'),
    ("&apos;", '\''),
    ("&#39;", '\''),
    ("&amp;", '&'),
];
const TAGS: [&str; 6] = ["b", "i", "u", "a", "img", "br"];

/// Returns the length of a known tag at the start of the text.
fn tag_length(text: &str) -> Option<usize> {
    let inside = text.strip_prefix('<')?;
    let end = inside.find('>')?;
    let name = inside[..end].trim_start_matches('/');
    let name = name.split([' ', '/']).next()?;
    let is_known = TAGS.iter().any(|tag| tag.eq_ignore_ascii_case(name));
    is_known.then_some(end + "<>".len())
}

/// Removes the tags programs may use and keeps every other character.
pub fn plain(marked_up: &str) -> String {
    let mut plain = String::with_capacity(marked_up.len());
    let mut rest = marked_up;
    while let Some(character) = rest.chars().next() {
        if let Some(length) = tag_length(rest) {
            rest = &rest[length..];
        } else if let Some((entity, meaning)) = ENTITIES.iter().find(|(entity, _)| rest.starts_with(entity)) {
            plain.push(*meaning);
            rest = &rest[entity.len()..];
        } else {
            plain.push(character);
            rest = &rest[character.len_utf8()..];
        }
    }
    plain.trim().to_owned()
}

/// Cuts text that is longer than anyone would read.
pub fn limited(text: &str) -> String {
    const MAX_CHARACTERS: usize = 2000;
    text.chars().take(MAX_CHARACTERS).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_go_and_text_stays() {
        assert_eq!(plain("<b>Ada</b> wrote: <a href=\"x\">look</a>"), "Ada wrote: look");
        assert_eq!(plain("1 < 2 and <3 > ü"), "1 < 2 and <3 > ü");
        assert_eq!(plain("Fish &amp; chips &lt;b&gt;"), "Fish & chips <b>");
        assert_eq!(plain("a <"), "a <");
    }

    #[test]
    fn an_entity_is_read_once() {
        assert_eq!(plain("&amp;lt;"), "&lt;");
    }
}

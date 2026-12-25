//! Quoting a part of a message in the reply to it.

/// What to add to `written`, the reply so far, to quote `selected` in Markdown and go on below.
///
/// `None` when `selected` is not a part of `body`, the message replied to, such as
/// words selected in another message.
#[must_use]
pub fn quote_of(selected: &str, body: &str, written: &str) -> Option<String> {
    let body = letters(body);
    let mut part = String::new();
    for line in selected.trim().lines() {
        let line = line.trim_end();
        if !body.contains(&letters(line)) {
            return None;
        }
        part.push_str(if line.is_empty() { ">" } else { "> " });
        part.push_str(line);
        part.push('\n');
    }
    if part.is_empty() {
        return None;
    }
    let start = if written.is_empty() || written.ends_with('\n') { "" } else { "\n" };
    Some(format!("{start}{part}\n"))
}

/// `text` without spaces and marks: on screen a message has bullets where its text has other
/// marks, or none.
fn letters(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const BODY: &str = "Lunch at one?\n\n- **soup**\n- bread";

    fn quote(selected: &str, written: &str) -> Option<String> {
        quote_of(selected, BODY, written)
    }

    #[test]
    fn a_part_of_the_message_is_quoted_line_by_line() {
        assert_eq!(quote("at one", "").as_deref(), Some("> at one\n\n"));
        assert_eq!(
            quote("Lunch at one?\n\n• soup\n", "").as_deref(),
            Some("> Lunch at one?\n>\n> • soup\n\n")
        );
    }

    #[test]
    fn it_goes_on_a_line_of_its_own_under_what_is_written() {
        assert_eq!(quote("soup", "Yes").as_deref(), Some("\n> soup\n\n"));
        assert_eq!(quote("soup", "Yes\n").as_deref(), Some("> soup\n\n"));
    }

    #[test]
    fn nothing_selected_or_words_of_another_message_quote_nothing() {
        for selected in ["", " \n", "supper", "at one\nsupper"] {
            assert_eq!(quote(selected, ""), None, "{selected:?}");
        }
    }
}

//! The words a reply pill says: whom the reply answers, and the start of their message.

use crate::present::preview;

/// How much of the answered message the pill shows, in characters.
const LABEL_CHARS: usize = 60;

/// What the pill says for a reply to a message from `sender` whose text is `body`.
#[must_use]
pub fn reply_label(sender: &str, body: &str) -> String {
    format!("Replying to {sender}: {}", preview(body, LABEL_CHARS))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_short_reply_names_the_sender_and_the_whole_message() {
        assert_eq!(reply_label("Alice", "lunch?"), "Replying to Alice: lunch?");
    }

    #[test]
    fn a_long_message_is_cut_with_an_ellipsis() {
        let body = "a".repeat(LABEL_CHARS + 10);
        let cut = format!("{}...", "a".repeat(LABEL_CHARS));
        assert_eq!(
            reply_label("Alice", &body),
            format!("Replying to Alice: {cut}")
        );
    }

    #[test]
    fn only_the_first_line_of_a_multi_line_message_is_shown() {
        assert_eq!(
            reply_label("Alice", "lunch?\nbring the bread"),
            "Replying to Alice: lunch?..."
        );
    }
}

//! The SDK reads formatted messages with the vendored `ruma-html`, which bounds what one message
//! can build (vendor/README.md). This fails if the patch entry is ever dropped without a release
//! that does the same.

use matrix_sdk::ruma::html::remove_html_reply_fallback;

#[test]
fn ordinary_markup_is_kept() {
    let html = "<p>one <b>two</b></p><ul><li>three</li></ul>";

    assert_eq!(remove_html_reply_fallback(html), html);
}

#[test]
fn markup_past_the_nesting_limit_is_read_as_text() {
    let html = format!("{}<i>text</i>", "<div>".repeat(300));

    let read = remove_html_reply_fallback(&html);

    assert!(read.contains("text"), "the text is kept: {read}");
    assert!(!read.contains("<i>"), "the markup is not: {read}");
}

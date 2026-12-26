//! The name on the browser's tab.

/// Name the page's tab `title`, unless that is its name already.
pub fn name(title: &str) {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    if document.title() != title {
        document.set_title(title);
    }
}

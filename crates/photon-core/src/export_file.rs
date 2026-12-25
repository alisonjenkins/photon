//! An exported chat as a file: a web page, plain text or JSON.
//!
//! Everything in it was written by other people, so the page escapes it all, holds no script
//! and tells the browser to load nothing.

use std::collections::HashMap;
use std::fmt::Write as _;

use photon_api::export::ExportFormat;
use photon_api::timeline::TrustIssue;
use photon_client::ChatEvent;
use photon_client::Decryption;
use photon_client::ItemContent;
use photon_client::Said;
use photon_text::tr;
use serde::Serialize;

use crate::local_time::Clock;
use crate::present::content_text;
use crate::present::doubt_about;

/// What an encrypted message this device has no key for says.
const UNREADABLE: &str = "This message could not be decrypted.";

/// One message of an export.
#[derive(Clone, PartialEq, Eq, Serialize)]
pub struct Exported {
    pub event_id: String,
    pub sender: String,
    pub name: String,
    /// In milliseconds since the Unix epoch.
    pub sent_ms: u64,
    pub text: String,
    pub edited: bool,
    /// Why its sender is in doubt, in the words the chat has beside it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doubt: Option<&'static str>,
}

/// Gathers messages, newest first, and puts each edit in the place of what it changed.
#[derive(Default)]
pub struct Gathered {
    /// The newest edits met so far, by the message each changes, who wrote it, and whether it
    /// came encrypted. An edit is always newer than its message, so going back it comes first.
    edits: HashMap<(String, String, bool), (ItemContent, Decryption)>,
    messages: Vec<Exported>,
}

impl Gathered {
    /// Take the next older `event`.
    pub fn take(&mut self, event: ChatEvent) {
        let sender = event.sender.user_id;
        let name = event.sender.display_name.unwrap_or_else(|| sender.clone());
        // A name of several lines could pass for a message of someone else.
        let name = name.replace(char::is_control, " ");
        let encrypted = matches!(event.decryption, Decryption::Decrypted { .. });
        let mut edited = false;
        let mut doubt = None;
        let text = match event.said {
            Said::Edit { of, content } => {
                self.edits
                    .entry((of, sender, encrypted))
                    .or_insert((content, event.decryption));
                return;
            }
            Said::Unreadable => tr(UNREADABLE).to_owned(),
            Said::Message(content) => {
                let mut key = (event.event_id.clone(), sender.clone(), true);
                let secret = self.edits.remove(&key);
                key.2 = false;
                // A plain edit of an encrypted message may be the homeserver's.
                let plain = self.edits.remove(&key).filter(|_| !encrypted);
                let edit = secret.or(plain);
                edited = edit.is_some();
                // As in the chat, the doubt is about the words shown.
                let (content, sent) = edit.unwrap_or((content, event.decryption));
                doubt = doubt_about(&sent).map(TrustIssue::label);
                content_text(&content, &name)
            }
        };
        let text = text.replace(|c: char| c.is_control() && c != '\n' && c != '\t', " ");
        self.messages.push(Exported {
            event_id: event.event_id,
            sender,
            name,
            sent_ms: event.timestamp_ms,
            text,
            edited,
            doubt,
        });
    }

    /// How many messages there are so far.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.messages.len()
    }

    /// The messages, oldest first.
    #[must_use]
    pub fn finish(mut self) -> Vec<Exported> {
        self.messages.reverse();
        self.messages
    }
}

/// `messages` of the chat `name` as a file of `format`.
///
/// # Errors
/// When the messages cannot be put in JSON, which strings and numbers always can.
pub fn write(
    format: ExportFormat,
    name: &str,
    messages: &[Exported],
    clock: &Clock,
) -> Result<Vec<u8>, serde_json::Error> {
    // As with a person's name, one of several lines could pass for a message.
    let name = &name.replace(char::is_control, " ");
    match format {
        ExportFormat::Html => Ok(html(name, messages, clock).into_bytes()),
        ExportFormat::Text => Ok(plain(name, messages, clock).into_bytes()),
        ExportFormat::Json => serde_json::to_vec_pretty(&Chat { name, messages }),
    }
}

/// The file's name for the chat `name`.
#[must_use]
pub fn file_name(format: ExportFormat, name: &str) -> String {
    let safe: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || " -_".contains(c) { c } else { '_' })
        .take(60)
        .collect();
    let ending = match format {
        ExportFormat::Html => "html",
        ExportFormat::Text => "txt",
        ExportFormat::Json => "json",
    };
    format!("Chat with {}.{ending}", safe.trim())
}

#[derive(Serialize)]
struct Chat<'a> {
    name: &'a str,
    messages: &'a [Exported],
}

/// Call `each` with every message, and its day when it is the first of that day.
fn by_day(messages: &[Exported], clock: &Clock, mut each: impl FnMut(Option<&str>, &Exported)) {
    let mut last = String::new();
    for message in messages {
        let day = clock.day(message.sent_ms);
        let new = day != last;
        if new {
            last = day;
        }
        each(new.then_some(&last), message);
    }
}

fn plain(name: &str, messages: &[Exported], clock: &Clock) -> String {
    let mut page = format!("{name}\n");
    by_day(messages, clock, |day, message| {
        if let Some(day) = day {
            line(&mut page, format_args!("\n{day}\n\n"));
        }
        let time = clock.time(message.sent_ms);
        // A message of more than one line stays apart from the next.
        let text = message.text.replace('\n', "\n    ");
        let edited = if message.edited { tr!(" (edited)") } else { "" };
        let doubt = message.doubt.map(|doubt| format!(" ({doubt})")).unwrap_or_default();
        line(
            &mut page,
            format_args!("[{time}] {}: {text}{edited}{doubt}\n", message.name),
        );
    });
    page
}

const HEAD: &str = "<!DOCTYPE html>\n<html><head><meta charset=\"utf-8\">\n\
<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; \
style-src 'unsafe-inline'\">\n\
<meta name=\"viewport\" content=\"width=device-width\">\n<style>\n\
body{font:16px/1.5 system-ui,sans-serif;max-width:46rem;margin:2rem auto;padding:0 1rem;\
color:#1c2030;background:#fff}\n\
h2{font-size:1rem;font-weight:600;margin:2rem 0 .5rem;border-bottom:1px solid #ccd;}\n\
p{margin:.4rem 0;white-space:pre-wrap;overflow-wrap:anywhere}\n\
time,small{color:#667;font-size:.85em}\n\
@media(prefers-color-scheme:dark){body{color:#e6e9f2;background:#12151f}h2{border-color:#334}\
time,small{color:#99a}}\n\
</style>\n";

fn html(name: &str, messages: &[Exported], clock: &Clock) -> String {
    let name = escaped(name);
    let mut page = format!("{HEAD}<title>{name}</title></head><body>\n<h1>{name}</h1>\n");
    by_day(messages, clock, |day, message| {
        if let Some(day) = day {
            line(&mut page, format_args!("<h2>{}</h2>\n", escaped(day)));
        }
        let edited = if message.edited {
            " <small>(edited)</small>"
        } else {
            ""
        };
        let doubt = message
            .doubt
            .map(|doubt| format!(" <small>({})</small>", escaped(doubt)))
            .unwrap_or_default();
        line(
            &mut page,
            format_args!(
                "<p><b>{}</b> <time>{}</time>\n{}{edited}{doubt}</p>\n",
                escaped(&message.name),
                escaped(&clock.time(message.sent_ms)),
                escaped(&message.text),
            ),
        );
    });
    page.push_str("</body></html>\n");
    page
}

/// Writing to a `String` cannot fail.
fn line(page: &mut String, words: std::fmt::Arguments<'_>) {
    let _ = page.write_fmt(words);
}

fn escaped(words: &str) -> String {
    let mut safe = String::with_capacity(words.len());
    for c in words.chars() {
        match c {
            '&' => safe.push_str("&amp;"),
            '<' => safe.push_str("&lt;"),
            '>' => safe.push_str("&gt;"),
            '"' => safe.push_str("&quot;"),
            '\'' => safe.push_str("&#39;"),
            c => safe.push(c),
        }
    }
    safe
}

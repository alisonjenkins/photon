//! A text sentence by sentence, several at once.

use std::num::NonZero;
use std::panic::resume_unwind;
use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering;
use std::thread;

use fxtranslate::segment::IcuSegmenter;
use fxtranslate::segment::Segmenter as _;
use fxtranslate::segment::Span;

/// How many sentences are worked on at once at most. Others use the computer too.
const AT_ONCE: usize = 4;

/// `text` with each of its sentences as `put` says it, and all that is between them as it was.
/// `None` once `wanted` says no.
pub fn each(
    text: &str,
    wanted: &(dyn Fn() -> bool + Sync),
    put: &(dyn Fn(&str) -> String + Sync),
) -> Option<String> {
    let spans = spans(text);
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        while wanted() {
            let at = next.fetch_add(1, Ordering::Relaxed);
            let Some(span) = spans.get(at) else { break };
            done.push((at, put(span.of(text))));
        }
        done
    };
    let cores = thread::available_parallelism().map_or(1, NonZero::get);
    let helpers = cores.div_ceil(2).min(AT_ONCE).min(spans.len()).saturating_sub(1);
    let mut done = thread::scope(|scope| {
        // Without a helper the rest do its share.
        let helpers = (0..helpers).filter_map(|_| thread::Builder::new().spawn_scoped(scope, work).ok());
        let helpers: Vec<_> = helpers.collect();
        let mut done = work();
        for helper in helpers {
            done.extend(helper.join().unwrap_or_else(|panic| resume_unwind(panic)));
        }
        done
    });
    if done.len() < spans.len() {
        return None;
    }
    done.sort_unstable_by_key(|(at, _)| *at);
    let mut out = String::with_capacity(text.len());
    let mut rest = 0;
    for (span, (_, said)) in spans.iter().zip(done) {
        out.push_str(text.get(rest..span.start)?);
        out.push_str(&said);
        rest = span.end;
    }
    out.push_str(text.get(rest..)?);
    Some(out)
}

/// Where the sentences of `text` are. A model knows no lines, so none goes over the end of one.
fn spans(text: &str) -> Vec<Span> {
    let sentences = IcuSegmenter::new();
    let mut start = 0_usize;
    let mut spans = Vec::new();
    for line in text.split('\n') {
        spans.extend(sentences.sentences(line).into_iter().map(|span| Span {
            start: start.saturating_add(span.start),
            end: start.saturating_add(span.end),
        }));
        start = start.saturating_add(line.len()).saturating_add(1);
    }
    spans
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_between_sentences_stays_and_so_does_their_order() {
        let text = "  One. Two?\n\nThree\n - Four!  Five.\n";
        let said = each(text, &|| true, &|sentence| format!("<{sentence}>"));
        assert_eq!(said.as_deref(), Some("  <One.> <Two?>\n\n<Three>\n <- Four!>  <Five.>\n"));
        let many = "Yes. ".repeat(200);
        assert_eq!(each(&many, &|| true, &str::to_owned), Some(many));
        assert_eq!(each(" \n", &|| true, &str::to_owned).as_deref(), Some(" \n"));
    }

    #[test]
    fn it_stops_once_it_is_not_wanted() {
        let begun = AtomicUsize::new(0);
        let put = |sentence: &str| {
            begun.fetch_add(1, Ordering::Relaxed);
            sentence.to_owned()
        };
        let wanted = || begun.load(Ordering::Relaxed) < 3;
        assert_eq!(each(&"Yes. ".repeat(200), &wanted, &put), None);
        assert!(begun.into_inner() < 3 + AT_ONCE);
    }
}

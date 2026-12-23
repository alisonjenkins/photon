//! Which parts of a message are words to check.
//!
//! Code, links, names of people and rooms, commands, emoji names, file names and anything with a
//! digit are not, and neither are abbreviations and names in mixed case, such as "NASA" and
//! "GitHub".

use std::ops::Range;

/// Where `text` has words to check, in bytes.
pub fn words(text: &str) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    let mut in_block = false;
    let mut start = 0_usize;
    for line in text.split('\n') {
        if line.trim_start().starts_with("```") {
            in_block = !in_block;
        } else if !in_block {
            line_words(line, start, &mut found);
        }
        start = start.saturating_add(line.len()).saturating_add(1);
    }
    found
}

/// The words of `line`, which starts at byte `start`, leaving out `code`.
fn line_words(line: &str, start: usize, found: &mut Vec<Range<usize>>) {
    let pieces = line.split('`').count();
    let mut at = start;
    for (index, piece) in line.split('`').enumerate() {
        // The last backtick opens no code when there is none to close it.
        let is_code = index % 2 == 1 && index.saturating_add(1) < pieces;
        if !is_code {
            let mut chunk_at = at;
            for chunk in piece.split(char::is_whitespace) {
                if is_prose(chunk) {
                    chunk_words(chunk, chunk_at, found);
                }
                let gap = piece
                    .get(chunk_at.saturating_sub(at).saturating_add(chunk.len())..)
                    .and_then(|rest| rest.chars().next())
                    .map_or(0, char::len_utf8);
                chunk_at = chunk_at.saturating_add(chunk.len()).saturating_add(gap);
            }
        }
        at = at.saturating_add(piece.len()).saturating_add(1);
    }
}

/// Whether `chunk`, which has no space in it, is something other than a link, a name, a command,
/// an emoji's name or a file.
fn is_prose(chunk: &str) -> bool {
    let inner = chunk.trim_matches(|letter: char| !letter.is_alphanumeric());
    let named = chunk.starts_with(['/', '#', '!', '~', '$', '<'])
        || (chunk.starts_with(':') && chunk.trim_end_matches(['.', ',', '!', '?']).ends_with(':'));
    !named
        && !chunk.contains("://")
        && !chunk.contains(['@', '_', '\\', '='])
        && !chunk.contains(|letter: char| letter.is_numeric())
        && !inner.trim_matches('.').contains('.')
}

/// The words of `chunk`, which starts at byte `start`.
fn chunk_words(chunk: &str, start: usize, found: &mut Vec<Range<usize>>) {
    let apart = |letter: char| !letter.is_alphabetic() && !matches!(letter, '\'' | '’');
    let mut at = start;
    for piece in chunk.split_inclusive(apart) {
        let whole = piece.trim_end_matches(apart);
        let word = whole.trim_start_matches(['\'', '’']);
        let from = at.saturating_add(whole.len().saturating_sub(word.len()));
        let word = word.trim_end_matches(['\'', '’']);
        if is_word(word) {
            found.push(from..from.saturating_add(word.len()));
        }
        at = at.saturating_add(piece.len());
    }
}

/// Whether `word` is one a dictionary can judge: of two letters or more, with a capital only at
/// its start.
fn is_word(word: &str) -> bool {
    let mut letters = word.chars();
    letters.next().is_some() && letters.clone().next().is_some() && !letters.any(char::is_uppercase)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<&str> {
        words(text)
            .into_iter()
            .filter_map(|at| text.get(at))
            .collect()
    }

    #[test]
    fn words_are_found_among_spaces_and_marks() {
        assert_eq!(
            found("Héllo,  wörld! (don't) ’tis “it’s” well-known\nand/or a"),
            [
                "Héllo", "wörld", "don't", "tis", "it’s", "well", "known", "and", "or"
            ]
        );
        assert_eq!(found(""), Vec::<&str>::new());
    }

    #[test]
    fn what_is_no_prose_is_left_out() {
        for text in [
            "https://exampel.org/abc",
            "@bobb:example.org",
            "#roomm",
            "/commnd",
            ":smilee:",
            "mian.rs",
            "snake_csae",
            "h4x0r",
            "NASAA GitHubb",
            "bob@exampel.org",
        ] {
            assert_eq!(found(text), Vec::<&str>::new(), "{text}");
        }
        assert_eq!(found("done... ok?"), ["done", "ok"]);
    }

    #[test]
    fn code_is_left_out() {
        assert_eq!(found("run `crago tset` now"), ["run", "now"]);
        assert_eq!(found("a lone ` tick stays"), ["lone", "tick", "stays"]);
        assert_eq!(found("see\n```rust\nlte xz\n```\nthat"), ["see", "that"]);
    }
}

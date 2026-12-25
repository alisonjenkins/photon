//! The files of the models, and where they come from.
//!
//! `models.tsv` lists those that Mozilla released for Firefox on the desktop as of 2026-12-25,
//! from the `db/models.json` beside them: the pair of languages, the kind of file, where it is,
//! how many bytes it has and their SHA-256. They are under the MPL 2.0.

use std::sync::LazyLock;

use crate::language::ENGLISH;

const SERVER: &str = "https://storage.googleapis.com/moz-fx-translations-data--303e-prod-translations-data/models/";

/// What a file is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Model,
    /// The pieces of words of both languages.
    Vocab,
    /// Those of the language read, where the two have not the same.
    FromVocab,
    IntoVocab,
    /// Which pieces are likely, by which it is faster.
    Shortlist,
}

impl Kind {
    const ALL: [Self; 5] = [
        Self::Model,
        Self::Vocab,
        Self::FromVocab,
        Self::IntoVocab,
        Self::Shortlist,
    ];

    const fn name(self) -> &'static str {
        match self {
            Self::Model => "model",
            Self::Vocab => "vocab",
            Self::FromVocab => "from-vocab",
            Self::IntoVocab => "into-vocab",
            Self::Shortlist => "shortlist",
        }
    }
}

/// One file of a model, packed with gzip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelFile {
    pair: &'static str,
    pub kind: Kind,
    path: &'static str,
    pub bytes: u64,
    /// SHA-256 of the packed file, in hexadecimal. A file that differs is never read.
    pub sha256: &'static str,
}

impl ModelFile {
    /// What it is called where it is kept.
    #[must_use]
    pub fn name(&self) -> String {
        format!("{}.{}.gz", self.pair, self.kind.name())
    }

    #[must_use]
    pub fn url(&self) -> String {
        format!("{SERVER}{}", self.path)
    }
}

/// The model from one language into another; one of the two is English.
#[derive(Debug, PartialEq, Eq)]
pub struct Pair {
    pub from: &'static str,
    pub into: &'static str,
    pub files: Vec<ModelFile>,
}

impl Pair {
    pub(crate) fn file(&self, kind: Kind) -> Option<&ModelFile> {
        self.files.iter().find(|file| file.kind == kind)
    }
}

static PAIRS: LazyLock<Vec<Pair>> = LazyLock::new(|| {
    let mut pairs: Vec<Pair> = Vec::new();
    for file in include_str!("models.tsv").lines().filter_map(read) {
        let Some((from, into)) = file.pair.split_once('-') else {
            continue;
        };
        match pairs.last_mut() {
            Some(last) if last.from == from && last.into == into => last.files.push(file),
            _ => pairs.push(Pair {
                from,
                into,
                files: vec![file],
            }),
        }
    }
    pairs
});

fn read(line: &'static str) -> Option<ModelFile> {
    let mut fields = line.split('\t');
    let (pair, kind) = (fields.next()?, fields.next()?);
    Some(ModelFile {
        pair,
        kind: Kind::ALL.into_iter().find(|known| known.name() == kind)?,
        path: fields.next()?,
        bytes: fields.next()?.parse().ok()?,
        sha256: fields.next()?,
    })
}

pub fn pairs() -> &'static [Pair] {
    &PAIRS
}

/// The file called `name`, if it is one of a model.
#[must_use]
pub fn file(name: &str) -> Option<&'static ModelFile> {
    let mut files = pairs().iter().flat_map(|pair| &pair.files);
    files.find(|file| file.name() == name)
}

/// The models that take a text `from` one language `into` another, in turn; none when it
/// cannot be done or they are the same.
#[must_use]
pub fn route(from: &str, into: &str) -> Vec<&'static Pair> {
    if from == into {
        return Vec::new();
    }
    let find = |from: &str, into: &str| {
        let mut all = pairs().iter();
        all.find(|pair| pair.from == from && pair.into == into)
    };
    if let Some(direct) = find(from, into) {
        return vec![direct];
    }
    match (find(from, ENGLISH), find(ENGLISH, into)) {
        (Some(first), Some(second)) => vec![first, second],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_line_of_the_list_is_a_file_and_every_pair_is_whole() {
        let files = pairs().iter().map(|pair| pair.files.len()).sum::<usize>();
        assert_eq!(files, include_str!("models.tsv").lines().count());
        for pair in pairs() {
            let has = |kind| pair.file(kind).is_some();
            let vocab = has(Kind::Vocab) || has(Kind::FromVocab) && has(Kind::IntoVocab);
            assert!(has(Kind::Model) && vocab, "{}-{}", pair.from, pair.into);
            assert!(pair.from == ENGLISH || pair.into == ENGLISH);
            for file in &pair.files {
                assert!(file.sha256.len() == 64 && file.bytes > 0, "{}", file.name());
            }
        }
    }

    #[test]
    fn two_other_languages_go_by_way_of_english() {
        let route = |from, into| -> Vec<_> {
            let pairs = super::route(from, into).into_iter();
            pairs.map(|pair| (pair.from, pair.into)).collect()
        };
        assert_eq!(route("de", "en"), [("de", "en")]);
        assert_eq!(route("de", "fr"), [("de", "en"), ("en", "fr")]);
        assert!(route("de", "de").is_empty());
        assert!(route("de", "tlh").is_empty());
    }
}

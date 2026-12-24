//! Checking spelling through `SpellingApi`, with a small dictionary of its own.
#![cfg(feature = "fake")]
#![allow(clippy::expect_used, clippy::panic, clippy::unwrap_used)]

mod support;

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use photon_api::settings::{Control, Edit, SettingsApi};
use photon_api::spelling::SpellingApi;
use photon_api::{DraftId, RoomId};
use photon_core::FakeCore;
use photon_core::settings::{MemoryStorage, SettingsService, SettingsStorage};
use photon_platform::dictionaries::{Dictionaries, DictionaryFiles};
use support::{block_on, fake_client, fake_core};

const PAGE: &str = "spelling";

/// Dictionaries for `languages`, each with a few words; `own` is the desktop's language.
struct Few {
    languages: Vec<&'static str>,
    own: Option<&'static str>,
    reads: AtomicUsize,
}

impl Few {
    fn new(languages: &[&'static str], own: Option<&'static str>) -> Arc<Self> {
        Arc::new(Self {
            languages: languages.to_vec(),
            own,
            reads: AtomicUsize::new(0),
        })
    }
}

impl Dictionaries for Few {
    fn languages(&self) -> Vec<String> {
        self.languages.iter().map(ToString::to_string).collect()
    }

    fn own_language(&self) -> Option<String> {
        self.own.map(str::to_owned)
    }

    fn read(&self, language: &str) -> io::Result<DictionaryFiles> {
        self.reads.fetch_add(1, Ordering::Relaxed);
        let words = match language {
            "en_GB" => "5\nhello\nthere\nthe\nit's\ncolour\n",
            "de_DE" => "1\nhallo\n",
            _ => return Err(io::ErrorKind::NotFound.into()),
        };
        Ok(DictionaryFiles {
            affixes: "SET UTF-8\nTRY esianrtolcdugmphbyfvkwz\n".to_owned(),
            words: words.to_owned(),
        })
    }
}

fn draft() -> DraftId {
    DraftId::Composer(RoomId::new("!general:example.org"))
}

fn core(dictionaries: &Arc<Few>) -> FakeCore {
    let core = fake_core(&fake_client());
    core.use_dictionaries(Arc::<Few>::clone(dictionaries));
    core
}

fn loaded(dictionaries: &Arc<Few>) -> FakeCore {
    let core = core(dictionaries);
    block_on(core.load_spelling().expect("a dictionary to load"));
    core
}

fn wrong<'a>(core: &FakeCore, text: &'a str) -> Vec<&'a str> {
    core.misspelled(&draft(), text, None)
        .into_iter()
        .map(|at| text.get(at).expect("a range of the text"))
        .collect()
}

fn control(core: &FakeCore, row: &str) -> Option<Control> {
    let settings = core.settings().snapshot();
    let page = settings.pages.iter().find(|page| page.info.id == PAGE)?;
    let row = page.rows.iter().find(|shown| shown.id == row)?;
    Some(row.control.clone())
}

#[test]
fn nothing_is_read_or_marked_until_the_dictionary_is_asked_for() {
    let few = Few::new(&["en_GB"], Some("en_GB"));
    let core = core(&few);
    assert_eq!(wrong(&core, "helo"), Vec::<&str>::new());
    assert_eq!(few.reads.load(Ordering::Relaxed), 0);

    let load = core.load_spelling().expect("a dictionary to load");
    assert!(
        core.load_spelling().is_none(),
        "it was loaded twice at once"
    );
    block_on(load);
    assert!(core.load_spelling().is_none(), "it was loaded again");
    assert_eq!(wrong(&core, "Hello thre, it’s teh COLOUR"), ["thre", "teh"]);
}

#[test]
fn the_word_being_typed_is_not_wrong_yet() {
    let core = loaded(&Few::new(&["en_GB"], Some("en_GB")));
    let one = 0..3;
    assert_eq!(
        core.misspelled(&draft(), "teh thre", Some(8)),
        std::slice::from_ref(&one)
    );
    assert_eq!(
        core.misspelled(&draft(), "teh thre ", Some(9)),
        [0..3, 4..8]
    );
}

#[test]
fn a_misspelled_word_has_corrections_and_a_right_one_none() {
    let core = loaded(&Few::new(&["en_GB"], Some("en_GB")));
    let fixes = block_on(
        core.fix_spelling(&draft(), "oh helo there", 4)
            .expect("a wrong word"),
    );
    assert_eq!(fixes.at, 3..7);
    assert_eq!(&*fixes.word, "helo");
    assert_eq!(fixes.words.first().map(|word| &**word), Some("hello"));
    assert!(core.fix_spelling(&draft(), "oh helo there", 9).is_none());
}

#[test]
fn a_learnt_word_is_right_in_any_case_and_can_be_taken_out() {
    let core = loaded(&Few::new(&["en_GB"], Some("en_GB")));
    core.learn_word("Niri");
    assert_eq!(wrong(&core, "niri Niri helo"), ["helo"]);
    let Some(Control::Text { value, .. }) = control(&core, "words") else {
        panic!("no row of words");
    };
    assert_eq!(value, "niri");

    let words = Edit::Text("photon, , Wayland ".to_owned());
    core.edit_setting(PAGE, "words", words).unwrap();
    assert_eq!(wrong(&core, "niri wayland photon"), ["niri"]);
}

#[test]
fn the_check_can_be_switched_off_and_on() {
    let few = Few::new(&["en_GB"], Some("en_GB"));
    let core = loaded(&few);
    core.edit_setting(PAGE, "check", Edit::Toggle(false))
        .unwrap();
    assert_eq!(wrong(&core, "helo"), Vec::<&str>::new());
    assert!(
        core.load_spelling().is_none(),
        "it loads while switched off"
    );
    core.edit_setting(PAGE, "check", Edit::Toggle(true))
        .unwrap();
    block_on(core.load_spelling().expect("the dictionary was let go"));
    assert_eq!(wrong(&core, "helo"), ["helo"]);
}

#[test]
fn another_language_can_be_picked() {
    let core = loaded(&Few::new(&["de_DE", "en_GB"], Some("en_GB")));
    let Some(Control::Choice { options, selected }) = control(&core, "language") else {
        panic!("no choice of languages");
    };
    assert_eq!(options, ["German (DE)", "English (GB)"]);
    assert_eq!(selected, 1);

    core.edit_setting(PAGE, "language", Edit::Choose(0))
        .unwrap();
    assert_eq!(
        wrong(&core, "hello"),
        Vec::<&str>::new(),
        "judged by the dictionary of another language"
    );
    block_on(core.load_spelling().expect("the other dictionary"));
    assert_eq!(wrong(&core, "hallo hello"), ["hello"]);
    assert!(
        core.edit_setting(PAGE, "language", Edit::Choose(2))
            .is_err()
    );
}

#[test]
fn the_nearest_language_is_used_and_a_strange_one_is_not() {
    let near = core(&Few::new(&["de_DE", "en_GB"], Some("en_AU")));
    assert!(near.load_spelling().is_some());
    // Everything would be misspelled.
    let strange = core(&Few::new(&["de_DE"], Some("fr_FR")));
    assert!(strange.load_spelling().is_none());
}

#[test]
fn without_dictionaries_the_page_says_so() {
    let core = core(&Few::new(&[], Some("en_GB")));
    assert!(core.load_spelling().is_none());
    assert!(control(&core, "none").is_some());
    assert!(control(&core, "check").is_none());
}

#[test]
fn a_dictionary_that_cannot_be_read_is_not_tried_again() {
    let few = Few::new(&["fr_FR"], Some("fr_FR"));
    let core = loaded(&few);
    assert!(core.load_spelling().is_none());
    assert_eq!(few.reads.load(Ordering::Relaxed), 1);
    assert_eq!(wrong(&core, "helo"), Vec::<&str>::new());
}

#[test]
fn what_was_chosen_is_there_at_the_next_start() {
    let storage: Arc<dyn SettingsStorage> = Arc::new(MemoryStorage::default());
    let few = Few::new(&["de_DE", "en_GB"], Some("en_GB"));
    let start = || {
        let settings = SettingsService::new(Arc::clone(&storage), Some("/data".into()), || {});
        let core = fake_core(&fake_client()).with_settings(settings);
        core.use_dictionaries(Arc::<Few>::clone(&few));
        block_on(core.load_spelling().expect("a dictionary to load"));
        core
    };
    let core = start();
    core.edit_setting(PAGE, "language", Edit::Choose(0))
        .unwrap();
    core.learn_word("niri");
    assert_eq!(wrong(&start(), "hallo niri hello"), ["hello"]);
}

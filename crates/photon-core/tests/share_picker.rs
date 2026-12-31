//! Asking which screen or window to share, where no desktop asks it.
#![allow(clippy::expect_used)]

mod support;

use photon_api::share_picker::ShareChoice;
use photon_api::share_picker::ShareChoiceKind;
use photon_api::share_picker::SharePickerApi as _;
use photon_api::share_picker::ShareQuestion;
use photon_core::FakeCore;
use photon_platform::PickError;
use photon_platform::ShareSource;
use photon_platform::SourceChooser;
use support::block_on;
use support::fake_client;
use support::fake_core;

fn screen() -> ShareSource {
    ShareSource::Monitor {
        id: "monitor-1".to_owned(),
        name: "Left".to_owned(),
    }
}

fn window() -> ShareSource {
    ShareSource::Window {
        id: "window-7".to_owned(),
        title: "Notes".to_owned(),
    }
}

fn core_asking_through(chooser: &SourceChooser) -> FakeCore {
    let core = fake_core(&fake_client());
    core.use_source_chooser(chooser.clone());
    core
}

fn open_question(core: &FakeCore) -> ShareQuestion {
    core.share_question().expect("a question is open")
}

#[test]
fn nothing_is_asked_without_a_chooser() {
    let core = fake_core(&fake_client());

    core.choose_share(1, "monitor-1");
    core.cancel_share_question(1);

    assert_eq!(core.share_question(), None);
}

#[test]
fn the_question_lists_what_can_be_shared() {
    let chooser = SourceChooser::default();
    let core = core_asking_through(&chooser);
    assert_eq!(core.share_question(), None);

    let _choice = chooser.ask(vec![screen(), window()]);

    let question = open_question(&core);
    assert_eq!(
        question,
        ShareQuestion {
            id: question.id,
            choices: vec![
                ShareChoice {
                    id: "monitor-1".to_owned(),
                    kind: ShareChoiceKind::Screen,
                    title: "Left".to_owned(),
                },
                ShareChoice {
                    id: "window-7".to_owned(),
                    kind: ShareChoiceKind::Window,
                    title: "Notes".to_owned(),
                },
            ],
        }
    );
}

#[test]
fn the_chosen_source_is_the_one_shared() {
    let chooser = SourceChooser::default();
    let core = core_asking_through(&chooser);
    let choice = chooser.ask(vec![screen(), window()]);

    core.choose_share(open_question(&core).id, "window-7");

    assert_eq!(core.share_question(), None);
    assert_eq!(block_on(choice).expect("a choice"), window());
}

#[test]
fn cancelling_shares_nothing() {
    let chooser = SourceChooser::default();
    let core = core_asking_through(&chooser);
    let choice = chooser.ask(vec![screen()]);

    core.cancel_share_question(open_question(&core).id);

    assert_eq!(core.share_question(), None);
    assert!(matches!(block_on(choice), Err(PickError::Cancelled)));
}

#[test]
fn an_answer_to_an_earlier_question_is_ignored() {
    let chooser = SourceChooser::default();
    let core = core_asking_through(&chooser);
    let _earlier = chooser.ask(vec![screen()]);
    let earlier = open_question(&core).id;
    let _choice = chooser.ask(vec![screen(), window()]);
    let open = open_question(&core);

    core.choose_share(earlier, "monitor-1");
    core.cancel_share_question(earlier);

    assert_eq!(core.share_question(), Some(open));
}

#[test]
fn a_source_that_was_not_listed_is_ignored() {
    let chooser = SourceChooser::default();
    let core = core_asking_through(&chooser);
    let _choice = chooser.ask(vec![screen()]);
    let open = open_question(&core);

    core.choose_share(open.id, "window-7");

    assert_eq!(core.share_question(), Some(open));
}

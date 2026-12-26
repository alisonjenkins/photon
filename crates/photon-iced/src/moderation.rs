//! Someone's place in the room on their profile card: their role, and for a moderator the
//! buttons to change it, remove or ban them (spec 015 US13).
//!
//! The person is the core's ([`photon_api::moderation::ModerationApi`]); this area mirrors them,
//! and holds only the reason being typed. The question for a step takes the card's place, so it
//! is answered where it was asked.

use iced::Element;
use iced::Widget as _;
use iced::widget::{column, row, text};
use photon_api::UserId;
use photon_api::moderation::{ModerationStep, ModerationVm, TimeoutLength};
use photon_text::tr;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// What moderating someone reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ModerationMsg {
    /// The person's place in the room is known; the core has published it.
    Read,
    /// Ask about a step.
    Ask(ModerationStep),
    /// The reason was edited.
    Reason(String),
    /// The user said yes.
    Confirm,
    /// Close the question.
    Drop,
    /// The step ended; the core has published how.
    Done,
    /// Look whether a timeout is over.
    Look,
    /// The core has asked about the timeouts, and published what changed.
    Looked,
}

const REASON_HINT: &str = "Why? (optional, others can read it)";
const CANCEL: &str = "Cancel";
const WORKING: &str = "Asking the server…";

/// The person as the core last published them, and the reason typed so far.
#[derive(Debug, Default)]
pub struct ModerationArea {
    vm: Option<ModerationVm>,
    reason: String,
}

impl ModerationArea {
    /// Take the core's person. The reason goes with the question it was typed for.
    pub fn show(&mut self, vm: Option<&ModerationVm>) {
        let asked = |vm: Option<&ModerationVm>| {
            let vm = vm?;
            Some((vm.user.clone(), vm.asking.as_ref()?.step))
        };
        if asked(self.vm.as_ref()) != asked(vm) {
            self.reason.clear();
        }
        self.vm = vm.cloned();
    }

    /// Keep the reason being typed.
    pub fn type_reason(&mut self, reason: String) {
        self.reason = reason;
    }

    /// The reason typed so far.
    #[must_use]
    pub fn reason(&self) -> &str {
        &self.reason
    }

    /// Whether a step is being asked about.
    #[must_use]
    pub fn is_asking(&self) -> bool {
        self.vm.as_ref().is_some_and(|vm| vm.asking.is_some())
    }

    fn of(&self, user: &UserId) -> Option<&ModerationVm> {
        self.vm.as_ref().filter(|vm| vm.user == *user)
    }

    /// `user`'s role and what may be done about them, for their profile card. `None` until it is
    /// known, and when the card was not opened from a room.
    #[must_use]
    pub fn section(&self, user: &UserId) -> Option<Element<'_, Message>> {
        let vm = self.of(user)?;
        let mut lines = column![
            text(tr!("In {room}", room = vm.room_name)).size(14),
            text(vm.standing.to_string()).size(12)
        ]
        .spacing(4);
        if let Some(until) = &vm.timed_out {
            lines = lines.push(text(tr!("Timed out until {until}", until = until)).size(12).boxed());
        }
        if !vm.steps.is_empty() {
            let buttons = vm.steps.iter().fold(row![].spacing(6), |buttons, &step| {
                buttons.push(focusable_button(
                    text(step.label()).size(12),
                    Message::Moderation(ModerationMsg::Ask(step)),
                ))
            });
            lines = lines.push(buttons.wrap().boxed());
        }
        Some(lines.boxed())
    }

    /// The question about `user`, whom the card calls `name`; `None` while nothing is asked.
    #[must_use]
    pub fn question(&self, user: &UserId, name: &str) -> Option<Element<'_, Message>> {
        let vm = self.of(user)?;
        let asking = vm.asking.as_ref()?;
        let send = |message| Message::Moderation(message);
        let mut lines = column![text(vm.question(asking.step, name)).size(18)].spacing(12);
        if let Some(warning) = asking.warning {
            lines = lines.push(text(warning.text()).boxed());
        }
        if let ModerationStep::TimeOut(asked) = asking.step
            && !asking.busy
        {
            let lengths = TimeoutLength::ALL.into_iter().fold(row![].spacing(6), |row, length| {
                let button = focusable_button(
                    text(length.name()).size(12),
                    send(ModerationMsg::Ask(ModerationStep::TimeOut(length))),
                );
                row.push(if length == asked {
                    button.style(look::primary)
                } else {
                    button.style(look::secondary)
                })
            });
            lines = lines.push(lengths.wrap().boxed());
        }
        if let Some(failure) = &asking.failure {
            lines = lines.push(text(failure.to_string()).boxed());
        }
        if asking.busy {
            lines = lines.push(text(tr(WORKING)).boxed());
            return Some(lines.padding(16).width(360).boxed());
        }
        if asking.step.takes_reason() {
            lines = lines.push(
                text_input(tr(REASON_HINT), &self.reason)
                    .on_input(move |reason| send(ModerationMsg::Reason(reason)))
                    .on_submit(send(ModerationMsg::Confirm))
                    .boxed(),
            );
        }
        let yes = focusable_button(text(asking.step.yes()), send(ModerationMsg::Confirm));
        let yes = match asking.step {
            ModerationStep::TimeOut(_)
            | ModerationStep::Remove
            | ModerationStep::Ban
            | ModerationStep::BanEverywhere
            | ModerationStep::DeleteMessages => yes.style(look::danger),
            _ => yes,
        };
        let no = focusable_button(text(tr(CANCEL)), send(ModerationMsg::Drop));
        lines = lines.push(row![yes, no].spacing(8).boxed());
        Some(lines.padding(16).width(360).boxed())
    }
}

#[cfg(test)]
#[allow(clippy::panic, reason = "a test that panics is a failing test")]
mod tests {
    use std::sync::Arc;

    use iced_test::simulator;
    use photon_api::RoomId;
    use photon_api::moderation::{ModerationAsk, ModerationWarning, RoomRole, RoomStanding};
    use photon_api::rooms::RoomsFailure;

    use super::*;

    fn bob() -> UserId {
        UserId::new("@bob:example.org")
    }

    fn vm(asking: Option<ModerationAsk>) -> ModerationVm {
        ModerationVm {
            room: RoomId::new("!a:example.org"),
            room_name: Arc::from("Books"),
            user: bob(),
            standing: RoomStanding::Role(RoomRole::Member),
            timed_out: None,
            steps: Arc::new([ModerationStep::Remove, ModerationStep::Ban]),
            messages: 0,
            elsewhere: 0,
            asking,
        }
    }

    fn asks(step: ModerationStep) -> ModerationAsk {
        ModerationAsk {
            step,
            warning: None,
            busy: false,
            failure: None,
        }
    }

    fn area(vm: &ModerationVm) -> ModerationArea {
        let mut area = ModerationArea::default();
        area.show(Some(vm));
        area
    }

    fn question_shows(vm: &ModerationVm, words: &str) -> bool {
        let area = area(vm);
        let view = area
            .question(&bob(), "Bob")
            .unwrap_or_else(|| panic!("nothing is asked"));
        simulator(view).find(words).is_ok()
    }

    #[test]
    fn the_section_shows_the_role_and_only_the_steps_on_offer() {
        let area = area(&vm(None));
        let shows = |words: &str| {
            let view = area
                .section(&bob())
                .unwrap_or_else(|| panic!("no section is drawn"));
            simulator(view).find(words).is_ok()
        };
        for words in ["In Books", "Member", "Remove from room", "Ban from room"] {
            assert!(shows(words), "the section does not show {words:?}");
        }
        assert!(!shows("Make admin"));
        assert!(!shows("Lift ban"));
        assert!(area.question(&bob(), "Bob").is_none());
    }

    #[test]
    fn someone_elses_card_shows_none_of_it() {
        let area = area(&vm(Some(asks(ModerationStep::Ban))));
        let carol = UserId::new("@carol:example.org");
        assert!(area.section(&carol).is_none());
        assert!(area.question(&carol, "Carol").is_none());
    }

    #[test]
    fn a_question_says_what_it_costs_and_why_it_failed() {
        let asking = ModerationAsk {
            warning: Some(ModerationWarning::Equals),
            failure: Some(RoomsFailure::SessionEnded),
            ..asks(ModerationStep::SetRole(RoomRole::Admin))
        };
        let vm = vm(Some(asking));
        for words in [
            "Make Bob an admin of Books?",
            ModerationWarning::Equals.text(),
            &RoomsFailure::SessionEnded.to_string(),
            "Change role",
            CANCEL,
        ] {
            assert!(question_shows(&vm, words), "{words:?} is not shown");
        }
    }

    #[test]
    fn a_step_being_done_cannot_be_answered_again() {
        let busy = vm(Some(ModerationAsk {
            busy: true,
            ..asks(ModerationStep::Ban)
        }));
        assert!(question_shows(&busy, WORKING));
        assert!(!question_shows(&busy, "Ban"));
        assert!(!question_shows(&busy, CANCEL));
    }

    #[test]
    fn a_typed_reason_outlives_a_failure_but_not_its_question() {
        let mut area = area(&vm(Some(asks(ModerationStep::Ban))));
        area.type_reason("spam".to_owned());
        area.show(Some(&vm(Some(ModerationAsk {
            failure: Some(RoomsFailure::SessionEnded),
            ..asks(ModerationStep::Ban)
        }))));
        assert_eq!(area.reason(), "spam");
        area.show(Some(&vm(None)));
        assert_eq!(area.reason(), "");
    }
}

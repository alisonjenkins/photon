//! The stage of a call (spec 021 B24): the button beside the line that says where the call
//! stands, and the one in the menu of a person's tile.

use iced::Element;
use iced::Widget as _;
use iced::widget::text;
use photon_api::UserId;
use photon_api::calls::CallVm;
use photon_api::stage::StageVm;
use photon_text::tr;

use crate::call_bar;
use crate::focusable_button::focusable_button;
use crate::icons::Icon;
use crate::look;
use crate::menu;
use crate::shell::Message;
use crate::stage::StageMsg;

/// Gives the call a stage.
pub const SET_UP: &str = "Set up a stage";
/// Takes the stage away.
pub const END: &str = "End the stage";
/// What a listener reads.
pub const LISTENING: &str = "You are listening. Raise your hand to ask to speak.";
/// What a speaker who is no host reads.
pub const SPEAKING: &str = "You are on the stage.";
/// Lets the person with the open menu speak.
pub const LET_SPEAK: &str = "Let them speak";
/// Has the person with the open menu listen again.
pub const HAVE_LISTEN: &str = "Have them listen";

/// The line of the call's menu that gives `call` a `stage` or takes it away, for a host.
pub(crate) fn menu_line<'a>(call: &CallVm, stage: &StageVm) -> Option<Element<'a, Message>> {
    let offered = stage.hosting && (stage.on || would_silence(call, stage));
    let words = if stage.on { tr(END) } else { tr(SET_UP) };
    offered.then(|| menu::line(Icon::Presentation, words, Message::SetStage(!stage.on)))
}

/// What the line of `call` says of its `stage` to a listener or a speaker. A host has it in the
/// menu.
pub(crate) fn beside_status<'a>(call: &CallVm, stage: &StageVm) -> Option<Element<'a, Message>> {
    if !call_bar::is_up(&call.status) || stage.hosting {
        return None;
    }
    let says = if stage.listening { tr(LISTENING) } else { tr(SPEAKING) };
    stage.on.then(|| {
        text(says)
            .size(look::size::SMALL)
            .style(look::quiet_text)
            .boxed()
    })
}

/// Whether a stage could make a difference: not between people who would all be its hosts, as in
/// a chat of two.
fn would_silence(call: &CallVm, stage: &StageVm) -> bool {
    let people = &call.participants;
    people.len() < 2
        || people
            .iter()
            .any(|person| !stage.hosts.contains(&person.user))
}

/// The button that lets `user` speak, or has them listen, as the stage offers.
pub(crate) fn button<'a>(stage: &StageVm, user: &UserId) -> Option<Element<'a, StageMsg>> {
    let speak = stage.offer(user)?;
    let label = if speak { tr(LET_SPEAK) } else { tr(HAVE_LISTEN) };
    let button = focusable_button(
        text(label).size(look::size::SMALL),
        StageMsg::LetSpeak(user.clone(), speak),
    );
    Some(button.padding([4, 8]).style(look::ghost).boxed())
}

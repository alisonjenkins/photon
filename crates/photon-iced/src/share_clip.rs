//! Saving the last moments of the own share as a video (spec 021 B83): the control beside those
//! of the share. What came of the last clip shows on the control itself, so nothing moves.

use std::time::Duration;

use iced::Element;
use photon_api::share_clip::ClipState;
use photon_api::share_clip::ClipVm;
use photon_text::tr;
use photon_text::trn;

use crate::call_bar::CallBarMsg;
use crate::call_bar::Style;
use crate::call_bar::bare;
use crate::call_bar::tip;
use crate::call_bar::worded;
use crate::icons::Icon;
use crate::shell::Message;

/// The control, while the share is kept.
pub fn button<'a>(clip: &ClipVm) -> Option<Element<'a, Message>> {
    let keeps = clip.keeps?;
    let (label, style) = face(clip)?;
    let words = match &clip.last {
        ClipState::Idle => tr!(
            "Save the last {length} of your share to Downloads",
            length = spoken(keeps)
        ),
        ClipState::Saving => "Writing the clip".to_owned(),
        ClipState::Saved { file } => tr!("In Downloads: {file}", file = file),
        ClipState::Failed(why) => why.to_string(),
    };
    let button = if matches!(clip.last, ClipState::Idle) {
        bare(Icon::Scissors, label, CallBarMsg::SaveClip, style)
    } else {
        worded(Icon::Scissors, label, CallBarMsg::SaveClip, style)
    };
    Some(tip(button, words))
}

/// What the control says and looks like. `None` while no share keeps its last moments.
pub fn face(clip: &ClipVm) -> Option<(&'static str, Style)> {
    clip.keeps?;
    Some(match &clip.last {
        ClipState::Idle => (tr!("Save clip"), Style::Quiet),
        ClipState::Saving => (tr!("Saving\u{2026}"), Style::Quiet),
        ClipState::Saved { .. } => (tr!("Clip saved"), Style::On),
        ClipState::Failed(_) => (tr!("Not saved"), Style::Off),
    })
}

/// `length` in words.
fn spoken(length: Duration) -> String {
    match length.as_secs() {
        60 => tr!("minute").to_owned(),
        seconds if seconds > 60 && seconds.is_multiple_of(60) => {
            trn!(seconds.div_euclid(60), "1 minute", "{n} minutes")
        }
        seconds => trn!(seconds, "1 second", "{n} seconds"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_length_reads_as_people_say_it() {
        let said = |seconds| spoken(Duration::from_secs(seconds));
        assert_eq!(said(30), "30 seconds");
        assert_eq!(said(60), "minute");
        assert_eq!(said(90), "90 seconds");
        assert_eq!(said(120), "2 minutes");
    }
}

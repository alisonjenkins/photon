//! Saving the last moments of the own share as a video (spec 021 B83): the control beside those
//! of the share. What came of the last clip shows on the control itself, so nothing moves.

use std::time::Duration;

use iced::Element;
use photon_api::share_clip::ClipState;
use photon_api::share_clip::ClipVm;

use crate::call_bar::CallBarMsg;
use crate::call_bar::Style;
use crate::call_bar::control;
use crate::call_bar::tip;
use crate::icons::Icon;
use crate::shell::Message;

/// The control, while the share is kept.
pub fn button<'a>(clip: &ClipVm) -> Option<Element<'a, Message>> {
    let keeps = clip.keeps?;
    let (label, style, words) = match &clip.last {
        ClipState::Idle => (
            "Save clip",
            Style::Quiet,
            format!("Save the last {} of your share to Downloads", spoken(keeps)),
        ),
        ClipState::Saving => ("Saving\u{2026}", Style::Quiet, "Writing the clip".to_owned()),
        ClipState::Saved { file } => ("Clip saved", Style::On, format!("In Downloads: {file}")),
        ClipState::Failed(why) => ("Not saved", Style::Off, why.to_string()),
    };
    let button = control(Icon::Scissors, label, CallBarMsg::SaveClip, style);
    Some(tip(button, words))
}

/// `length` in words.
fn spoken(length: Duration) -> String {
    match length.as_secs() {
        60 => "minute".to_owned(),
        seconds if seconds > 60 && seconds.is_multiple_of(60) => {
            format!("{} minutes", seconds.div_euclid(60))
        }
        seconds => format!("{seconds} seconds"),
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

//! The button that takes somebody out of the call, in the menu of their tile.

use iced::Element;
use iced::Widget as _;
use iced::widget::text;
use photon_api::UserId;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::stage::StageMsg;

/// How far taking the person with the open menu out of the call has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TakingOut {
    #[default]
    Offered,
    /// Pressed once: one more press does it, so that a slip takes nobody out.
    Sure,
    Asked,
}

impl TakingOut {
    /// What one more press makes of it; whether that press takes the person out.
    pub(crate) const fn press(&mut self) -> bool {
        let sure = matches!(self, Self::Sure);
        *self = match self {
            Self::Offered => Self::Sure,
            Self::Sure | Self::Asked => Self::Asked,
        };
        sure
    }
}

/// The button for `user`, or what became of it.
pub(crate) fn button<'a>(user: &UserId, taking: TakingOut) -> Element<'a, StageMsg> {
    let label = match taking {
        TakingOut::Offered => tr!("Take out of the call"),
        TakingOut::Sure => tr!("Press again to take them out"),
        TakingOut::Asked => {
            return text(tr!("Asked. They leave if they use Photon and you may remove them."))
                .size(look::size::SMALL)
                .style(look::quiet_text)
                .boxed();
        }
    };
    focusable_button(
        text(label).size(look::size::SMALL),
        StageMsg::TakeOut(user.clone()),
    )
    .padding([4, 8])
    .style(look::ghost)
    .boxed()
}

#[cfg(test)]
mod tests {
    use super::TakingOut;

    #[test]
    fn it_takes_two_presses_and_counts_once() {
        let mut taking = TakingOut::default();
        assert!(!taking.press());
        assert!(taking.press());
        assert!(!taking.press());
        assert_eq!(taking, TakingOut::Asked);
    }
}

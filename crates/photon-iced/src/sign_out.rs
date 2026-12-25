//! The sign-out card: asks before signing out, and warns when this device holds the only copy
//! of the keys to its encrypted history.
//!
//! The card is the core's ([`photon_api::session::SessionApi::sign_out_card`]): it decides
//! when a held call must end first, when to stop waiting for it, and whether to warn. This
//! area only mirrors it and draws it; the shell does what each
//! [`SignOutStep`](photon_api::session::SignOutStep) says.

use std::time::Duration;

use iced::widget::{column, container, row, text};
use iced::{Element, Fit, Subscription, Widget as _};
use photon_api::session::{SignOutStage, SignOutVm};
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::shell::Message;

/// What the sign-out card reacts to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignOutMsg {
    /// Open the card, or close it while it still asks: the shortcut.
    Toggle,
    /// The user said yes.
    Confirm,
    /// Close the card and keep the session.
    Keep,
    /// The deadline the core's last wait gave has come.
    Deadline,
}

/// The warning shown while signing out would lose this device's encrypted history.
pub const HISTORY_WARNING: &str = "This device holds the only keys to your encrypted messages. \
Set up recovery first, or that history will be lost.";

/// The card's title for an account.
#[must_use]
pub fn title(user_id: Option<&str>) -> String {
    user_id.map_or_else(
        || tr!("Sign out?").to_owned(),
        |user| tr!("Sign out of {user}?", user = user),
    )
}

/// What the card says it is doing, or the hint while it is still asking.
#[must_use]
pub const fn status_line(stage: SignOutStage) -> &'static str {
    match stage {
        SignOutStage::Asking => tr!("Enter signs out, Escape cancels."),
        SignOutStage::LeavingCall => tr!("Leaving the call…"),
        SignOutStage::SigningOut => tr!("Signing out…"),
    }
}

/// A wake at `wait`, the deadline the core's last wait gave, only while a sign-out waits on a
/// call to end: no standing tick.
pub fn deadline(wait: Option<Duration>) -> Subscription<Message> {
    wait.map_or_else(Subscription::none, |wait| {
        iced::time::every(wait).map(|_| Message::SignOut(SignOutMsg::Deadline))
    })
}

/// The core's sign-out card as it was last published, and the account it signs out of.
#[derive(Debug, Default)]
pub struct SignOutArea {
    card: Option<SignOutVm>,
    user: Option<String>,
}

impl SignOutArea {
    /// Take the core's card: `None` while it is closed.
    pub const fn show(&mut self, card: Option<SignOutVm>) {
        self.card = card;
    }

    /// Take the signed-in account the title names.
    pub fn show_user(&mut self, user: Option<&str>) {
        self.user = user.map(ToOwned::to_owned);
    }

    /// Whether the card is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.card.is_some()
    }

    /// Where the card stands, or `None` while it is closed.
    #[must_use]
    pub fn stage(&self) -> Option<SignOutStage> {
        self.card.map(|card| card.stage)
    }

    /// Whether the card is open and the user can still change their mind.
    #[must_use]
    pub fn is_asking(&self) -> bool {
        self.stage() == Some(SignOutStage::Asking)
    }

    /// The card, or `None` while it is closed. Its buttons show only while it asks: once the
    /// user has said yes, a sign-out under way cannot be taken back.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let card = self.card?;
        let mut lines = column![text(title(self.user.as_deref())).size(18)].spacing(12);
        if card.loses_history {
            lines = lines.push(text(tr(HISTORY_WARNING)).boxed());
        }
        if card.stage == SignOutStage::Asking {
            lines = lines.push(
                row![
                    focusable_button(text(tr!("Sign out")), Message::SignOut(SignOutMsg::Confirm))
                        .style(iced::widget::button::danger),
                    focusable_button(text(tr!("Cancel")), Message::SignOut(SignOutMsg::Keep))
                        .style(crate::look::secondary),
                ]
                .spacing(8)
                .boxed(),
            );
        }
        lines = lines.push(text(status_line(card.stage)).size(12).boxed());
        Some(
            container(lines)
                .padding(16)
                .width(Fit.max(480))
                .style(container::rounded_box)
                .boxed(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_deadline_timer_runs_only_while_waiting() {
        use iced::advanced::subscription::into_recipes;
        assert_eq!(into_recipes(deadline(None)).len(), 0);
        assert_eq!(
            into_recipes(deadline(Some(Duration::from_secs(5)))).len(),
            1
        );
    }

    #[test]
    fn the_title_names_the_account_when_it_is_known() {
        assert_eq!(
            title(Some("@me:example.org")),
            "Sign out of @me:example.org?"
        );
        assert_eq!(title(None), "Sign out?");
    }

    #[test]
    fn the_status_line_says_what_each_stage_is_doing() {
        assert_eq!(
            status_line(SignOutStage::Asking),
            "Enter signs out, Escape cancels."
        );
        assert_eq!(status_line(SignOutStage::LeavingCall), "Leaving the call…");
        assert_eq!(status_line(SignOutStage::SigningOut), "Signing out…");
    }

    #[test]
    fn the_area_follows_the_cards_stage() {
        let mut area = SignOutArea::default();
        assert!(!area.is_open() && !area.is_asking() && area.card().is_none());
        area.show(Some(SignOutVm {
            stage: SignOutStage::LeavingCall,
            loses_history: false,
        }));
        assert!(area.is_open() && !area.is_asking());
        assert_eq!(area.stage(), Some(SignOutStage::LeavingCall));
        area.show(Some(SignOutVm {
            stage: SignOutStage::Asking,
            loses_history: true,
        }));
        assert!(area.is_asking() && area.card().is_some());
    }
}

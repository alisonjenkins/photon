//! [`AccountsApi`](photon_api) for [`Core`].

use std::sync::Arc;

use photon_api::Observable;
use photon_api::accounts::AccountChoice;
use photon_api::accounts::AccountId;
use photon_api::accounts::AccountsApi;
use photon_api::accounts::AccountsVm;
use photon_api::accounts::SwitchRefused;
use photon_api::session::BoxFuture;
use photon_api::session::Session;
use photon_api::session::SessionState;
use photon_api::session::SignedIn;
use photon_api::session::SignedOut;
use photon_api::sounds::SoundId;
use photon_client::NewsKind;
use tracing::Instrument;

use crate::Core;
use crate::client_port::SessionPort;
use crate::runtime::unix_now_ms;
use crate::settings::sections::calls::holds_call;
use crate::notice_words;
use crate::settings::sections::notifications::NotificationPrefs;

impl<P: SessionPort + Clone + Send + Sync + 'static> AccountsApi for Core<P> {
    fn accounts(&self) -> &Observable<AccountsVm> {
        self.accounts.vm()
    }

    fn read_accounts(&self) {
        let can_add = self.port.keeps_several_accounts();
        self.accounts.show(self.port.saved_accounts(), can_add);
        self.account.accounts(can_add);
    }

    fn open_accounts(&self) {
        self.read_accounts();
        self.accounts.set_open(true);
    }

    fn close_accounts(&self) {
        self.accounts.set_open(false);
    }

    fn poll_other_accounts(&self, _: &Session<SignedIn>) -> Option<BoxFuture<()>> {
        let (mut heard, mut rung) = (false, false);
        while let Some(mut news) = self.port.poll_other_account() {
            let said = news.news.said.take();
            let room = news.news.room_name.clone();
            let account = news.account;
            let rings = matches!(news.news.kind, NewsKind::Call { ring: true });
            if let Some(mut notice) = self.accounts.heard(news, unix_now_ms()) {
                if let Some(said) = said {
                    notice_words::say(&self.settings, &mut notice, &said, &room);
                }
                tracing::debug!(account = account.get(), kind = ?notice.kind, "news for an account not in use");
                heard |= self.events.is_heard(&notice);
                // As in the account in use: the room's choice is about its messages.
                rung |= rings;
                self.events.notify_other(account, notice);
            }
        }
        // However many came in at once, one sound.
        if rung {
            self.events.play(SoundId::Ring);
        } else if heard {
            self.events.play(SoundId::Mention);
        }
        let prefs = self.settings.value::<NotificationPrefs>();
        let wanted = prefs.unwrap_or_default().other_accounts;
        let (work, span) = if self.accounts.follow(wanted)? {
            let span = tracing::info_span!("accounts.follow_others");
            (self.port.follow_other_accounts(), span)
        } else {
            let span = tracing::info_span!("accounts.leave_others");
            (self.port.leave_other_accounts(), span)
        };
        Some(Box::pin(work.instrument(span)))
    }

    fn leave_account(
        &self,
        session: Session<SignedIn>,
        next: AccountChoice,
    ) -> Result<BoxFuture<Session<SignedOut>>, Session<SignedIn>> {
        if holds_call(&self.calls.vm().snapshot()) {
            self.accounts.refuse(SwitchRefused::InCall);
            return Err(session);
        }
        let status = self.playing.leave();
        self.let_go_of_account();
        self.accounts.set_open(false);
        // The next account is on its way: no form shows in between.
        self.session.show(SessionState::SigningIn, None);
        let rooms = Arc::clone(&self.rooms);
        let port = self.port.clone();
        Ok(Box::pin(
            async move {
                // The game or music the status tells of is this account's until it goes.
                if let Some(status) = status {
                    status.await;
                }
                if let Err(error) = port.set_account_aside().await {
                    tracing::warn!(%error, "the account in use was not set aside");
                }
                rooms.clear();
                if !port.choose_account(next) {
                    tracing::warn!(
                        ?next,
                        "there is no such account; going back to the last one"
                    );
                }
                session.left()
            }
            .instrument(tracing::info_span!("session.leave_account")),
        ))
    }

    fn choose_account(&self, _session: &Session<SignedOut>, account: AccountId) -> bool {
        self.port.choose_account(AccountChoice::Saved(account))
    }
}

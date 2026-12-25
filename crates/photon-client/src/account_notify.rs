//! The account's push rules for rooms with no choice of their own, and its keywords.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::Weak;

use matrix_sdk::Client;
use matrix_sdk::ruma::push::{
    Action, ConditionalPushRule, EventMatchConditionData, PushCondition, RuleKind,
};
use matrix_sdk::notification_settings::{IsEncrypted, IsOneToOne, NotificationSettings};
use matrix_sdk::ruma::push::PredefinedOverrideRuleId;
use photon_api::account_notify::{AccountNotify, NotifyChange};
use photon_api::room_notify::NotifyMode;
use tokio::sync::OnceCell;

use crate::SignedIn;
use crate::room_notify::{api_mode, sdk_mode};

/// The account's push rules, read once and then kept in step with the homeserver and with
/// what is changed through them. A second reading would lack changes made since the last sync.
#[derive(Debug, Clone, Default)]
pub struct PushRules(Arc<OnceCell<NotificationSettings>>);

impl PushRules {
    async fn of(&self, client: &Client) -> &NotificationSettings {
        self.0.get_or_init(|| client.notification_settings()).await
    }

    /// These rules, for an event handler of the client they belong to. The handler must not keep
    /// them, as they keep the client, and the client keeps the handler.
    pub(crate) fn for_handler(&self) -> HandlerRules {
        HandlerRules(Arc::downgrade(&self.0))
    }
}

/// [`PushRules`] that end with their session.
#[derive(Debug, Clone)]
pub struct HandlerRules(Weak<OnceCell<NotificationSettings>>);

impl HandlerRules {
    /// Whether the user of `client` muted `user`.
    pub async fn mute(&self, client: &Client, user: &str) -> bool {
        let Some(rules) = self.0.upgrade().map(PushRules) else {
            return false;
        };
        let rules = rules.of(client).await.ruleset().await;
        rules
            .override_
            .iter()
            .any(|rule| rule.enabled && mutes(rule) == Some(user))
    }
}

/// A push rule the homeserver did not take.
#[derive(Debug, thiserror::Error)]
#[error("the homeserver did not take the push rule")]
pub struct AccountNotifyError(#[source] matrix_sdk::NotificationSettingsError);

/// The account's notification rules. With `known`, wait until they are no longer that.
pub async fn account_notify(signed_in: &SignedIn, known: Option<AccountNotify>) -> AccountNotify {
    let rules = signed_in.push_rules.of(&signed_in.client).await;
    // Subscribed before the read, so a change between the two is not missed.
    let mut changes = rules.subscribe_to_changes();
    loop {
        let now = read(rules).await;
        if known.as_ref() != Some(&now) {
            return now;
        }
        // Missed changes are changes too, and the rules cannot close while `rules` is held.
        let _ = changes.recv().await;
    }
}

/// Make `change` to the account's notification rules.
///
/// # Errors
/// [`AccountNotifyError`] when the homeserver refuses or cannot be reached.
#[tracing::instrument(name = "account.set_notify", skip_all, fields(session_id = %signed_in.session_id, ?change))]
pub async fn change_account_notify(
    signed_in: &SignedIn,
    change: NotifyChange,
) -> Result<(), AccountNotifyError> {
    let rules = signed_in.push_rules.of(&signed_in.client).await;
    match change {
        NotifyChange::Direct(mode) => set_usual(rules, IsOneToOne::Yes, mode).await,
        NotifyChange::Groups(mode) => set_usual(rules, IsOneToOne::No, mode).await,
        // The older rule for clients that write `@room` in the text only goes with it.
        NotifyChange::Everyone(on) => {
            rules
                .set_push_rule_enabled(
                    matrix_sdk::ruma::push::RuleKind::Override,
                    PredefinedOverrideRuleId::IsRoomMention,
                    on,
                )
                .await
        }
        NotifyChange::AddKeyword(word) => rules.add_keyword(word).await,
        NotifyChange::RemoveKeyword(word) => rules.remove_keyword(&word).await,
        NotifyChange::Person { user, muted } => set_muted(rules, &user, muted).await,
    }
    .map_err(AccountNotifyError)?;
    tracing::info!("account notifications changed");
    Ok(())
}

async fn set_usual(
    rules: &NotificationSettings,
    one_to_one: IsOneToOne,
    mode: NotifyMode,
) -> Result<(), matrix_sdk::NotificationSettingsError> {
    for encrypted in [IsEncrypted::Yes, IsEncrypted::No] {
        rules
            .set_default_room_notification_mode(encrypted, one_to_one, sdk_mode(mode))
            .await?;
    }
    Ok(())
}

/// The person whom `rule` mutes, on or off: it is about everything they send and nothing else.
/// Another client may have made it.
fn mutes(rule: &ConditionalPushRule) -> Option<&str> {
    match rule.conditions.as_slice() {
        [PushCondition::EventMatch(is)] if is.key == "sender" => {
            (!rule.actions.iter().any(Action::should_notify)).then_some(is.pattern.as_str())
        }
        _ => None,
    }
}

async fn muted(rules: &NotificationSettings) -> Vec<String> {
    let rules = rules.ruleset().await.override_;
    let muted: BTreeSet<&str> = rules
        .iter()
        .filter(|rule| rule.enabled)
        .filter_map(mutes)
        .collect();
    muted.into_iter().map(ToOwned::to_owned).collect()
}

/// Mute `user`, or not. The rule comes before a room's own and before mentions. Unmuting turns
/// it off and leaves it, as the SDK offers no way to delete it.
async fn set_muted(
    rules: &NotificationSettings,
    user: &str,
    muted: bool,
) -> Result<(), matrix_sdk::NotificationSettingsError> {
    let known: Vec<String> = rules
        .ruleset()
        .await
        .override_
        .iter()
        .filter(|rule| mutes(rule) == Some(user))
        .map(|rule| rule.rule_id.clone())
        .collect();
    if known.is_empty() && muted {
        let from_them = EventMatchConditionData::new("sender".to_owned(), user.to_owned());
        return rules
            .create_custom_conditional_push_rule(
                // An id cannot hold a slash, which a user id can.
                user.replace('/', "|"),
                RuleKind::Override,
                Vec::new(),
                vec![PushCondition::EventMatch(from_them)],
            )
            .await;
    }
    for rule in known {
        rules
            .set_push_rule_enabled(RuleKind::Override, rule, muted)
            .await?;
    }
    Ok(())
}

async fn read(rules: &NotificationSettings) -> AccountNotify {
    AccountNotify {
        direct: usual(rules, IsOneToOne::Yes).await,
        groups: usual(rules, IsOneToOne::No).await,
        everyone: rules
            .is_push_rule_enabled(
                matrix_sdk::ruma::push::RuleKind::Override,
                PredefinedOverrideRuleId::IsRoomMention,
            )
            .await
            .ok(),
        keywords: rules.enabled_keywords().await.into_iter().collect(),
        muted: muted(rules).await,
    }
}

/// What rooms of this size do, if encrypted and other rooms do the same.
async fn usual(rules: &NotificationSettings, one_to_one: IsOneToOne) -> Option<NotifyMode> {
    let encrypted = rules
        .get_default_room_notification_mode(IsEncrypted::Yes, one_to_one)
        .await;
    let plain = rules
        .get_default_room_notification_mode(IsEncrypted::No, one_to_one)
        .await;
    (encrypted == plain).then(|| api_mode(plain))
}

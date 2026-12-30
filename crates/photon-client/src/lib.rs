#![recursion_limit = "256"]
#![cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
//! Matrix client layer over `matrix-sdk`.
//!
//! The same builder on both targets; only where the store lives differs: a `SQLite` file
//! natively, an `IndexedDB` database in the browser.

use matrix_sdk::encryption::{BackupDownloadStrategy, EncryptionSettings};
use matrix_sdk::{Client, ThreadingSupport};
use matrix_sdk_base::crypto::CollectStrategy;

mod account_news;
mod account_notify;
mod addresses;
mod ask_for_key;
mod attachment;
pub mod auth;
mod authorities;
mod bots;
mod call_alerts;
mod call_lock;
mod call_reactions;
mod call_groups;
mod call_stage;
mod call_trust;
mod call_members;
mod sticky_members;
mod chat_history;
mod connection;
mod create_room;
mod delete;
mod create_space;
mod devices;
mod diff;
mod direct_files;
mod dm;
#[cfg(not(target_arch = "wasm32"))]
mod download;
mod edit_room;
mod edits;
mod error;
mod event_near;
#[cfg(feature = "fake")]
pub mod fake;
mod forum;
mod forward;
mod friends;
mod groups;
mod expired;
mod find_server;
mod http;
mod identity_changes;
pub mod identity_reset;
mod ignore;
mod image_packs;
mod invite_block;
mod invite_user;
mod invites;
mod key_backfill;
mod known_members;
mod leave;
mod legacy_keys;
mod link_preview;
mod listed_calls;
mod link_device;
mod markdown;
mod media;
mod media_previews;
mod mention_names;
mod join;
mod join_requests;
mod keeping;
mod kept_drafts;
mod mentions;
mod moderation;
mod new_devices;
mod notified;
mod own_certificate;
mod pack_changes;
mod people;
mod permalink;
mod polls;
mod origin;
mod pins;
mod planned_calls;
mod presence;
mod profile;
mod proxy;
mod public_rooms;
mod quotes;
mod reacted;
pub mod recovery;
mod removed;
mod room_access;
mod room_extension;
mod room_files;
mod room_info;
mod room_rules;
#[cfg(not(target_arch = "wasm32"))]
pub mod room_keys;
mod room_marks;
mod room_notify;
mod rooms;
mod scheduled;
mod saved;
mod search;
mod send_queue;
mod server_page;
mod stickers;
mod session;
mod session_watch;
mod sign_in_refusal;
mod slow_join;
mod source;
mod space_children;
mod space_rooms;
mod threads;
mod timeline;
mod timeouts;
mod to_device;
mod typing;
mod unread_threads;
mod unsent;
mod unsigned_devices;
mod valid_edit;
pub mod verification;

pub use authorities::{Authorities, AuthoritiesError, Authority};
pub use connection::{CertificateProblem, Connection};
pub use own_certificate::{OwnCertificate, OwnCertificateError};
pub use account_news::{AccountNews, AccountNewsWatch, NewsKind};
pub use account_notify::{
    AccountNotifyError, PushRules, account_notify, change_account_notify,
};
pub use addresses::{
    AddressChange, AddressEdit, AddressError, RoomAddresses, change_addresses, room_addresses,
};
pub use ask_for_key::KeyAsked;
pub use ask_for_key::ask_for_key;
pub use attachment::{content_type, is_image};
pub use auth::{
    CarriedOver, OAuthSignInRequest, PasswordCredentials, PhoneSignInError, PhoneSignInRequest,
    PhoneStep, carry_over_room_keys, retire_ended_session, sign_in_with_oauth,
    sign_in_with_oauth_through, sign_in_with_password, sign_in_with_password_through,
    sign_in_with_phone, sign_in_with_phone_through, sign_out,
};
pub use call_groups::{CallGroups, follow_call_groups, set_call_groups};
pub use call_stage::{CallStage, CallStageError, follow_call_stage, set_call_stage};
pub use call_trust::{CallTrustError, TrustWatch, call_device_trust};
pub use call_reactions::{
    CallReaction, CallReactionError, CallReactionWatch, RaisedHand, lower_hand, raise_hand, raised_hands,
    react_in_call,
};
pub use call_alerts::{
    AnnounceCallError, CallAlert, CallAlerts, CallNotification, DeclineCallError, announce_call,
    decline_call, ring_person, tell_call, RINGS_FOR,
};
pub use call_lock::CallLockError;
pub use call_members::{CallMemberReadError, CallMemberWatch};
pub use chat_history::{ChatEvent, ChatHistoryError, ChatPart, Said, chat_history};
pub use create_room::{CreateRoomError, NewRoom, RoomPrivacy, create_room};
pub use create_space::create_space;
pub use devices::{
    AccountDevice, DeviceSignOut, DeviceTrust, DevicesError, account_devices, rename_device,
    sign_out_devices,
};
pub use diff::{ListDiff, ListMirror, ListUpdates, apply_diffs};
#[cfg(not(target_arch = "wasm32"))]
pub use download::{DownloadError, download};
// What the devices say to each other, for whoever takes it from the port.
pub use photon_matrixrtc::direct_word::DirectStep;
pub use photon_matrixrtc::direct_word::DirectWord;
pub use direct_files::DirectFileError;
pub use direct_files::DirectFileWatch;
pub use direct_files::DirectPeer;
pub use direct_files::HeardDirectWord;
pub use direct_files::address_servers;
pub use direct_files::direct_peer;
pub use dm::{StartDmError, dm_target, start_dm, start_group_dm};
pub use photon_types::CorrelationId;
pub use edit_room::{EditRoomError, RoomEdit, RoomEditPowers, edit_room, picture_type};
pub use edits::MessageVersion;
pub use expired::ForgetExpired;
pub use expired::forget_expired;
pub use find_server::{FindServerError, FoundServer, find_server, find_server_through};
pub use error::{
    ClientError, ListDiffError, OAuthSignInError, OpenBrowserError, PasswordSignInError,
    RecoveryRestoreError, RecoverySetupError, SessionRestoreError, SessionSaveError,
    SessionSignOutError, SignOutError, SyncError, TimelineError, VerificationError,
};
pub use friends::{FriendsError, friends, set_friend};
pub use groups::{
    Group, GroupsError, MOST_IN_GROUP, RoomGroups, groups_event_type, room_groups, set_in_group,
};
pub use http::{CallAccount, CallAccountError, ClientHttp};
pub use identity_changes::{
    AcceptIdentityError, ChangedIdentity, IdentityWatch, accept_identity,
};
pub use ignore::{IgnoreError, ignored_people, set_ignored};
pub use image_packs::ImagePacksError;
pub use image_packs::PackId;
pub use image_packs::RawPack;
pub use image_packs::image_packs;
pub use image_packs::use_pack;
pub use image_packs::used_packs;
pub use invite_block::{InviteBlockError, block_invites, invites_blocked};
pub use invite_user::{InviteUserError, Invited, invite_user};
pub use invites::{InviteError, Inviter, accept_invite, decline_invite, inviter, invites_from};
pub use bots::room_bots;
pub use event_near::{EventNearError, event_near};
pub use leave::{LeaveError, leave_room};
pub use link_preview::{LinkPreviewError, LinkedPage, link_preview};
pub use link_device::{LinkCommand, LinkDeviceError, LinkStep, link_device};
pub use media::{FetchWatch, Media, MediaError, MediaSize, fetch_media, fetch_media_watched};
pub use media_previews::{ShowMedia, ShowMediaError, set_show_media, show_media};
pub use forward::forwarded_content;
pub use key_backfill::MissedKeys;
pub use kept_drafts::{KeptDraftsError, keep_drafts, kept_drafts};
pub use join_requests::JoinRequest;
pub use join::{
    FoundRoom, JoinError, JoinRequests, RoomEntry, ask_to_join, join_room, look_up_room, take_back_request,
};
pub use mentions::{
    CustomEmoji, MembersError, Mention, MentionTarget, MessageStyle, RoomMember, mention_content, room_members,
};
pub use moderation::{
    MemberPowers, Moderation, ModerationError, Standing, banned_members, invited_members,
    may_be_removed_by, member_powers, moderate,
};
pub use new_devices::NewDevice;
pub use new_devices::NewDevicesWatch;
pub use notified::Notified;
pub use notified::NoticeSaid;
pub use notified::Words as NoticeWords;
pub use pack_changes::PackChangeError;
pub use pack_changes::RoomPacks;
pub use pack_changes::room_packs;
pub use pack_changes::set_pack;
pub use pack_changes::upload_emoji;
pub use people::{FindPeopleError, FoundUser, chat_partners, find_people};
pub use permalink::{PermalinkError, event_permalink, room_permalink};
pub use reacted::{Reacted, ReactedWatch};
pub use removed::Removed;
pub use removed::RemovedWatch;
pub use planned_calls::PLANNED_CALL_FIELD;
pub use planned_calls::PlannedCall;
pub use planned_calls::planned_call_content;
pub use planned_calls::planned_call_in;
pub use polls::NewPoll;
pub use polls::Poll;
pub use polls::PollAnswer;
pub use polls::map_poll;
pub use polls::poll_content;
pub use forum::{ForumError, RoomForum, forum_event_type, room_forum, set_forum};
pub use pins::{PinnedMessage, PinnedWords, Pins, PinsError, pins, set_pinned};
pub use presence::{
    BUSY_PRESENCE, BUSY_PRESENCE_FEATURE, OwnPresence, PresenceError, SeenPresence, fetch_presence,
    presence_to_send, set_own_presence,
};
pub use profile::{
    MutualRoomsError, OwnPictureError, ProfileError, RoomNameError, SaveProfileError,
    fetch_profile, mutual_rooms, room_name_of, save_own_profile_field, set_own_picture,
};
pub use proxy::{ProxyAddress, ProxyAddressError, ProxyChoice, ProxyScheme};
pub use public_rooms::{ListedRoom, PublicRoomsError, RoomPage, public_rooms};
pub use recovery::session_verified;
pub use recovery::{
    BackupStatus, EncryptionStatus, OlderHistory, RecoveryKey, RecoveryStatus, StatusWatch,
};
pub use room_files::{RoomFilesError, RoomFilesPart, SentFile, file_of, room_files};
pub use room_info::{RoomDetails, RoomDetailsError, room_details};
pub use room_marks::{RoomMarkError, RoomMarks, RoomTag, mark_room_read, mark_room_unread, mark_unread_from, order_space, place_room, set_own_section, set_room_archived, set_room_tag};
pub use room_rules::RoomLevels;
pub use room_notify::{SetRoomNotifyError, set_room_notify};
pub use rooms::{
    CallMember, ClientCounts, Membership, RoomKind, RoomListUpdates, RoomPowers, RoomSummary,
    RoomVersions, ServerCounts, SyncHandle, SyncStatus, SyncStatusReceiver, UnreadCounts, map_membership,
    map_sync_state,
};
pub use scheduled::KeptScheduledError;
pub use scheduled::RoomText;
pub use scheduled::SendToRoomError;
pub use scheduled::keep_scheduled;
pub use scheduled::kept_scheduled;
pub use scheduled::send_to_room;
pub use saved::{
    DueReminders, KeptReminders, MOST_SAVED, Reminder, SAVED_TYPE, SavedError, SavedMessage, SavedRef, reminders, saved_messages, saved_refs,
    set_reminder, set_saved, take_reminders,
};
#[cfg(not(target_arch = "wasm32"))]
pub use search::{
    ClearIndexError, IndexState, clear_index, index_history, index_state, read_older,
    search_messages,
};
pub use search::KeepBack;
pub use search::SearchMessagesError;
pub use search::search_kept;
pub use search::{Holds, SearchHit, SearchPage, SearchQuery, SearchScope, SearchWords};
pub use send_queue::SendQueueWatch;
pub use sign_in_refusal::SignInRefusal;
pub use source::MessageSource;
pub use server_page::ServerPageError;
pub use server_page::ServerPageFor;
pub use server_page::server_page;
pub use stickers::OutgoingSticker;
pub use stickers::StickerInfo;
pub use session::{AccountSession, AuthKind, SessionMeta, SessionSecrets, SignedIn};
pub use session_watch::{SessionEnded, SessionWatch};
pub use space_children::{
    SpaceChild, SpaceChildEdit, SpaceChildren, SpaceChildrenError, edit_space_child,
    space_children,
};
pub use space_rooms::{SpaceRoomsError, space_rooms};
pub use timeline::MediaDetails;
pub use timeline::Poster;
pub use timeouts::{TIMEOUTS_TYPE, Timeout, end_due_timeouts, timeouts};
pub use timeline::Reactor;
pub use timeline::Reader;
pub use timeline::{
    CallIntent, Decryption, EventItem, EventRef, HistoryVisibility, ItemBody, ItemContent,
    JoinRule, MemberChange, NameChange, QuotedEvent, Reaction, ReplyQuote, RoomChange, SendState,
    Replies, Sender, TimelineHandle, TimelineItem, TimelinePager, TimelineSender, Trust, TrustDoubt, UtdReason, VoiceNote,
    map_content, map_membership_change, map_profile_change, map_room_change, map_send_state,
    map_sent_in_clear, map_timeline_item, map_trust, map_utd_reason,
};
pub use threads::{RoomThread, ThreadMessage, ThreadsError, ThreadsPage, threads};
pub use to_device::{CallKeyFeed, CallKeyInbox, ClientToDevice, FeedGuard};
pub use typing::TypingWatch;
pub use unread_threads::{UnreadThreads, UnreadThreadsWatch};
pub use unsent::SendFailure;
pub use unsigned_devices::UnsignedDevices;
pub use photon_api::verification_ended::CancelReason;
pub use verification::{
    IncomingRequests, StateStream, VerificationHandle, VerificationState, direct_target,
};

/// Where the client keeps its state.
#[cfg(not(target_arch = "wasm32"))]
pub type StoreLocation = std::path::PathBuf;

/// The name of the `IndexedDB` database the client keeps its state in.
#[cfg(target_arch = "wasm32")]
pub type StoreLocation = String;

/// Build a client for `homeserver_url` with its store at `store`.
///
/// # Errors
/// Returns [`ClientError::Build`] when the homeserver URL is invalid or the store cannot be
/// opened.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub async fn build_client(
    homeserver_url: &str,
    store: &StoreLocation,
) -> Result<Client, ClientError> {
    build_client_with_passphrase(homeserver_url, store, None, &Connection::default()).await
}

/// Threads every client is built with.
///
/// Without threading support the SDK's event cache keeps no per-thread store, so a timeline
/// focused on one thread stays empty and the room's timeline cannot leave thread replies out.
/// Thread subscriptions (MSC4306) are off: few homeservers serve them.
#[must_use]
pub(crate) const fn threading_support() -> ThreadingSupport {
    ThreadingSupport::Enabled {
        with_subscriptions: false,
    }
}

/// Encryption settings every client is built with.
///
/// The SDK default (`Manual`) never downloads room keys from the server backup, so a new session that
/// restores from recovery or verifies imports the backup key and then cannot read older history
/// (SC-004). `OneShot` downloads every backed-up room key as soon as the backup key arrives, from
/// secret storage or from `m.secret.send`; the timeline then redecrypts on the keys received.
/// Each open timeline also fetches the key of every message it still cannot decrypt
/// ([`key_backfill`]), which covers a failed download and keys backed up later. The cost is one
/// request for the whole backup, so a very large account restores slowly.
///
/// Cross-signing is bootstrapped at sign-in when the account has none. Without it recovery setup
/// stores no cross-signing secrets, and a restoring session's recovery state stays "incomplete".
#[must_use]
pub(crate) const fn encryption_settings() -> EncryptionSettings {
    EncryptionSettings {
        auto_enable_cross_signing: true,
        backup_download_strategy: BackupDownloadStrategy::OneShot,
        auto_enable_backups: false,
    }
}

/// The most connections each of the SDK's four `SQLite` stores keeps open.
///
/// The SDK default is four per physical core (64 on a 16-core desktop), each with its own
/// page cache, for each of the state, crypto, event cache and media stores. A client syncs
/// from one task, so a few connections are enough.
pub const STORE_CONNECTIONS: usize = 4;

/// Each connection's page cache, in bytes: the SDK's low-memory setting (its default is
/// 2 MB).
pub const STORE_CACHE_BYTES: u32 = 500_000;

/// How large each store's write-ahead journal may stay, in bytes: the SDK's low-memory
/// setting (its default is 10 MB).
pub const STORE_JOURNAL_BYTES: u32 = 2_000_000;

/// How the `SQLite` stores at `store` open: encrypted under `passphrase`, with
/// [`STORE_CONNECTIONS`] connections and [`STORE_CACHE_BYTES`] of cache each.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn store_config(
    store: impl AsRef<std::path::Path>,
    passphrase: Option<&str>,
) -> matrix_sdk::SqliteStoreConfig {
    matrix_sdk::SqliteStoreConfig::new(store)
        .pool_max_size(STORE_CONNECTIONS)
        .cache_size(STORE_CACHE_BYTES)
        .journal_size_limit(STORE_JOURNAL_BYTES)
        .passphrase(passphrase)
}

/// [`build_client`] with the store encrypted under `passphrase` and requests made over
/// `connection`.
#[cfg_attr(
    target_arch = "wasm32",
    allow(
        clippy::future_not_send,
        reason = "matrix-sdk's futures are !Send on wasm32, where everything runs on the one browser thread"
    )
)]
pub(crate) async fn build_client_with_passphrase(
    homeserver_url: &str,
    store: &StoreLocation,
    passphrase: Option<&str>,
    connection: &Connection,
) -> Result<Client, ClientError> {
    // Before the store is opened, so that a connection nobody can make leaves no files behind.
    let builder = proxy::client_builder(connection)?
        .homeserver_url(homeserver_url)
        // Access tokens from an OIDC homeserver expire within minutes; without this the
        // stored refresh token is never used and a restored session ends in `M_UNKNOWN_TOKEN`.
        .handle_refresh_tokens()
        .with_encryption_settings(encryption_settings())
        // A message to someone verified whose identity changed is held back instead of sent.
        // `UnsignedDevices` undoes the other half of this setting.
        .with_room_key_recipient_strategy(CollectStrategy::ErrorOnVerifiedUserProblem)
        .with_threading_support(threading_support());
    #[cfg(not(target_arch = "wasm32"))]
    let builder = builder
        .sqlite_store_with_config_and_cache_path(
            store_config(store, passphrase),
            None::<&std::path::Path>,
        )
        .search_index_store(search::index_store(store, passphrase))
        // What `index_history` reads older messages with; nothing is read without it.
        .with_enable_automatic_back_pagination(true);
    #[cfg(target_arch = "wasm32")]
    let builder = builder.indexeddb_store(store, passphrase);
    builder.build().await.map_err(|source| ClientError::Build {
        homeserver: homeserver_url.to_owned(),
        source,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn stores_keep_a_few_small_connections_whatever_the_core_count() {
        let config = format!("{:?}", store_config("/tmp/store", Some("secret")));

        assert!(
            config.contains(&format!("max_size: {STORE_CONNECTIONS}")),
            "pool not capped: {config}"
        );
        assert!(
            config.contains(&format!("cache_size: {STORE_CACHE_BYTES}")),
            "cache not set: {config}"
        );
        assert!(
            config.contains(&format!("journal_size_limit: {STORE_JOURNAL_BYTES}")),
            "journal not set: {config}"
        );
        assert!(!config.contains("secret"), "the passphrase is printed");
    }

    /// SC-004: with the SDK default a restored session never downloads the backup's room keys.
    /// The behaviour itself (all 20 events readable) is measured by `test-env/measure-us1.py`;
    /// the mock server cannot serve a real encrypted backup, so this pins the setting.
    #[test]
    fn clients_bootstrap_cross_signing_so_recovery_can_complete() {
        assert!(encryption_settings().auto_enable_cross_signing);
    }

    #[test]
    fn clients_keep_threads_apart_without_needing_thread_subscriptions() {
        assert!(matches!(
            threading_support(),
            ThreadingSupport::Enabled {
                with_subscriptions: false
            }
        ));
    }

    /// The whole backup downloads when the backup key arrives; [`key_backfill`] fills the gaps.
    #[test]
    fn clients_download_every_backed_up_room_key_once_the_backup_key_arrives() {
        assert_eq!(
            encryption_settings().backup_download_strategy,
            BackupDownloadStrategy::OneShot
        );
    }
}

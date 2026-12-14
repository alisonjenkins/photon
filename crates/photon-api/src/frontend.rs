//! What every GUI implements (contracts/frontend.md).
//!
//! Rules, checked by `scripts/check-view-traits.sh`:
//!
//! - No method of a `*View` trait has a default body; `const SUPPORTED` is the one allowed
//!   default. A default would let a GUI skip a feature without saying so.
//! - A GUI opts out of an area only by naming [`Unsupported`] with a [`Reason`].

use std::fmt;
use std::marker::PhantomData;

/// Why a GUI does not draw an area. Greppable, reviewable, zero-sized.
pub trait Reason {
    /// A sentence for logs and diagnostics.
    const WHY: &'static str;
}

/// The area has not been moved behind the contract yet (spec 016 migration).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NotYetMoved;
impl Reason for NotYetMoved {
    const WHY: &'static str = "this area has not moved behind the frontend contract yet";
}

/// The GUI has not built this area yet (the iced spike).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NotYetBuilt;
impl Reason for NotYetBuilt {
    const WHY: &'static str = "this GUI has not built this area yet";
}

/// The platform cannot capture the screen or camera.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NoCaptureOnPlatform;
impl Reason for NoCaptureOnPlatform {
    const WHY: &'static str = "this platform has no capture device access";
}

/// The explicit opt-out: implements every `*View` trait with `SUPPORTED = false`.
pub struct Unsupported<R: Reason>(PhantomData<fn() -> R>);

impl<R: Reason> Unsupported<R> {
    #[must_use]
    pub const fn new() -> Self {
        Self(PhantomData)
    }

    /// Why this area is not drawn.
    #[must_use]
    pub const fn why(&self) -> &'static str {
        R::WHY
    }
}

impl<R: Reason> Default for Unsupported<R> {
    fn default() -> Self {
        Self::new()
    }
}

impl<R: Reason> Clone for Unsupported<R> {
    fn clone(&self) -> Self {
        Self::new()
    }
}

impl<R: Reason> fmt::Debug for Unsupported<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Unsupported({})", R::WHY)
    }
}

macro_rules! view_traits {
    ($($(#[$doc:meta])* $name:ident),+ $(,)?) => {$(
        $(#[$doc])*
        pub trait $name {
            /// False only on [`Unsupported`]; the core hides the feature when it is false.
            const SUPPORTED: bool = true;
        }

        impl<R: Reason> $name for Unsupported<R> {
            const SUPPORTED: bool = false;
        }
    )+};
}

view_traits!(
    /// Sign-in screen.
    SignInView,
    /// The room list.
    RoomListView,
    /// The open room's timeline.
    TimelineView,
    /// The message composer.
    ComposerView,
    /// Verification and recovery.
    EncryptionView,
    /// An ongoing call.
    CallView,
    /// Screen share prompts and status.
    ScreenShareView,
    /// Settings pages.
    SettingsView,
    /// Desktop or in-app notifications.
    NotificationView,
    /// Key bindings.
    KeymapView,
);

/// One GUI: an implementation of every view. Each associated type is a real view or
/// `Unsupported<SomeReason>`.
pub trait Frontend {
    type SignIn: SignInView;
    type RoomList: RoomListView;
    type Timeline: TimelineView;
    type Composer: ComposerView;
    type Encryption: EncryptionView;
    type Call: CallView;
    type ScreenShare: ScreenShareView;
    type Settings: SettingsView;
    type Notifications: NotificationView;
    type Keymap: KeymapView;

    fn sign_in(&mut self) -> &mut Self::SignIn;
    fn room_list(&mut self) -> &mut Self::RoomList;
    fn timeline(&mut self) -> &mut Self::Timeline;
    fn composer(&mut self) -> &mut Self::Composer;
    fn encryption(&mut self) -> &mut Self::Encryption;
    fn call(&mut self) -> &mut Self::Call;
    fn screen_share(&mut self) -> &mut Self::ScreenShare;
    fn settings(&mut self) -> &mut Self::Settings;
    fn notifications(&mut self) -> &mut Self::Notifications;
    fn keymap(&mut self) -> &mut Self::Keymap;
}

#[cfg(test)]
mod tests {
    use super::*;

    struct RealCall;
    impl CallView for RealCall {}

    #[test]
    fn a_real_view_is_supported_by_default() {
        assert!(call_supported::<RealCall>());
    }

    #[test]
    fn unsupported_is_not_supported_for_every_view() {
        type U = Unsupported<NotYetBuilt>;
        let all = [
            <U as SignInView>::SUPPORTED,
            <U as RoomListView>::SUPPORTED,
            <U as TimelineView>::SUPPORTED,
            <U as ComposerView>::SUPPORTED,
            <U as EncryptionView>::SUPPORTED,
            <U as CallView>::SUPPORTED,
            <U as ScreenShareView>::SUPPORTED,
            <U as SettingsView>::SUPPORTED,
            <U as NotificationView>::SUPPORTED,
            <U as KeymapView>::SUPPORTED,
        ];
        assert!(all.iter().all(|supported| !supported), "{all:?}");
    }

    #[test]
    fn unsupported_names_its_reason_and_costs_nothing() {
        assert_eq!(Unsupported::<NotYetMoved>::new().why(), NotYetMoved::WHY);
        assert_eq!(size_of::<Unsupported<NoCaptureOnPlatform>>(), 0);
        assert!(format!("{:?}", Unsupported::<NotYetBuilt>::new()).contains(NotYetBuilt::WHY));
    }

    struct Gui {
        call: RealCall,
        rest: Unsupported<NotYetBuilt>,
    }

    macro_rules! unsupported_accessors {
        ($($method:ident: $assoc:ident),+) => {$(
            fn $method(&mut self) -> &mut Self::$assoc {
                &mut self.rest
            }
        )+};
    }

    impl Frontend for Gui {
        type SignIn = Unsupported<NotYetBuilt>;
        type RoomList = Unsupported<NotYetBuilt>;
        type Timeline = Unsupported<NotYetBuilt>;
        type Composer = Unsupported<NotYetBuilt>;
        type Encryption = Unsupported<NotYetBuilt>;
        type Call = RealCall;
        type ScreenShare = Unsupported<NotYetBuilt>;
        type Settings = Unsupported<NotYetBuilt>;
        type Notifications = Unsupported<NotYetBuilt>;
        type Keymap = Unsupported<NotYetBuilt>;

        unsupported_accessors!(
            sign_in: SignIn,
            room_list: RoomList,
            timeline: Timeline,
            composer: Composer,
            encryption: Encryption,
            screen_share: ScreenShare,
            settings: Settings,
            notifications: Notifications,
            keymap: Keymap
        );

        fn call(&mut self) -> &mut RealCall {
            &mut self.call
        }
    }

    fn call_supported<V: CallView>() -> bool {
        V::SUPPORTED
    }

    fn sign_in_supported<F: Frontend>(_: &F) -> bool {
        <F::SignIn as SignInView>::SUPPORTED
    }

    #[test]
    fn a_frontend_can_mix_real_and_unsupported_views() {
        let mut gui = Gui { call: RealCall, rest: Unsupported::new() };
        assert!(call_supported::<<Gui as Frontend>::Call>());
        let _ = gui.sign_in();
        let _ = gui.call();
        assert!(!sign_in_supported(&gui));
    }
}

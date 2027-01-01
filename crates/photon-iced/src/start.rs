//! Opens the app's window over a core that is already built, for the desktop program and the
//! Android one alike.

use std::sync::Arc;
use std::time::Duration;

use iced::{Subscription, Task};
use photon_api::PhotonCore;
use photon_api::session::{Session, SignedOut};

use crate::alerts::Alerts;
use crate::asked::Asks;
use crate::diagnostics::Diagnostics;
use crate::phone::Phone;
use crate::shell::{Handoff, Message, Shell};

/// Builds the first shell, and the task it starts with, from the signed-out session.
pub type FirstShell<C> = fn(Arc<C>, Session<SignedOut>) -> (Shell<C>, Task<Message>);

/// `shell` telling the desktop's screen reader what the windows show, while one runs.
#[cfg(target_os = "linux")]
fn with_screen_reader<C: PhotonCore>(shell: Shell<C>) -> Shell<C> {
    let asks = crate::spoken::ReaderAsks::default();
    let heard = asks.clone();
    let way = photon_native::screen_reader::connect(Arc::new(move |asked| heard.ask(asked)));
    shell.with_screen_reader(way, asks)
}

/// What the program knows before the window opens.
#[derive(Clone, Debug, Default)]
pub struct Opening {
    /// Close again after this long.
    pub exit_after: Option<Duration>,
    /// Where this run sends telemetry, for the page that says so.
    pub telemetry: Option<String>,
    /// What "Save diagnostics" writes.
    pub diagnostics: Diagnostics,
    /// The phone the app runs on; `None` on a desktop.
    pub phone: Option<Phone>,
}

/// Open the window over `core` and stay until it closes.
///
/// `first` builds the first shell from the signed-out session. It shows notices and plays
/// sounds through `alerts`, and does what `asks` gets.
///
/// # Errors
///
/// When the window or its graphics cannot start.
pub fn run<C>(
    opening: Opening,
    core: Arc<C>,
    signed_out: Session<SignedOut>,
    alerts: Alerts,
    asks: Asks,
    first: FirstShell<C>,
) -> iced::Result
where
    C: PhotonCore + 'static,
{
    // The telemetry settings page says where this run sends telemetry, or how to send it.
    core.show_telemetry(opening.telemetry.as_deref());
    // iced boots the app once; the session goes to that first shell.
    let signed_out = Handoff::new(signed_out);
    let alerts = Handoff::new(alerts);
    // The desktop says when the person goes idle; the first shell tells the core.
    let idle = Handoff::new(
        photon_native::idle::os_idle_watch().and_then(|watch| photon_native::idle::follow(&*watch)),
    );
    let Opening {
        exit_after,
        diagnostics,
        phone,
        ..
    } = opening;
    crate::fonts::set_up(phone.as_ref().and_then(Phone::emoji));
    iced::daemon(
        move || {
            let (shell, task) = signed_out.take().map_or_else(
                || (Shell::without_session(Arc::clone(&core)), Task::none()),
                |session| first(Arc::clone(&core), session),
            );
            let mut shell = crate::assembly::with_saved_panels(shell)
                .with_asks(asks.clone())
                .with_diagnostics(diagnostics.clone());
            if let Some(idle) = idle.take().flatten() {
                shell = shell.with_idle(move || idle.take());
            }
            if let Some(phone) = phone.clone() {
                shell = shell.with_phone(phone);
            }
            #[cfg(target_os = "linux")]
            let mut shell = with_screen_reader(shell);
            // A daemon opens no window of its own.
            let open = shell.open_main();
            let task = Task::batch([task, open]);
            match alerts.take() {
                Some(alerts) => (shell.with_alerts(alerts), task),
                None => (shell, task),
            }
        },
        Shell::update,
        Shell::view_of,
    )
    .title(Shell::title)
    .scale_factor(|shell, _| shell.scale_factor())
    .theme(|shell: &Shell<_>, _| shell.theme())
    .style(|_, theme| crate::look::window(theme))
    .subscription(move |shell| {
        let wakes = shell.subscription();
        match exit_after {
            Some(after) => {
                Subscription::batch([wakes, iced::time::every(after).map(|_| Message::Quit)])
            }
            None => wakes,
        }
    })
    .run()
}

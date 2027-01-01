//! Photon's Android app: what the system's `NativeActivity` starts.
//!
//! All of the app is photon-iced; this gives it the activity and the app's own folders. What it
//! writes to the standard error output is in `adb logcat -s RustStdoutStderr`.
#![cfg(target_os = "android")]

#[cfg(not(feature = "fake"))]
mod call;
mod folders;
mod phone;

use std::sync::Arc;

use iced_winit::android::AndroidApp;
use photon_iced::asked::Asks;
use photon_iced::shell::Shell;
use photon_iced::start::{self, Opening};

/// Called on a thread of its own once the system has made the activity.
// The one function of this name in the library, as `android-activity` asks.
#[allow(unsafe_code)]
#[unsafe(no_mangle)]
extern "Rust" fn android_main(app: AndroidApp) {
    if let Some(data) = app.internal_data_path() {
        folders::use_own(&data);
    }
    folders::trust_the_systems_authorities();
    // Kept for the whole run: dropping it stops the log.
    let logging = photon_iced::logging::start();
    tracing::info!(data = ?app.internal_data_path(), "starting photon on android");
    // SAFETY: `app` keeps both for as long as the process runs.
    let kept =
        unsafe { photon_native::phone::set_activity(app.vm_as_ptr(), app.activity_as_ptr()) };
    if let Err(error) = kept {
        tracing::error!(%error, "the app cannot ask the phone for anything");
    }
    let phone = phone::of(&app);
    iced_winit::android::set_app(app, photon_native::phone::is_over);
    let opening = Opening {
        exit_after: None,
        telemetry: logging.endpoint().map(str::to_owned),
        diagnostics: logging.diagnostics(),
        phone: Some(phone),
    };
    show(opening);
    drop(logging);
    leave();
}

/// The app over the account the person signs in to.
#[cfg(not(feature = "fake"))]
fn show(opening: Opening) {
    // Runs calls and the network watch; it outlives the window.
    let executor = match photon_core::runtime::Executor::new() {
        Ok(executor) => executor,
        Err(error) => {
            tracing::error!(%error, "the async runtime did not start");
            return;
        }
    };
    let account = match photon_iced::platform::open(&executor) {
        Ok(account) => account,
        Err(error) => {
            tracing::error!(%error, "the account did not open");
            return;
        }
    };
    let photon_iced::platform::RealAccount {
        core,
        signed_out,
        alerts,
        ..
    } = account;
    call::use_phone(&core);
    let last = Arc::clone(&core);
    let ran = start::run(
        opening,
        core,
        signed_out,
        alerts,
        Asks::default(),
        Shell::restoring,
    );
    if let Err(error) = ran {
        tracing::error!(%error, "the window failed");
    }
    last.let_other_apps_be();
    if let Some(leaving) = last.stop_playing() {
        executor.finish(leaving);
    }
}

/// The app over the in-memory back-end.
#[cfg(feature = "fake")]
fn show(opening: Opening) {
    use photon_client::fake::FakeClient;
    use photon_core::{Core, FakePort};

    let (core, signed_out) = Core::new(FakePort::new(FakeClient::new()));
    photon_iced::assembly::use_files_and_clips(&core);
    let ran = start::run(
        opening,
        Arc::new(core),
        signed_out,
        photon_iced::alerts::Alerts::default(),
        Asks::default(),
        |core, session| (Shell::new(core, session), iced::Task::none()),
    );
    if let Err(error) = ran {
        tracing::error!(%error, "the window failed");
    }
}

/// End the process: the system would otherwise keep it and start the next activity in it, where
/// winit refuses to make a second event loop.
///
/// Not `std::process::exit`: that tears down the C++ libraries' globals while other threads still
/// use them, which aborts.
#[allow(unsafe_code)]
fn leave() -> ! {
    // SAFETY: takes no pointer and is allowed from any thread.
    unsafe { libc::_exit(0) }
}

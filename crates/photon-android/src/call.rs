//! What a call needs of the phone: to go on while the phone is locked, and a screen that stays
//! on.

use std::sync::Arc;

use iced_winit::android::AndroidApp;
use iced_winit::winit::platform::android::activity::WindowManagerFlags;
use photon_iced::platform::RealCore;
use photon_platform::awake::StayAwake;
use photon_platform::call_hold::HoldCall;

/// Lets calls of `core` use the phone.
pub fn use_phone(core: &Arc<RealCore>) {
    core.use_call_hold(Arc::new(Service));
    if let Some(app) = iced_winit::android::app() {
        core.use_stay_awake(Arc::new(Screen(app.clone())));
    }
    let core = Arc::clone(core);
    iced_winit::android::on_front(move |in_front| {
        core.set_in_front(in_front);
        if in_front {
            // The system grants a service the microphone only from the front of the screen.
            photon_native::call_service::renew();
        }
    });
}

/// The service that keeps a call going.
struct Service;

impl HoldCall for Service {
    fn set_in_call(&self, in_call: bool) {
        photon_native::call_service::set_in_call(in_call);
    }
}

/// The screen Photon is shown on.
struct Screen(AndroidApp);

impl StayAwake for Screen {
    fn set(&self, awake: bool) {
        let keep_on = WindowManagerFlags::KEEP_SCREEN_ON;
        let none = WindowManagerFlags::empty();
        let (add, remove) = if awake { (keep_on, none) } else { (none, keep_on) };
        self.0.set_window_flags(add, remove);
    }
}

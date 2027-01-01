//! The busiest call bar a phone can have to show, and what must hold of it in any language.

use std::sync::Arc;
use std::time::Duration;

use iced::{Element, Fill, Size, Widget as _};
use photon_api::Millis;
use photon_api::call_reactions::CallReactionsVm;
use photon_api::calls::{CallStatus, CallVm, MicrophoneTrouble};
use photon_api::camera_effects::{CameraEffect, CameraEffectPrefs, CameraEffectVm};
use photon_api::captions::{Captions, CaptionsVm};
use photon_api::keymap::KeymapVm;
use photon_api::recording::{Recording, RecordingVm};
use photon_api::share::{ShareFlow, ShareVm, SharedAudio, SharedVideo};
use photon_api::share_clip::ClipVm;
use photon_api::share_cut::ShareCut;
use photon_api::voice::{VoicePrefs, VoiceStages, VoiceVm};
use photon_iced::call_bar::{self, BarMenu};
use photon_iced::shell::Message;
use photon_platform::screen_reader::{Part, Role};
use photon_text::tr;

use crate::support::keyboard::Keyboard;

const WIDTHS: [f32; 2] = [360.0, 411.0];
const HEIGHT: f32 = 850.0;
const MENUS: [BarMenu; 9] = [
    BarMenu::More,
    BarMenu::Background,
    BarMenu::Microphone,
    BarMenu::Reactions,
    BarMenu::SecondDevice,
    BarMenu::Share,
    BarMenu::Soundboard,
    BarMenu::Captions,
    BarMenu::Recording,
];

/// A call with all the bar has to warn of and to end.
pub fn busy() -> CallVm {
    CallVm {
        status: CallStatus::Connected,
        microphone_trouble: Some(MicrophoneTrouble::Noisy),
        local_share: Some(ShareVm {
            video: SharedVideo::Monitor { name: Arc::from("DP-1") },
            audio: SharedAudio::SystemMix,
            follow_active_tab: false,
            transcoded: false,
            audio_can_change: true,
            cut: ShareCut::default(),
            flow: ShareFlow::Running,
        }),
        ..CallVm::default()
    }
}

/// The bar of `call` at the foot of a window, with everything a core can offer on offer.
pub fn bar(call: &CallVm, menu: Option<BarMenu>, recording: Recording) -> Element<'static, Message> {
    let camera = CameraEffectVm {
        prefs: CameraEffectPrefs::default(),
        in_effect: CameraEffect::Off,
        upstream: None,
        running: None,
        backgrounds: Arc::from([]),
    };
    let voice = VoiceVm {
        prefs: VoicePrefs::default(),
        in_effect: VoiceStages::default(),
        upstream: None,
        added_delay: Millis(10),
        level: None,
        failed_stage: None,
        testing: false,
        talking: false,
    };
    let captions = CaptionsVm { offered: true, captions: Captions::Off, ..CaptionsVm::default() };
    let view = call_bar::on_phone(
        call,
        None,
        Some(&voice),
        Some(&camera),
        &CallReactionsVm::default(),
        (
            &RecordingVm { offered: true, recording },
            &captions,
            &ClipVm { keeps: Some(Duration::from_secs(30)), ..ClipVm::default() },
        ),
        menu,
        &KeymapVm::default(),
        |_| "",
    );
    iced::widget::container(view).width(Fill).height(Fill).align_bottom(Fill).boxed()
}

pub fn parts(view: Element<'_, Message>, width: f32) -> Vec<Part> {
    let screens = Keyboard::new().read_at(Size::new(width, HEIGHT), view);
    screens.into_iter().flat_map(|screen| screen.parts).collect()
}

/// Every control and every word of a busy bar is inside a phone's window, whichever menu is
/// open, and the ones to press in a hurry share one row.
pub fn fits() {
    let call = busy();
    for width in WIDTHS {
        for menu in std::iter::once(None).chain(MENUS.map(Some)) {
            let parts = parts(bar(&call, menu, Recording::On), width);
            for part in &parts {
                let place = part.place;
                assert!(
                    place.left >= 0.0 && place.left + place.width <= width,
                    "{:?} is cut off at {width} with {menu:?} open: {place:?}",
                    part.name
                );
            }
            let leave = button(&parts, tr!("Leave"));
            let bottom = leave.place.top + leave.place.height;
            assert!(bottom <= HEIGHT, "Leave is off the window at {width} with {menu:?} open");
            let row = parts
                .iter()
                .filter(|part| part.role == Role::Button && same(part.place.top, leave.place.top))
                .count();
            assert_eq!(row, 5, "the row is not one row at {width} with {menu:?} open");
        }
    }
}

/// What the user has going and what is wrong shows with the sheet closed.
pub fn warns() {
    for width in WIDTHS {
        let parts = parts(bar(&busy(), None, Recording::On), width);
        let names: Vec<&str> = parts.iter().map(|part| part.name.as_str()).collect();
        for words in [tr!("Stop recording"), tr!("Stop sharing")] {
            assert!(names.contains(&words), "no {words:?} at {width}: {names:?}");
        }
    }
}

fn button<'a>(parts: &'a [Part], name: &str) -> &'a Part {
    parts
        .iter()
        .find(|part| part.role == Role::Button && part.name == name)
        .unwrap_or_else(|| panic!("no {name:?} button: {parts:?}"))
}

fn same(one: f32, other: f32) -> bool {
    (one - other).abs() < 0.5
}

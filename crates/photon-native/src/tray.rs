//! The icon in the desktop's tray, over the `StatusNotifierItem` protocol that KDE, waybar and
//! GNOME's extension show.
//!
//! One thread talks to the tray, started with the first icon, and sleeps between changes. The
//! icon is drawn here, so there is no file to install.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};

use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::StandardItem;
use ksni::{Error, Icon, MenuItem, ToolTip};
use photon_platform::tray::{OnTrayPress, Tray, TrayPress, TrayState};
use photon_text::tr;

/// The icon's sizes; the tray picks the nearest and scales it.
const SIZES: [u16; 3] = [22, 32, 64];

/// The tray of the user's desktop session.
#[derive(Default)]
pub struct DesktopTray {
    pressed: Mutex<Option<OnTrayPress>>,
    visible: Arc<AtomicBool>,
    work: Mutex<Option<mpsc::Sender<Option<TrayState>>>>,
}

impl std::fmt::Debug for DesktopTray {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DesktopTray").finish_non_exhaustive()
    }
}

impl Tray for DesktopTray {
    fn listen(&self, pressed: OnTrayPress) {
        *self.pressed.lock().unwrap_or_else(PoisonError::into_inner) = Some(pressed);
    }

    fn show(&self, state: TrayState) {
        self.tell(Some(state));
    }

    fn hide(&self) {
        self.visible.store(false, Ordering::SeqCst);
        self.tell(None);
    }

    fn is_visible(&self) -> bool {
        self.visible.load(Ordering::SeqCst)
    }
}

impl DesktopTray {
    fn tell(&self, state: Option<TrayState>) {
        let mut work = self.work.lock().unwrap_or_else(PoisonError::into_inner);
        if work.is_none() {
            if state.is_none() {
                return;
            }
            let (sender, inbox) = mpsc::channel();
            let pressed = self
                .pressed
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .clone();
            let visible = Arc::clone(&self.visible);
            let spawned = std::thread::Builder::new()
                .name("tray".to_owned())
                .spawn(move || run(&inbox, pressed.as_ref(), &visible));
            if let Err(error) = spawned {
                tracing::warn!(%error, "could not start the tray thread");
                return;
            }
            *work = Some(sender);
        }
        if let Some(sender) = work.as_ref()
            && sender.send(state).is_err()
        {
            tracing::warn!("the tray thread is gone");
        }
        drop(work);
    }
}

/// Keep the tray as told until the sender is gone.
fn run(
    inbox: &mpsc::Receiver<Option<TrayState>>,
    pressed: Option<&OnTrayPress>,
    visible: &Arc<AtomicBool>,
) {
    let mut shown: Option<Handle<Item>> = None;
    while let Ok(told) = inbox.recv() {
        // Only the last of a burst matters.
        let told = inbox.try_iter().last().unwrap_or(told);
        match (told, &shown) {
            (Some(state), Some(handle)) if !handle.is_stopped() => {
                handle.update(|item| item.state = state);
            }
            (Some(state), _) => shown = start(state, pressed.cloned(), visible),
            (None, Some(handle)) => {
                handle.shutdown().wait();
                visible.store(false, Ordering::SeqCst);
                shown = None;
            }
            (None, None) => {}
        }
    }
}

fn start(
    state: TrayState,
    pressed: Option<OnTrayPress>,
    visible: &Arc<AtomicBool>,
) -> Option<Handle<Item>> {
    let item = Item {
        state,
        pressed,
        visible: Arc::clone(visible),
    };
    // Told otherwise below when there is no tray yet, as when Photon starts before the bar.
    visible.store(true, Ordering::SeqCst);
    item.assume_sni_available(true)
        .spawn()
        .inspect_err(|error| {
            visible.store(false, Ordering::SeqCst);
            tracing::warn!(%error, "could not put an icon in the tray");
        })
        .ok()
}

/// The icon as the tray asks about it.
struct Item {
    state: TrayState,
    pressed: Option<OnTrayPress>,
    visible: Arc<AtomicBool>,
}

impl Item {
    fn press(&self, press: TrayPress) {
        tracing::info!(?press, "the tray icon was used");
        if let Some(pressed) = &self.pressed {
            pressed(press);
        }
    }

    fn entry(label: &str, press: TrayPress) -> MenuItem<Self> {
        StandardItem {
            label: label.to_owned(),
            activate: Box::new(move |item: &mut Self, _token: Option<String>| item.press(press)),
            ..StandardItem::default()
        }
        .into()
    }
}

impl ksni::Tray for Item {
    fn id(&self) -> String {
        "com.alisonjenkins.photon".to_owned()
    }

    fn title(&self) -> String {
        "Photon".to_owned()
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        SIZES
            .into_iter()
            .map(|size| icon(size, Dot::of(&self.state)))
            .collect()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: self.state.label.clone(),
            ..ToolTip::default()
        }
    }

    fn activate(&mut self, _x: i32, _y: i32, _token: Option<String>) {
        self.press(TrayPress::Show);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            Self::entry(tr!("Open Photon"), TrayPress::Show),
            MenuItem::Separator,
            Self::entry(tr!("Quit"), TrayPress::Quit),
        ]
    }

    fn tray_available(&self) {
        tracing::info!("the tray is back");
        self.visible.store(true, Ordering::SeqCst);
    }

    fn tray_unavailable(&self, _reason: Error) -> bool {
        tracing::info!("there is no tray now; waiting for one");
        self.visible.store(false, Ordering::SeqCst);
        // A closed window has no icon to bring it back.
        if let Some(pressed) = &self.pressed {
            pressed(TrayPress::Show);
        }
        true
    }
}

/// The dot in the icon's corner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dot {
    None,
    Unread,
    Mentioned,
}

impl Dot {
    const fn of(state: &TrayState) -> Self {
        match (state.mentioned, state.unread) {
            (true, _) => Self::Mentioned,
            (false, true) => Self::Unread,
            (false, false) => Self::None,
        }
    }

    const fn colour(self) -> Option<[u8; 3]> {
        match self {
            Self::None => None,
            Self::Unread => Some([0xff, 0xb0, 0x20]),
            Self::Mentioned => Some([0xf2, 0x3f, 0x43]),
        }
    }
}

const DISC: [u8; 3] = [0x4c, 0x5f, 0xe8];
const PRISM: [u8; 3] = [0xff, 0xff, 0xff];

/// The icon at `size` by `size`: a prism on a disc, which stands out on light and dark bars, with
/// `dot` in its corner.
fn icon(size: u16, dot: Dot) -> Icon {
    /// Looks at each pixel this many times across and down, so that edges are smooth.
    const LOOKS: u16 = 4;
    let steps = f32::from(size) * f32::from(LOOKS);
    let place = |pixel: u16, look: u16| {
        (f32::from(pixel).mul_add(f32::from(LOOKS), f32::from(look)) + 0.5) / steps
    };
    let mut data = Vec::new();
    for y in 0..size {
        for x in 0..size {
            let (mut covered, mut sums) = (0.0_f32, [0.0_f32; 3]);
            for (down, across) in (0..LOOKS).flat_map(|down| (0..LOOKS).map(move |a| (down, a))) {
                if let Some(colour) = colour_at(place(x, across), place(y, down), dot) {
                    covered += 1.0;
                    for (sum, part) in sums.iter_mut().zip(colour) {
                        *sum += f32::from(part);
                    }
                }
            }
            let looks = f32::from(LOOKS) * f32::from(LOOKS);
            data.push(byte(covered * 255.0 / looks));
            data.extend(sums.map(|sum| byte(sum / covered.max(1.0))));
        }
    }
    Icon {
        width: i32::from(size),
        height: i32::from(size),
        data,
    }
}

#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a float cast to an integer stays within the integer's range"
)]
const fn byte(value: f32) -> u8 {
    value.round() as u8
}

/// The icon's colour at a place in it, from 0 to 1 across and down. `None` where it is clear.
fn colour_at(x: f32, y: f32, dot: Dot) -> Option<[u8; 3]> {
    let within = |cx: f32, cy: f32, radius: f32| (x - cx).hypot(y - cy) <= radius;
    if let Some(colour) = dot.colour() {
        if within(0.77, 0.77, 0.2) {
            return Some(colour);
        }
        // A clear ring keeps the dot apart from the disc.
        if within(0.77, 0.77, 0.27) {
            return None;
        }
    }
    if !within(0.5, 0.5, 0.48) {
        return None;
    }
    // From the tip at the top, the sides open to 0.24 either way at the foot.
    let down = (y - 0.22) / 0.44;
    let prism = (0.0..=1.0).contains(&down) && (x - 0.5).abs() <= down * 0.27;
    Some(if prism { PRISM } else { DISC })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(mentioned: bool, unread: bool) -> TrayState {
        TrayState {
            label: String::new(),
            mentioned,
            unread,
        }
    }

    /// The pixel at a place in `icon`, as alpha, red, green, blue.
    fn pixel(icon: &Icon, x: usize, y: usize) -> &[u8] {
        let row = usize::try_from(icon.width)
            .unwrap_or_default()
            .saturating_mul(4);
        let row = icon.data.chunks_exact(row).nth(y).unwrap_or_default();
        row.as_chunks::<4>()
            .0
            .get(x)
            .map_or_default(<[u8; 4]>::as_slice)
    }

    #[test]
    fn the_icon_is_whole_at_every_size() {
        for size in SIZES {
            let icon = icon(size, Dot::None);
            assert_eq!(
                icon.data.len(),
                usize::from(size).saturating_pow(2).saturating_mul(4)
            );
            assert_eq!(pixel(&icon, 0, 0), [0; 4], "its corners are clear");
        }
        let icon = icon(64, Dot::None);
        assert_eq!(pixel(&icon, 32, 32), [255, 255, 255, 255], "the prism");
        assert_eq!(pixel(&icon, 8, 32), [255, 0x4c, 0x5f, 0xe8], "the disc");
    }

    #[test]
    fn a_mention_has_a_red_dot_and_other_unread_messages_an_amber_one() {
        let at = |mentioned, unread| {
            let icon = icon(64, Dot::of(&state(mentioned, unread)));
            pixel(&icon, 49, 49).to_vec()
        };
        assert_eq!(at(true, true), [255, 0xf2, 0x3f, 0x43]);
        assert_eq!(at(false, true), [255, 0xff, 0xb0, 0x20]);
        assert_eq!(at(false, false), [255, 0x4c, 0x5f, 0xe8]);
    }
}

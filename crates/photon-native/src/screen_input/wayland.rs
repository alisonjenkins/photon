//! A virtual mouse and keyboard on a Wayland desktop (`wlr-virtual-pointer-unstable-v1`,
//! `virtual-keyboard-unstable-v1`).
//!
//! Each time somebody is let control the screen a connection of its own is opened on a thread
//! of its own, which does what they do and ends with their control. The desktop then takes the
//! virtual devices away. The keyboard has the layout of the user's own.

use std::os::fd::{AsFd as _, OwnedFd};
use std::os::unix::fs::FileExt as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::Instant;

use photon_platform::{HeldInput, ScreenInput};
use photon_screen::share::MonitorPlace;
use photon_types::screen_act::{NOTCH, PointerButton, ScreenAct};
use wayland_client::globals::{BindError, GlobalError, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{wl_keyboard, wl_output, wl_pointer, wl_registry, wl_seat};
use wayland_client::{
    ConnectError, Connection, Dispatch, DispatchError, EventQueue, Proxy, QueueHandle, WEnum,
};
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_manager_v1::ZxdgOutputManagerV1;
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_v1::{self, ZxdgOutputV1};
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_manager_v1::ZwpVirtualKeyboardManagerV1;
use wayland_protocols_misc::zwp_virtual_keyboard_v1::client::zwp_virtual_keyboard_v1::ZwpVirtualKeyboardV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_manager_v1::ZwlrVirtualPointerManagerV1;
use wayland_protocols_wlr::virtual_pointer::v1::client::zwlr_virtual_pointer_v1::ZwlrVirtualPointerV1;

use super::modifiers::Modifiers;
use super::place::{Across, Monitor, shared};

/// How far a wheel's notch scrolls, as desktops have a mouse do.
const NOTCH_SCROLLS: f64 = 15.0;
/// The most of a keymap that is read.
const LONGEST_KEYMAP: u32 = 1 << 20;

/// Why there is no virtual mouse and keyboard for the shared monitor.
#[derive(Debug, thiserror::Error)]
pub enum InputError {
    #[error("no connection to the desktop")]
    Connect(#[from] ConnectError),
    #[error("the desktop did not say what it offers")]
    Globals(#[from] GlobalError),
    #[error("the desktop lets no application use the mouse and keyboard: {0}")]
    NotOffered(#[from] BindError),
    #[error("the connection to the desktop broke")]
    Broken(#[from] DispatchError),
    #[error("which of {0} monitors is shared is not certain")]
    WhichMonitor(usize),
    #[error("the desktop has no keyboard to take the layout of")]
    NoKeymap,
}

/// The mouse and keyboard of the monitor at a place.
#[derive(Debug, Clone, Copy)]
pub struct WaylandInput {
    place: MonitorPlace,
}

impl WaylandInput {
    /// Those of the monitor at `place`.
    ///
    /// # Errors
    ///
    /// [`InputError`] when this desktop cannot do it.
    pub fn find(place: MonitorPlace) -> Result<Self, InputError> {
        // The devices are made only once somebody is let: this only looks.
        Desk::connect(place).map(|_| Self { place })
    }
}

impl ScreenInput for WaylandInput {
    fn take(&self) -> Box<dyn HeldInput> {
        let (acts, waiting) = mpsc::channel();
        let works = Arc::new(AtomicBool::new(true));
        let over = Arc::new(AtomicBool::new(false));
        let place = self.place;
        let on = Arc::clone(&works);
        let ended = Arc::clone(&over);
        let started = std::thread::Builder::new()
            .name("screen-input".to_owned())
            .spawn(move || {
                match Desk::connect(place).and_then(|desk| desk.run(&waiting, &ended)) {
                    Ok(()) => tracing::info!("let go of the mouse and keyboard"),
                    Err(error) => tracing::warn!(%error, "the desktop does not do as told"),
                }
                on.store(false, Ordering::Release);
            });
        if let Err(error) = started {
            tracing::warn!(%error, "no thread for the mouse and keyboard");
            works.store(false, Ordering::Release);
        }
        Box::new(Held { acts, works, over })
    }
}

/// The thread's end that the call holds. Dropping it ends the thread, which of what still waits
/// only lets go.
struct Held {
    acts: mpsc::Sender<Vec<ScreenAct>>,
    works: Arc<AtomicBool>,
    over: Arc<AtomicBool>,
}

impl Drop for Held {
    fn drop(&mut self) {
        self.over.store(true, Ordering::Release);
    }
}

/// Whether `act` lets go of a key or button.
const fn lets_go(act: ScreenAct) -> bool {
    matches!(
        act,
        ScreenAct::Key { down: false, .. } | ScreenAct::Button { down: false, .. }
    )
}

impl HeldInput for Held {
    fn act(&mut self, acts: &[ScreenAct]) {
        if self.acts.send(acts.to_vec()).is_err() {
            tracing::debug!("nobody is left to use the mouse and keyboard");
        }
    }

    fn works(&self) -> bool {
        self.works.load(Ordering::Acquire)
    }
}

/// What the desktop told.
#[derive(Debug, Default)]
struct Told {
    monitors: Vec<Monitor>,
    has_keyboard: bool,
    keymap: Option<(OwnedFd, u32)>,
}

/// A connection with all it takes to make the devices.
struct Desk {
    queue: EventQueue<Told>,
    told: Told,
    seat: wl_seat::WlSeat,
    pointers: ZwlrVirtualPointerManagerV1,
    keyboards: ZwpVirtualKeyboardManagerV1,
    across: Across,
}

impl Desk {
    fn connect(place: MonitorPlace) -> Result<Self, InputError> {
        let connection = Connection::connect_to_env()?;
        let (globals, mut queue) = registry_queue_init::<Told>(&connection)?;
        let handle = queue.handle();
        let seat: wl_seat::WlSeat = globals.bind(&handle, 1..=5, ())?;
        let pointers = globals.bind(&handle, 1..=1, ())?;
        let keyboards = globals.bind(&handle, 1..=1, ())?;
        let places: ZxdgOutputManagerV1 = globals.bind(&handle, 2..=3, ())?;
        let mut told = Told::default();
        let found = globals.contents().clone_list();
        let outputs = found
            .iter()
            .filter(|global| global.interface == wl_output::WlOutput::interface().name);
        for (number, global) in outputs.enumerate() {
            let output: wl_output::WlOutput = globals.registry().bind(global.name, 1, &handle, ());
            places.get_xdg_output(&output, &handle, number);
            told.monitors.push(Monitor::default());
        }
        queue.roundtrip(&mut told)?;
        if told.has_keyboard {
            seat.get_keyboard(&handle, ());
            queue.roundtrip(&mut told)?;
        }
        let monitor =
            shared(&told.monitors, place).ok_or(InputError::WhichMonitor(told.monitors.len()))?;
        if told.keymap.is_none() {
            return Err(InputError::NoKeymap);
        }
        Ok(Self {
            queue,
            across: Across::of(monitor, &told.monitors),
            told,
            seat,
            pointers,
            keyboards,
        })
    }

    /// Makes the devices and does what arrives, until nobody is left to send more. Once it is
    /// `over`, what still waits on a slow desktop is not done, but for what lets go.
    fn run(
        mut self,
        waiting: &mpsc::Receiver<Vec<ScreenAct>>,
        over: &AtomicBool,
    ) -> Result<(), InputError> {
        let handle = self.queue.handle();
        let (keymap, size) = self.told.keymap.take().ok_or(InputError::NoKeymap)?;
        let keyboard = self
            .keyboards
            .create_virtual_keyboard(&self.seat, &handle, ());
        keyboard.keymap(
            wl_keyboard::KeymapFormat::XkbV1.into(),
            keymap.as_fd(),
            size,
        );
        let mut devices = Devices {
            pointer: self
                .pointers
                .create_virtual_pointer(Some(&self.seat), &handle, ()),
            keyboard,
            modifiers: Modifiers::of(&text(keymap, size)),
            across: self.across,
            since: Instant::now(),
        };
        self.queue.roundtrip(&mut self.told)?;
        tracing::info!("somebody else has the mouse and keyboard");
        while let Ok(acts) = waiting.recv() {
            for act in acts {
                if lets_go(act) || !over.load(Ordering::Acquire) {
                    devices.act(act);
                }
            }
            // Its answer says that the desktop took them.
            self.queue.roundtrip(&mut self.told)?;
        }
        devices.pointer.destroy();
        devices.keyboard.destroy();
        self.queue.roundtrip(&mut self.told)?;
        Ok(())
    }
}

/// The text of a keymap; empty when it cannot be read, and then Alt Gr is taken for Alt.
fn text(keymap: OwnedFd, size: u32) -> String {
    let mut text = vec![0; usize::try_from(size.min(LONGEST_KEYMAP)).unwrap_or(0)];
    match std::fs::File::from(keymap).read_exact_at(&mut text, 0) {
        Ok(()) => String::from_utf8_lossy(&text).into_owned(),
        Err(error) => {
            tracing::debug!(%error, "the keymap could not be read");
            String::new()
        }
    }
}

struct Devices {
    pointer: ZwlrVirtualPointerV1,
    keyboard: ZwpVirtualKeyboardV1,
    modifiers: Modifiers,
    across: Across,
    since: Instant,
}

impl Devices {
    fn act(&mut self, act: ScreenAct) {
        // It wraps after weeks, as the desktop's own does.
        let time = u32::try_from(self.since.elapsed().as_millis() & u128::from(u32::MAX));
        let time = time.unwrap_or(0);
        match act {
            ScreenAct::Move(x, y) => {
                let [x, y, width, height] = self.across.at(x, y);
                self.pointer.motion_absolute(time, x, y, width, height);
                self.pointer.frame();
            }
            ScreenAct::Button { button, down } => {
                let state = if down {
                    wl_pointer::ButtonState::Pressed
                } else {
                    wl_pointer::ButtonState::Released
                };
                self.pointer.button(time, number_of(button), state);
                self.pointer.frame();
            }
            ScreenAct::Scroll(x, y) => {
                self.pointer.axis_source(wl_pointer::AxisSource::Wheel);
                self.scroll(time, wl_pointer::Axis::HorizontalScroll, x);
                self.scroll(time, wl_pointer::Axis::VerticalScroll, y);
                self.pointer.frame();
            }
            ScreenAct::Key { code, down } => {
                self.keyboard.key(time, u32::from(code), u32::from(down));
                if let Some((held, locked)) = self.modifiers.key(code, down) {
                    self.keyboard.modifiers(held, 0, locked, 0);
                }
            }
        }
    }

    fn scroll(&self, time: u32, axis: wl_pointer::Axis, by: i16) {
        if by == 0 {
            return;
        }
        let far = f64::from(by) / f64::from(NOTCH) * NOTCH_SCROLLS;
        let notches = by.checked_div(NOTCH).unwrap_or(0);
        if by.checked_rem(NOTCH) == Some(0) {
            self.pointer
                .axis_discrete(time, axis, far, i32::from(notches));
        } else {
            self.pointer.axis(time, axis, far);
        }
    }
}

/// The number Linux gives `button`.
const fn number_of(button: PointerButton) -> u32 {
    match button {
        PointerButton::Left => 0x110,
        PointerButton::Right => 0x111,
        PointerButton::Middle => 0x112,
        PointerButton::Back => 0x113,
        PointerButton::Forward => 0x114,
    }
}

impl Dispatch<ZxdgOutputV1, usize> for Told {
    fn event(
        state: &mut Self,
        _: &ZxdgOutputV1,
        event: zxdg_output_v1::Event,
        number: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(monitor) = state.monitors.get_mut(*number) else {
            return;
        };
        match event {
            zxdg_output_v1::Event::LogicalPosition { x, y } => {
                (monitor.x, monitor.y) = (x, y);
            }
            zxdg_output_v1::Event::LogicalSize { width, height } => {
                (monitor.width, monitor.height) = (width, height);
            }
            _ => {}
        }
    }
}

impl Dispatch<wl_keyboard::WlKeyboard, ()> for Told {
    fn event(
        state: &mut Self,
        _: &wl_keyboard::WlKeyboard,
        event: wl_keyboard::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        // Only the first: the desktop may tell of the virtual keyboard's as well.
        if let wl_keyboard::Event::Keymap {
            format: WEnum::Value(wl_keyboard::KeymapFormat::XkbV1),
            fd,
            size,
        } = event
        {
            state.keymap.get_or_insert((fd, size));
        }
    }
}

impl Dispatch<wl_seat::WlSeat, ()> for Told {
    fn event(
        state: &mut Self,
        _: &wl_seat::WlSeat,
        event: wl_seat::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wl_seat::Event::Capabilities {
            capabilities: WEnum::Value(has),
        } = event
        {
            state.has_keyboard = has.contains(wl_seat::Capability::Keyboard);
        }
    }
}

/// Nothing is wanted of what these tell.
macro_rules! quiet {
    ($($of:ty, $data:ty;)*) => {$(
        impl Dispatch<$of, $data> for Told {
            fn event(
                _: &mut Self,
                _: &$of,
                _: <$of as Proxy>::Event,
                _: &$data,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    )*};
}

quiet! {
    wl_registry::WlRegistry, GlobalListContents;
    wl_output::WlOutput, ();
    ZxdgOutputManagerV1, ();
    ZwlrVirtualPointerManagerV1, ();
    ZwlrVirtualPointerV1, ();
    ZwpVirtualKeyboardManagerV1, ();
    ZwpVirtualKeyboardV1, ();
}

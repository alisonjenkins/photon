//! The list of people in a call over other windows, as a layer of a Wayland compositor
//! (`wlr-layer-shell`, which niri, Sway, Hyprland, KDE and COSMIC have; GNOME does not).
//!
//! One thread holds its own connection to the compositor while a call is up, and sleeps in a
//! blocking read between events: nothing polls, and a picture is made only when the list
//! changes. The GUI paints it, with the fonts it has loaded already. Clicks and keys go to
//! the window underneath.

use std::collections::HashMap;
use std::fs::File;
use std::io::Write as _;
use std::os::fd::AsFd as _;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use photon_platform::overlay::{Corner, Overlay, OverlayView};
use rustix::fs::{MemfdFlags, memfd_create};
use wayland_client::backend::ObjectId;
use wayland_client::globals::{BindError, GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::{
    wl_buffer, wl_callback, wl_compositor, wl_region, wl_registry, wl_shm, wl_shm_pool, wl_surface,
};
use wayland_client::{Connection, Dispatch, EventQueue, Proxy as _, QueueHandle, delegate_noop};
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_manager_v1::WpFractionalScaleManagerV1;
use wayland_protocols::wp::fractional_scale::v1::client::wp_fractional_scale_v1::{
    self, WpFractionalScaleV1,
};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{
    Layer, ZwlrLayerShellV1,
};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{
    self, Anchor, KeyboardInteractivity, ZwlrLayerSurfaceV1,
};

/// The gap to the edges of the screen.
const MARGIN: i32 = 16;
/// Bytes in a pixel.
const PIXEL: u32 = 4;

/// How many of the screen's pixels make one of a window's, in 120ths as Wayland counts it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scale(u32);

impl Scale {
    const STEPS: u32 = 120;
    pub const ONE: Self = Self(Self::STEPS);

    #[must_use]
    pub fn factor(self) -> f32 {
        u16::try_from(self.0).map_or(1.0, |steps| f32::from(steps) / 120.0)
    }

    /// How many pixels `length` takes on the screen, rounded as the compositor does.
    #[must_use]
    pub const fn pixels(self, length: u32) -> u32 {
        let steps = length.saturating_mul(self.0).saturating_add(60);
        match steps.checked_div(Self::STEPS) {
            Some(pixels) => pixels,
            None => length,
        }
    }
}

/// A painted list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Painted {
    /// Its width and height, before scaling.
    pub size: (u32, u32),
    /// [`Scale::pixels`] of `size`, row by row: blue, green, red and alpha, a byte each, with
    /// the alpha multiplied in.
    pub pixels: Vec<u8>,
}

/// Paints the list. It lives on the overlay's own thread.
pub trait Painter {
    fn paint(&mut self, view: &OverlayView, scale: Scale) -> Painted;
}

/// Makes the painter once a call is up.
pub type MakePainter = fn() -> Option<Box<dyn Painter>>;

/// A list over the windows of a Wayland desktop.
#[derive(Debug)]
pub struct LayerOverlay {
    make_painter: MakePainter,
    /// The running thread's end; dropped to end it.
    running: Mutex<Option<Running>>,
}

impl LayerOverlay {
    /// The overlay, or `None` on a desktop that has no such layers.
    #[must_use]
    pub fn new(make_painter: MakePainter) -> Option<Self> {
        match Globals::connect() {
            Ok(_) => Some(Self {
                make_painter,
                running: Mutex::default(),
            }),
            Err(error) => {
                tracing::info!(%error, "this desktop has no overlay for a call");
                None
            }
        }
    }
}

impl Overlay for LayerOverlay {
    fn show(&self, view: Option<OverlayView>) {
        let mut running = lock(&self.running);
        let Some(view) = view else {
            *running = None;
            return;
        };
        // A compositor that went away ended the thread: the next change starts anew.
        if let Some(up) = running.as_ref()
            && up.show(view.clone())
        {
            return;
        }
        *running = None;
        match Running::start(self.make_painter, view) {
            Ok(up) => *running = Some(up),
            Err(error) => tracing::warn!(%error, "could not start the call's overlay"),
        }
    }
}

fn lock<T>(shared: &Mutex<T>) -> MutexGuard<'_, T> {
    shared.lock().unwrap_or_else(PoisonError::into_inner)
}

#[derive(Debug, thiserror::Error)]
enum OverlayError {
    #[error("no Wayland compositor answers")]
    Connect(#[from] wayland_client::ConnectError),
    #[error("the compositor did not say what it has")]
    Globals(#[from] wayland_client::globals::GlobalError),
    #[error("the compositor lacks a part this needs")]
    Lacks(#[from] BindError),
    #[error("the compositor went away")]
    Gone(#[from] wayland_client::backend::WaylandError),
    #[error("no thread")]
    Thread(#[from] std::io::Error),
}

/// What the thread is to do next.
#[derive(Debug)]
enum News {
    Show(OverlayView),
    Seen,
    End,
}

/// The end of the running thread that the call holds.
#[derive(Debug)]
struct Running {
    connection: Connection,
    queue: QueueHandle<Screen>,
    news: Arc<Mutex<News>>,
}

impl Running {
    fn start(make_painter: MakePainter, view: OverlayView) -> Result<Self, OverlayError> {
        let (connection, queue, globals) = Globals::connect()?;
        let news = Arc::new(Mutex::new(News::Seen));
        let handle = queue.handle();
        let shared = Arc::clone(&news);
        std::thread::Builder::new()
            .name("call-overlay".to_owned())
            .spawn(move || {
                if let Some(painter) = make_painter() {
                    run(queue, Screen::new(globals, painter, shared));
                } else {
                    tracing::warn!("nothing can paint the call's overlay");
                }
            })?;
        let running = Self {
            connection,
            queue: handle,
            news,
        };
        running.show(view);
        Ok(running)
    }

    /// Hands `view` over, and says whether the compositor is still there.
    fn show(&self, view: OverlayView) -> bool {
        *lock(&self.news) = News::Show(view);
        self.wake()
    }

    /// A round trip's answer wakes the thread.
    fn wake(&self) -> bool {
        let _callback = self.connection.display().sync(&self.queue, ());
        self.connection.flush().is_ok()
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        *lock(&self.news) = News::End;
        if !self.wake() {
            tracing::debug!("the compositor went away before the call's overlay ended");
        }
    }
}

/// Serves the overlay until it ends or the compositor goes away.
fn run(mut queue: EventQueue<Screen>, mut screen: Screen) {
    tracing::debug!("the call's overlay runs");
    while !screen.ended {
        if let Err(error) = queue.blocking_dispatch(&mut screen) {
            tracing::warn!(%error, "lost the compositor, and the call's overlay with it");
            return;
        }
    }
    // The connection closes with the queue; until then the surface would stay.
    screen.take_down();
    if let Err(error) = queue.flush() {
        tracing::debug!(%error, "the compositor went away before the call's overlay ended");
    }
    tracing::debug!("the call's overlay ended");
}

/// What the compositor offers.
#[derive(Debug)]
struct Globals {
    compositor: wl_compositor::WlCompositor,
    shm: wl_shm::WlShm,
    layers: ZwlrLayerShellV1,
    /// Both or neither: a picture made for a scale needs the viewport to say its size.
    scaling: Option<(WpViewporter, WpFractionalScaleManagerV1)>,
}

impl Globals {
    fn connect() -> Result<(Connection, EventQueue<Screen>, Self), OverlayError> {
        let connection = Connection::connect_to_env()?;
        let (list, queue) = registry_queue_init::<Screen>(&connection)?;
        let globals = Self::bind(&list, &queue.handle())?;
        Ok((connection, queue, globals))
    }

    fn bind(list: &GlobalList, queue: &QueueHandle<Screen>) -> Result<Self, BindError> {
        let scaling = list
            .bind(queue, 1..=1, ())
            .and_then(|viewports| Ok((viewports, list.bind(queue, 1..=1, ())?)));
        Ok(Self {
            compositor: list.bind(queue, 1..=4, ())?,
            shm: list.bind(queue, 1..=1, ())?,
            layers: list.bind(queue, 1..=4, ())?,
            scaling: scaling.ok(),
        })
    }
}

/// The surface while the list is on screen.
#[derive(Debug)]
struct Up {
    surface: wl_surface::WlSurface,
    layer: ZwlrLayerSurfaceV1,
    scaling: Option<(WpViewport, WpFractionalScaleV1)>,
    corner: Corner,
    /// The size the compositor was last asked for.
    size: (u32, u32),
    /// The compositor has yet to answer that, and nothing may be shown until it does.
    asked: bool,
}

impl Up {
    fn take_down(self) {
        if let Some((viewport, scale)) = self.scaling {
            viewport.destroy();
            scale.destroy();
        }
        self.layer.destroy();
        self.surface.destroy();
    }
}

/// The overlay as its thread holds it.
struct Screen {
    globals: Globals,
    painter: Box<dyn Painter>,
    news: Arc<Mutex<News>>,
    view: OverlayView,
    scale: Scale,
    up: Option<Up>,
    /// The pictures the compositor may still read, and the memory each is in.
    lent: HashMap<ObjectId, File>,
    ended: bool,
}

impl Screen {
    fn new(globals: Globals, painter: Box<dyn Painter>, news: Arc<Mutex<News>>) -> Self {
        Self {
            globals,
            painter,
            news,
            view: OverlayView::default(),
            scale: Scale::ONE,
            up: None,
            lent: HashMap::new(),
            ended: false,
        }
    }

    fn hear(&mut self, queue: &QueueHandle<Self>) {
        let news = std::mem::replace(&mut *lock(&self.news), News::Seen);
        match news {
            News::Show(view) => {
                self.view = view;
                self.draw(queue);
            }
            News::Seen => {}
            News::End => self.ended = true,
        }
    }

    fn take_down(&mut self) {
        if let Some(up) = self.up.take() {
            up.take_down();
        }
    }

    /// Brings the screen in line with the view.
    fn draw(&mut self, queue: &QueueHandle<Self>) {
        let moved = |up: &Up| up.corner != self.view.corner;
        if self.view.people.is_empty() || self.up.as_ref().is_some_and(moved) {
            self.take_down();
        }
        if self.view.people.is_empty() {
            return;
        }
        let painted = self.painter.paint(&self.view, self.scale);
        let up = match &mut self.up {
            Some(up) => up,
            // A new surface goes on the screen the user is at now.
            None => self
                .up
                .insert(put_up(&self.globals, self.view.corner, queue)),
        };
        if up.size != painted.size {
            up.size = painted.size;
            up.asked = true;
            up.layer.set_size(painted.size.0, painted.size.1);
            up.surface.commit();
        }
        if up.asked {
            // Painted again once the compositor answers.
            return;
        }
        match lend(&self.globals.shm, &painted, self.scale, queue) {
            Ok((buffer, memory)) => {
                self.lent.insert(buffer.id(), memory);
                up.surface.attach(Some(&buffer), 0, 0);
                up.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
                if let Some((viewport, _)) = &up.scaling {
                    viewport.set_destination(length(painted.size.0), length(painted.size.1));
                }
                up.surface.commit();
            }
            Err(error) => tracing::warn!(%error, "no memory for the call's overlay"),
        }
    }
}

/// A surface in `corner`, over everything, that lets clicks and keys through.
fn put_up(globals: &Globals, corner: Corner, queue: &QueueHandle<Screen>) -> Up {
    let surface = globals.compositor.create_surface(queue, ());
    let layer = globals.layers.get_layer_surface(
        &surface,
        None,
        Layer::Overlay,
        "photon-call".to_owned(),
        queue,
        (),
    );
    layer.set_anchor(match corner {
        Corner::TopLeft => Anchor::Top | Anchor::Left,
        Corner::TopRight => Anchor::Top | Anchor::Right,
        Corner::BottomLeft => Anchor::Bottom | Anchor::Left,
        Corner::BottomRight => Anchor::Bottom | Anchor::Right,
    });
    layer.set_margin(MARGIN, MARGIN, MARGIN, MARGIN);
    layer.set_keyboard_interactivity(KeyboardInteractivity::None);
    let nowhere = globals.compositor.create_region(queue, ());
    surface.set_input_region(Some(&nowhere));
    nowhere.destroy();
    let scaling = globals.scaling.as_ref().map(|(viewports, scales)| {
        (
            viewports.get_viewport(&surface, queue, ()),
            scales.get_fractional_scale(&surface, queue, ()),
        )
    });
    Up {
        surface,
        layer,
        scaling,
        corner,
        size: (0, 0),
        asked: true,
    }
}

/// Lends the compositor the memory `painted` is in; it is freed once the compositor is done.
fn lend(
    shm: &wl_shm::WlShm,
    painted: &Painted,
    scale: Scale,
    queue: &QueueHandle<Screen>,
) -> std::io::Result<(wl_buffer::WlBuffer, File)> {
    let mut memory = File::from(memfd_create("photon-call", MemfdFlags::CLOEXEC)?);
    memory.write_all(&painted.pixels)?;
    let bytes = i32::try_from(painted.pixels.len()).map_err(std::io::Error::other)?;
    let width = scale.pixels(painted.size.0);
    let pool = shm.create_pool(memory.as_fd(), bytes, queue, ());
    let buffer = pool.create_buffer(
        0,
        length(width),
        length(scale.pixels(painted.size.1)),
        length(width.saturating_mul(PIXEL)),
        wl_shm::Format::Argb8888,
        queue,
        (),
    );
    pool.destroy();
    Ok((buffer, memory))
}

fn length(pixels: u32) -> i32 {
    i32::try_from(pixels).unwrap_or(i32::MAX)
}

impl Dispatch<wl_callback::WlCallback, ()> for Screen {
    fn event(
        state: &mut Self,
        _: &wl_callback::WlCallback,
        _: wl_callback::Event,
        (): &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        state.hear(queue);
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, ()> for Screen {
    fn event(
        state: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        (): &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        let Some(up) = state.up.as_mut().filter(|up| up.layer == *layer) else {
            return;
        };
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, .. } => {
                layer.ack_configure(serial);
                up.asked = false;
                state.draw(queue);
            }
            // Its screen went away; the next change of the list picks another.
            zwlr_layer_surface_v1::Event::Closed => state.take_down(),
            _ => {}
        }
    }
}

impl Dispatch<WpFractionalScaleV1, ()> for Screen {
    fn event(
        state: &mut Self,
        _: &WpFractionalScaleV1,
        event: wp_fractional_scale_v1::Event,
        (): &(),
        _: &Connection,
        queue: &QueueHandle<Self>,
    ) {
        if let wp_fractional_scale_v1::Event::PreferredScale { scale } = event
            && scale > 0
            && state.scale != Scale(scale)
        {
            state.scale = Scale(scale);
            state.draw(queue);
        }
    }
}

impl Dispatch<wl_buffer::WlBuffer, ()> for Screen {
    fn event(
        state: &mut Self,
        buffer: &wl_buffer::WlBuffer,
        event: wl_buffer::Event,
        (): &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if matches!(event, wl_buffer::Event::Release) {
            state.lent.remove(&buffer.id());
            buffer.destroy();
        }
    }
}

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for Screen {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

delegate_noop!(Screen: wl_compositor::WlCompositor);
delegate_noop!(Screen: wl_region::WlRegion);
delegate_noop!(Screen: ignore wl_shm::WlShm);
delegate_noop!(Screen: wl_shm_pool::WlShmPool);
delegate_noop!(Screen: ignore wl_surface::WlSurface);
delegate_noop!(Screen: WpFractionalScaleManagerV1);
delegate_noop!(Screen: WpViewport);
delegate_noop!(Screen: WpViewporter);
delegate_noop!(Screen: ZwlrLayerShellV1);

#[cfg(test)]
mod tests {
    use super::Scale;

    #[test]
    fn a_length_is_scaled_as_the_compositor_rounds_it() {
        assert_eq!(Scale::ONE.pixels(33), 33);
        assert_eq!(Scale(150).pixels(33), 41, "41.25");
        assert_eq!(Scale(150).pixels(34), 43, "42.5 rounds up");
        assert!((Scale(180).factor() - 1.5).abs() < f32::EPSILON);
    }
}

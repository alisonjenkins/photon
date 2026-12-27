//! Showing a video's new picture without building the window again.
//!
//! iced builds and lays out every window after each message, and in a call the cameras would
//! send one up to 30 times a second. So while a window is open, a wake for nothing but pictures
//! reaches it as [`Event::Waken`] instead. [`picture_wakes`] has the pictures put in the tiles
//! that are there, each tile asks for a frame if it has a newer one than it drew last, and no
//! message is sent. The core's wakes go to the shell as a message, as ever, when anything else
//! waits or no window is open.

use std::sync::Mutex;
use std::sync::MutexGuard;
use std::sync::PoisonError;
use std::sync::atomic::AtomicU64;
use std::sync::atomic::Ordering;

use iced::Element;
use iced::Event;
use iced::Length;
use iced::Rectangle;
use iced::Renderer;
use iced::Size;
use iced::Theme;
use iced::Vector;
use iced::advanced::Shell;
use iced::advanced::Widget;
use iced::advanced::layout;
use iced::advanced::layout::Layout;
use iced::advanced::overlay;
use iced::advanced::renderer;
use iced::advanced::shell::Waker;
use iced::advanced::widget::Meta;
use iced::advanced::widget::Operation;
use iced::advanced::widget::Tree;
use iced::advanced::widget::tree;
use iced::mouse;
use photon_platform::ui_wake;

/// The open windows, by the number each got. Process-wide, as the hook of [`ui_wake`] is.
static WINDOWS: Mutex<Vec<(u64, Waker)>> = Mutex::new(Vec::new());

fn windows() -> MutexGuard<'static, Vec<(u64, Waker)>> {
    WINDOWS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Wake every open window for new pictures; `false` when none is open.
#[must_use]
pub fn wake() -> bool {
    // Woken outside the lock, as a window may answer at once.
    let open: Vec<Waker> = windows().iter().map(|(_, waker)| waker.clone()).collect();
    for waker in &open {
        waker.wake();
    }
    !open.is_empty()
}

/// An open window's place among [`WINDOWS`], given up as the window closes.
#[derive(Debug)]
struct Open(u64);

impl Open {
    fn new(waker: Waker) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let id = NEXT.fetch_add(1, Ordering::Relaxed);
        windows().push((id, waker));
        Self(id)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        windows().retain(|(id, _)| *id != self.0);
        // A wake on its way to this window is lost, and no other would come before a frame has
        // answered it. So count it as answered, and ask again.
        ui_wake::frame_started();
        ui_wake::request();
    }
}

/// `content`, the whole of a window, whose tiles get their new pictures from `show`.
///
/// It is called when pictures may be all that waits, and says whether the window is to be built
/// again, which `rebuild`, the message sent then, brings about.
#[must_use]
pub fn picture_wakes<'a, Message: 'a>(
    content: Element<'a, Message>,
    show: impl Fn() -> bool + 'a,
    rebuild: impl Fn() -> Message + 'a,
) -> Element<'a, Message> {
    PictureWakes {
        content,
        show,
        rebuild,
    }
    ._boxed()
}

struct PictureWakes<'a, Message, S, R> {
    content: Element<'a, Message>,
    show: S,
    rebuild: R,
}

impl<Message, S, R> Meta for PictureWakes<'_, Message, S, R> {}

impl<Message, S, R> Widget<Message, Theme, Renderer> for PictureWakes<'_, Message, S, R>
where
    S: Fn() -> bool,
    R: Fn() -> Message,
{
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Option<Open>>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(None::<Open>)
    }

    fn diff(&mut self, tree: &mut Tree) {
        tree.diff_children(std::slice::from_mut(&mut self.content));
    }

    fn size(&self) -> Size<Length> {
        self.content.size()
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &Renderer, limits: &layout::Limits) {
        if let Some(inner) = tree.children.first_mut() {
            self.content.layout(inner, renderer, limits);
            tree.size = inner.size;
        }
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout,
        viewport: &Rectangle,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        if let Some(inner) = tree.children.first_mut() {
            self.content
                .operate(inner, layout, viewport, renderer, operation);
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let open = tree.state.downcast_mut::<Option<Open>>();
        if open.is_none() {
            *open = Some(Open::new(shell.waker().clone()));
        }
        // Before the tiles hear of it: they look for the pictures this puts there.
        if matches!(event, Event::Waken) && (self.show)() {
            shell.publish((self.rebuild)());
        }
        if let Some(inner) = tree.children.first_mut() {
            self.content
                .update(inner, event, layout, cursor, renderer, shell, viewport);
        }
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        if let Some(inner) = tree.children.first() {
            self.content
                .draw(inner, renderer, theme, style, layout, cursor, viewport);
        }
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        tree.children
            .first()
            .map_or_else(mouse::Interaction::default, |inner| {
                self.content
                    .mouse_interaction(inner, layout, cursor, viewport, renderer)
            })
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: Vector,
        window: Size,
    ) -> Vec<overlay::Element<'b, Message, Theme, Renderer>> {
        tree.children.first_mut().map_or_else(Vec::new, |inner| {
            self.content
                .overlay(inner, layout, renderer, viewport, translation, window)
        })
    }
}

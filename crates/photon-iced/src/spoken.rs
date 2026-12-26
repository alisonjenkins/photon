//! What a screen reader is told of the windows.
//!
//! iced says nothing to screen readers, but its operations walk every widget on show, in
//! reading order. [`read`] is one that writes down the words, buttons and fields it passes.
//! What an operation cannot tell, such as whether a control is a button or a box to tick, the
//! control says itself with a [`Mark`] just before it says that it takes the focus.

use std::any::Any;
use std::collections::HashMap;
use std::hash::DefaultHasher;
use std::hash::Hash;
use std::hash::Hasher;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use iced::Rectangle;
use iced::Size;
use iced::Vector;
use iced::advanced::widget::Id;
use iced::advanced::widget::operation::Focusable;
use iced::advanced::widget::operation::Operation;
use iced::advanced::widget::operation::Outcome;
use iced::advanced::widget::operation::Scrollable;
use iced::advanced::widget::operation::Text;
use iced::window;
use photon_platform::screen_reader::Asked;
use photon_platform::screen_reader::Part;
use photon_platform::screen_reader::PartId;
use photon_platform::screen_reader::Place;
use photon_platform::screen_reader::Role;
use photon_platform::screen_reader::Screen;
use photon_platform::screen_reader::WindowId;
use photon_platform::ui_wake;

use crate::marked::Says;

/// What a control says of itself to the operations here.
#[derive(Debug)]
pub struct Mark {
    /// What it is.
    pub role: Role,
    /// What it is called. Without one, a button is called by the words on it.
    pub name: Option<String>,
    /// What is typed in it.
    pub typed: Option<String>,
    /// Set by an operation that presses the control.
    pub pressed: bool,
}

/// What a window says of itself before all that is in it.
#[derive(Debug)]
pub struct WindowMark {
    pub window: WindowId,
    pub title: String,
}

impl Says for WindowMark {
    fn say(&self, tell: &mut dyn FnMut(&mut dyn Any)) {
        tell(&mut Self {
            window: self.window,
            title: self.title.clone(),
        });
    }
}

impl Mark {
    /// A control that is called by the words on it.
    #[must_use]
    pub const fn new(role: Role) -> Self {
        Self {
            role,
            name: None,
            typed: None,
            pressed: false,
        }
    }
}

/// Reads what the windows show, each on its own.
#[must_use]
pub fn read() -> impl Operation<Vec<Screen>> {
    Reading::default()
}

/// Moves the keyboard focus to `part`, if it is still on show.
#[must_use]
pub fn focus(part: PartId) -> impl Operation {
    Finding {
        reading: Reading::default(),
        part,
        press: false,
    }
}

/// Presses `part`, if it is still on show.
#[must_use]
pub fn press(part: PartId) -> impl Operation {
    Finding {
        reading: Reading::default(),
        part,
        press: true,
    }
}

/// A part as it was passed, before it is known what else has its name.
struct Passed {
    role: Role,
    name: String,
    /// It was given its name, so the words in it are not added.
    named: bool,
    typed: Option<String>,
    focused: bool,
    place: Place,
}

/// Where the parts of a window begin among those passed.
#[derive(Default)]
struct Begins {
    window: WindowId,
    title: String,
    at: usize,
}

#[derive(Default)]
struct Reading {
    windows: Vec<Begins>,
    passed: Vec<Passed>,
    /// What the control that comes next said of itself.
    mark: Option<(Role, Option<String>, Option<String>)>,
    /// The control that was just passed, whose content comes next.
    just: Option<usize>,
    /// The control whose content is being passed.
    inside: Option<usize>,
    /// How far the content being passed is scrolled.
    scrolled: Vector,
    /// How far the content that comes next is scrolled in its scrollable.
    scrolls: Vector,
}

/// Where [`Reading`] was before it went into a widget.
struct Outside {
    inside: Option<usize>,
    scrolled: Vector,
}

impl Reading {
    fn mark(&mut self, mark: &Mark) {
        self.mark = Some((mark.role, mark.name.clone(), mark.typed.clone()));
    }

    fn control(&mut self, focused: bool, bounds: Rectangle) {
        // An unmarked control can be a field, and what is typed there may be secret.
        let (role, name, typed) = self.mark.take().unwrap_or((Role::Field, None, None));
        self.just = Some(self.passed.len());
        self.passed.push(Passed {
            role,
            named: name.is_some(),
            name: name.unwrap_or_default(),
            typed,
            focused,
            place: self.place(bounds),
        });
    }

    fn place(&self, bounds: Rectangle) -> Place {
        Place {
            left: bounds.x - self.scrolled.x,
            top: bounds.y - self.scrolled.y,
            width: bounds.width,
            height: bounds.height,
        }
    }

    fn words(&mut self, words: &str, bounds: Rectangle) {
        let words = words.trim();
        if words.is_empty() {
            return;
        }
        let Some(control) = self.inside.and_then(|at| self.passed.get_mut(at)) else {
            self.passed.push(Passed {
                role: Role::Words,
                name: words.to_owned(),
                named: true,
                typed: None,
                focused: false,
                place: self.place(bounds),
            });
            return;
        };
        if !control.named {
            if !control.name.is_empty() {
                control.name.push(' ');
            }
            control.name.push_str(words);
        }
    }

    /// Goes into what was passed last.
    fn enter(&mut self) -> Outside {
        let outside = Outside {
            inside: self.inside,
            scrolled: self.scrolled,
        };
        self.inside = self.just.take().or(outside.inside);
        let scrolls = std::mem::take(&mut self.scrolls);
        self.scrolled.x += scrolls.x;
        self.scrolled.y += scrolls.y;
        outside
    }

    /// Comes back out to where it was.
    const fn leave(&mut self, outside: &Outside) {
        self.inside = outside.inside;
        self.scrolled = outside.scrolled;
    }

    fn window(&mut self, mark: &WindowMark) {
        self.windows.push(Begins {
            window: mark.window,
            title: mark.title.clone(),
            at: self.passed.len(),
        });
    }

    /// What said something of itself, before it says the rest.
    fn custom(&mut self, state: &dyn Any) {
        if let Some(mark) = state.downcast_ref::<Mark>() {
            self.mark(mark);
        } else if let Some(mark) = state.downcast_ref::<WindowMark>() {
            self.window(mark);
        }
    }

    /// Each window with its own parts, in the order they were passed. What was passed before
    /// any window said its name is the main one's.
    fn screens(&self) -> Vec<Screen> {
        let unnamed = self.windows.first().map_or(self.passed.len(), |first| first.at);
        let main = (unnamed > 0).then(Begins::default);
        let begins: Vec<&Begins> = main.iter().chain(&self.windows).collect();
        let ends = begins.iter().skip(1).map(|next| next.at);
        let ends = ends.chain(std::iter::once(self.passed.len()));
        begins
            .iter()
            .zip(ends)
            .map(|(begins, end)| {
                Self::screen(begins, self.passed.get(begins.at..end).unwrap_or_default())
            })
            .collect()
    }

    /// [`Self::screens`], the main window before the others.
    fn main_first(&self) -> Vec<Screen> {
        let mut screens = self.screens();
        screens.sort_by_key(|screen| screen.window.0);
        screens
    }

    fn screen(begins: &Begins, parts: &[Passed]) -> Screen {
        let mut seen: HashMap<u64, u64> = HashMap::new();
        let mut screen = Screen {
            window: begins.window,
            title: begins.title.clone(),
            ..Screen::default()
        };
        for passed in parts {
            let id = id_of(begins.window, passed, &mut seen);
            if passed.focused {
                screen.focus = Some(id);
            }
            screen.parts.push(Part {
                id,
                role: passed.role,
                name: passed.name.clone(),
                typed: passed.typed.clone(),
                place: passed.place,
            });
        }
        screen
    }
}

/// An id that stays while the part keeps its kind, its name and its place among those that
/// have the same: it does not change when something else comes or goes above it.
fn id_of(window: WindowId, passed: &Passed, seen: &mut HashMap<u64, u64>) -> PartId {
    let mut hasher = DefaultHasher::new();
    window.hash(&mut hasher);
    // Not whether a box is ticked, or it would lose the focus with every press.
    std::mem::discriminant(&passed.role).hash(&mut hasher);
    passed.name.hash(&mut hasher);
    let same = hasher.finish();
    let nth = seen.entry(same).or_default();
    nth.hash(&mut hasher);
    *nth = nth.saturating_add(1);
    // 0 is the window that holds them.
    PartId(hasher.finish().max(1))
}

impl Operation<Vec<Screen>> for Reading {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation<Vec<Screen>>)) {
        let outside = self.enter();
        operate(self);
        self.leave(&outside);
    }

    fn custom(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Any) {
        Self::custom(self, state);
    }

    fn scrollable(
        &mut self,
        _id: Option<&Id>,
        _bounds: Rectangle,
        _content: Size,
        translation: Vector,
        _state: &mut dyn Scrollable,
    ) {
        self.scrolls = translation;
    }

    fn focusable(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        self.control(state.is_focused(), bounds);
    }

    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Text) {
        self.words(&state.text(), bounds);
    }

    fn finish(&self) -> Outcome<Vec<Screen>> {
        Outcome::Some(self.main_first())
    }
}

/// Reads the windows anew, so that what is acted on is what has that id now.
struct Finding {
    reading: Reading,
    part: PartId,
    press: bool,
}

impl Operation for Finding {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        let outside = self.reading.enter();
        operate(self);
        self.reading.leave(&outside);
    }

    fn custom(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Any) {
        self.reading.custom(state);
    }

    fn focusable(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Focusable) {
        self.reading.control(state.is_focused(), bounds);
    }

    fn text(&mut self, _id: Option<&Id>, bounds: Rectangle, state: &mut dyn Text) {
        self.reading.words(&state.text(), bounds);
    }

    fn finish(&self) -> Outcome<()> {
        self.nth().map_or(Outcome::None, |nth| {
            Outcome::Chain(Box::new(Acting {
                nth,
                press: self.press,
                at: 0,
            }))
        })
    }
}

impl Finding {
    /// Which of all the controls it is, in the order they are passed.
    fn nth(&self) -> Option<usize> {
        self.reading
            .screens()
            .iter()
            .flat_map(|screen| &screen.parts)
            .filter(|part| part.role != Role::Words)
            .position(|part| part.id == self.part)
    }
}

/// Focuses or presses the `nth` control.
struct Acting {
    nth: usize,
    press: bool,
    /// The number of the control that comes next.
    at: usize,
}

impl Operation for Acting {
    fn traverse(&mut self, operate: &mut dyn FnMut(&mut dyn Operation)) {
        operate(self);
    }

    fn custom(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Any) {
        if self.press
            && self.at == self.nth
            && let Some(mark) = state.downcast_mut::<Mark>()
        {
            mark.pressed = true;
        }
    }

    fn focusable(&mut self, _id: Option<&Id>, _bounds: Rectangle, state: &mut dyn Focusable) {
        if self.at == self.nth {
            state.focus();
        } else {
            state.unfocus();
        }
        self.at = self.at.saturating_add(1);
    }
}

/// What the screen reader asked and is not yet done. Clones share it.
#[derive(Debug, Clone, Default)]
pub struct ReaderAsks {
    waiting: Arc<Mutex<Vec<Asked>>>,
}

impl ReaderAsks {
    /// Have the shell do `asked` on its next wake, and wake it. From any thread.
    pub fn ask(&self, asked: Asked) {
        self.waiting
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(asked);
        ui_wake::request();
    }

    /// What was asked since the last take, oldest first.
    #[must_use]
    pub fn take(&self) -> Vec<Asked> {
        std::mem::take(&mut *self.waiting.lock().unwrap_or_else(PoisonError::into_inner))
    }
}

/// What reading the windows for a screen reader tells the shell.
#[derive(Debug, Clone, PartialEq)]
pub enum SpokenMsg {
    /// What the windows show now.
    Read(Vec<Screen>),
    /// A window got the keyboard, or lost it.
    Window(window::Id, bool),
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOUNDS: Rectangle = Rectangle {
        x: 0.0,
        y: 0.0,
        width: 10.0,
        height: 10.0,
    };

    fn window(reading: &mut Reading, window: u64, title: &str, button: &str) {
        reading.custom(&WindowMark {
            window: WindowId(window),
            title: title.to_owned(),
        });
        reading.custom(&Mark {
            name: Some(button.to_owned()),
            ..Mark::new(Role::Button)
        });
        reading.control(false, BOUNDS);
    }

    #[test]
    fn each_window_is_told_with_its_own_parts() {
        let mut reading = Reading::default();
        window(&mut reading, 7, "Thread", "Reply");
        window(&mut reading, 0, "Photon", "Reply");

        let screens = reading.main_first();

        let told: Vec<_> = screens
            .iter()
            .map(|screen| (screen.window.0, &*screen.title, screen.parts.len()))
            .collect();
        assert_eq!(told, [(0, "Photon", 1), (7, "Thread", 1)]);
        let ids: Vec<_> = screens.iter().flat_map(|screen| &screen.parts).map(|part| part.id).collect();
        assert_ne!(ids.first(), ids.last(), "a press must reach the right window");
    }

    #[test]
    fn a_press_goes_to_the_control_as_the_windows_are_passed() {
        let mut reading = Reading::default();
        window(&mut reading, 7, "Thread", "Reply");
        window(&mut reading, 0, "Photon", "Send");
        let send = reading.screens().last().and_then(|screen| screen.parts.first()).map(|part| part.id);

        let finding = Finding {
            reading,
            part: send.unwrap_or(PartId(0)),
            press: true,
        };

        assert_eq!(finding.nth(), Some(1));
    }
}

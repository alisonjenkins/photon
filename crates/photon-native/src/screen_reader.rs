//! The desktop's screen reader on Linux, over the accessibility bus (AT-SPI), through AccessKit.
//!
//! [`connect`] waits for the desktop to say that a screen reader runs, on a thread that sleeps
//! until then. Until it does, the [`ScreenReader`] it returns drops what it is shown.

use std::sync::Arc;
use std::sync::Mutex;
use std::sync::PoisonError;

use accesskit::Action;
use accesskit::ActionHandler;
use accesskit::ActionRequest;
use accesskit::ActivationHandler;
use accesskit::DeactivationHandler;
use accesskit::Live;
use accesskit::Node;
use accesskit::NodeId;
use accesskit::Rect;
use accesskit::Toggled;
use accesskit::Tree;
use accesskit::TreeId;
use accesskit::TreeUpdate;
use accesskit_unix::Adapter;
use photon_platform::screen_reader::Asked;
use photon_platform::screen_reader::HearReader;
use photon_platform::screen_reader::Part;
use photon_platform::screen_reader::PartId;
use photon_platform::screen_reader::Role;
use photon_platform::screen_reader::Screen;
use photon_platform::screen_reader::ScreenReader;

/// The window that holds every part. No [`PartId`] is 0.
const WINDOW: NodeId = NodeId(0);

/// The most characters in one run of text: AccessKit counts them in a byte.
const RUN: usize = 255;

/// The way to the desktop's screen reader. `hear` gets what it asks, from another thread.
#[must_use]
pub fn connect(hear: HearReader) -> Arc<dyn ScreenReader> {
    let adapter = Adapter::new(
        Hearing(Arc::clone(&hear)),
        Hearing(Arc::clone(&hear)),
        Hearing(hear),
    );
    Arc::new(DesktopReader(Mutex::new(Way {
        adapter,
        screen: Screen::default(),
        said: 0,
    })))
}

struct DesktopReader(Mutex<Way>);

struct Way {
    adapter: Adapter,
    /// What was shown last: words to say are put in the window beside it.
    screen: Screen,
    /// How often something was said.
    said: u64,
}

impl Way {
    fn say(&mut self, words: &str) {
        self.said = self.said.wrapping_add(1);
        let (screen, id) = (&self.screen, news(self.said));
        self.adapter
            .update_if_active(|| tree(screen, Some((id, words))));
    }
}

impl ScreenReader for DesktopReader {
    fn show(&self, screen: &Screen) {
        let mut way = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        way.adapter.update_if_active(|| tree(screen, None));
        way.screen = screen.clone();
    }

    fn say(&self, words: &str) {
        let mut way = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        way.say(words);
    }

    fn window_focused(&self, focused: bool) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .adapter
            .update_window_focus_state(focused);
    }
}

/// Hands on what the screen reader asks.
struct Hearing(HearReader);

impl ActivationHandler for Hearing {
    /// The windows are read on the UI's thread, which shows them soon after.
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        (self.0)(Asked::Started);
        None
    }
}

impl DeactivationHandler for Hearing {
    fn deactivate_accessibility(&mut self) {
        (self.0)(Asked::Stopped);
    }
}

impl ActionHandler for Hearing {
    fn do_action(&mut self, request: ActionRequest) {
        if let Some(asked) = asked(&request) {
            (self.0)(asked);
        }
    }
}

/// What `request` asks of Photon, if it is something Photon does.
fn asked(request: &ActionRequest) -> Option<Asked> {
    if request.target_node == WINDOW {
        return None;
    }
    let part = PartId(request.target_node.0);
    match request.action {
        Action::Focus => Some(Asked::Focus(part)),
        Action::Click => Some(Asked::Press(part)),
        _ => None,
    }
}

/// The node with the words said the `nth` time. It is another one than the time before, as only
/// words that are new in the window are said: "yes" and then "yes" again would be said once.
const fn news(nth: u64) -> NodeId {
    NodeId(u64::MAX.wrapping_sub(nth % 2))
}

/// `screen` as AccessKit has it: a window with the parts in it, in order, and then the words to
/// say, which are gone from it when the screen is shown next.
fn tree(screen: &Screen, say: Option<(NodeId, &str)>) -> TreeUpdate {
    let mut window = Node::new(accesskit::Role::Window);
    window.set_label("Photon");
    window.set_children(
        screen
            .parts
            .iter()
            .map(|part| NodeId(part.id.0))
            .chain(say.map(|(id, _)| id))
            .collect::<Vec<_>>(),
    );
    let say = say.map(|(id, words)| {
        let mut node = Node::new(accesskit::Role::Label);
        node.set_value(words);
        node.set_live(Live::Polite);
        (id, node)
    });
    let parts = screen.parts.iter().flat_map(|part| {
        let mut node = node(part);
        let runs = runs(part);
        node.set_children(runs.iter().map(|(id, _)| *id).collect::<Vec<_>>());
        std::iter::once((NodeId(part.id.0), node)).chain(runs)
    });
    // A focus that is not among the parts would be an error, so it is looked up.
    let focus = screen
        .focus
        .filter(|focus| screen.parts.iter().any(|part| part.id == *focus))
        .map_or(WINDOW, |focus| NodeId(focus.0));
    TreeUpdate {
        nodes: std::iter::once((WINDOW, window)).chain(parts).chain(say).collect(),
        tree: Some(Tree::new(WINDOW)),
        tree_id: TreeId::ROOT,
        focus,
    }
}

/// What is typed in a field, in the runs of text that a screen reader goes through it by. A
/// field without any could only be read whole, and would not say what is typed or deleted.
fn runs(part: &Part) -> Vec<(NodeId, Node)> {
    let (Role::Field, Some(typed)) = (part.role, &part.typed) else {
        return Vec::new();
    };
    let characters: Vec<char> = typed.chars().collect();
    // A field with nothing in it has one run with nothing in it.
    let none: &[char] = &[];
    let lines = characters
        .split_inclusive(|character| *character == '\n')
        .flat_map(|line| line.chunks(RUN));
    let lines = lines.chain(characters.is_empty().then_some(none));
    lines
        .zip(1_u64..)
        .map(|(line, nth)| {
            let mut run = Node::new(accesskit::Role::TextRun);
            run.set_value(line.iter().collect::<String>());
            run.set_character_lengths(line.iter().map(|character| length(*character)).collect::<Vec<_>>());
            run.set_word_starts(word_starts(line));
            // Far from the parts' own ids, which are hashes, and the same while they are.
            (NodeId(part.id.0.rotate_left(17).wrapping_add(nth)), run)
        })
        .collect()
}

/// How many bytes `character` takes.
fn length(character: char) -> u8 {
    u8::try_from(character.len_utf8()).unwrap_or(1)
}

/// Where the words of `line` start, in characters.
fn word_starts(line: &[char]) -> Vec<u8> {
    let before = std::iter::once(&' ').chain(line);
    before
        .zip(line)
        .zip(0_u8..=u8::MAX)
        .filter(|((before, character), _)| before.is_whitespace() && !character.is_whitespace())
        .map(|(_, at)| at)
        .collect()
}

fn node(part: &Part) -> Node {
    let (role, on) = match part.role {
        Role::Words => (accesskit::Role::Label, None),
        Role::Button => (accesskit::Role::Button, None),
        Role::Tick(on) => (accesskit::Role::CheckBox, Some(on)),
        Role::Switch(on) => (accesskit::Role::Switch, Some(on)),
        Role::Choice(on) => (accesskit::Role::RadioButton, Some(on)),
        Role::Field => (accesskit::Role::TextInput, None),
        Role::Password => (accesskit::Role::PasswordInput, None),
    };
    let mut node = Node::new(role);
    let (left, top) = (f64::from(part.place.left), f64::from(part.place.top));
    node.set_bounds(Rect {
        x0: left,
        y0: top,
        x1: left + f64::from(part.place.width),
        y1: top + f64::from(part.place.height),
    });
    if part.role == Role::Words {
        // AccessKit reads a label's words from its value.
        node.set_value(part.name.as_str());
        return node;
    }
    node.set_label(part.name.as_str());
    node.add_action(Action::Focus);
    if let Some(on) = on {
        node.set_toggled(if on { Toggled::True } else { Toggled::False });
    }
    match part.role {
        Role::Field => {
            if let Some(typed) = &part.typed {
                node.set_value(typed.as_str());
            }
        }
        Role::Password => {}
        _ => node.add_action(Action::Click),
    }
    node
}

#[cfg(test)]
mod tests {
    use photon_platform::screen_reader::Place;

    use super::*;

    fn part(id: u64, role: Role, name: &str) -> Part {
        Part {
            id: PartId(id),
            role,
            name: name.to_owned(),
            typed: Some("typed".to_owned()),
            place: Place {
                left: 10.0,
                top: 20.0,
                width: 30.0,
                height: 5.0,
            },
        }
    }

    fn request(action: Action, node: NodeId) -> ActionRequest {
        ActionRequest {
            action,
            target_tree: TreeId::ROOT,
            target_node: node,
            data: None,
        }
    }

    #[test]
    fn the_window_holds_the_parts_in_order() {
        let screen = Screen {
            parts: vec![part(7, Role::Words, "Hello"), part(3, Role::Button, "Reply")],
            focus: Some(PartId(3)),
        };

        let update = tree(&screen, None);

        assert_eq!(update.focus, NodeId(3));
        let ids: Vec<_> = update.nodes.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, [WINDOW, NodeId(7), NodeId(3)]);
        let children = update.nodes.first().map(|(_, window)| window.children().to_vec());
        assert_eq!(children, Some(vec![NodeId(7), NodeId(3)]));
    }

    #[test]
    fn words_to_say_are_put_in_the_window_and_are_new_each_time() {
        let screen = Screen {
            parts: vec![part(7, Role::Words, "Hello")],
            focus: None,
        };

        let update = tree(&screen, Some((news(1), "Bob: yes")));

        let last = update.nodes.last();
        let last = last.map(|(id, node)| (*id, node.value(), node.live()));
        assert_eq!(last, Some((news(1), Some("Bob: yes"), Some(Live::Polite))));
        let children = update.nodes.first().map(|(_, window)| window.children().to_vec());
        assert_eq!(children, Some(vec![NodeId(7), news(1)]));
        assert_ne!(news(1), news(2));
    }

    #[test]
    fn a_focus_on_nothing_shown_is_the_windows() {
        let screen = Screen {
            parts: vec![part(7, Role::Words, "Hello")],
            focus: Some(PartId(3)),
        };
        assert_eq!(tree(&screen, None).focus, WINDOW);
    }

    #[test]
    fn a_password_is_never_told() {
        let node = node(&part(1, Role::Password, "Password"));
        assert_eq!((node.label(), node.value()), (Some("Password"), None));
    }

    /// Without a place, the screen reader cannot ask to move the focus there.
    #[test]
    fn every_part_has_its_place() {
        let place = Rect::new(10.0, 20.0, 40.0, 25.0);
        assert_eq!(node(&part(1, Role::Button, "All")).bounds(), Some(place));
        assert_eq!(node(&part(1, Role::Words, "All")).bounds(), Some(place));
    }

    fn typed(typed: &str) -> Vec<(String, Vec<u8>, Vec<u8>)> {
        let mut field = part(1, Role::Field, "Message");
        field.typed = Some(typed.to_owned());
        runs(&field)
            .into_iter()
            .map(|(_, run)| {
                let value = run.value().unwrap_or_default().to_owned();
                (value, run.character_lengths().to_vec(), run.word_starts().to_vec())
            })
            .collect()
    }

    #[test]
    fn what_is_typed_is_told_line_by_line() {
        assert_eq!(
            typed("so é\nto"),
            [
                ("so é\n".to_owned(), vec![1, 1, 1, 2, 1], vec![0, 3]),
                ("to".to_owned(), vec![1, 1], vec![0]),
            ]
        );
        assert_eq!(typed(""), [(String::new(), vec![], vec![])]);
    }

    #[test]
    fn a_long_line_is_told_in_several_runs() {
        let lengths: Vec<_> = typed(&"a".repeat(300)).into_iter().map(|run| run.1.len()).collect();
        assert_eq!(lengths, [255, 45]);
    }

    #[test]
    fn a_password_has_no_runs() {
        assert!(runs(&part(1, Role::Password, "Password")).is_empty());
    }

    #[test]
    fn a_box_says_whether_it_is_ticked() {
        assert_eq!(node(&part(1, Role::Tick(true), "All")).toggled(), Some(Toggled::True));
        assert_eq!(node(&part(1, Role::Choice(false), "All")).toggled(), Some(Toggled::False));
        assert_eq!(node(&part(1, Role::Button, "All")).toggled(), None);
    }

    #[test]
    fn only_what_photon_does_is_handed_on() {
        let five = NodeId(5);
        assert_eq!(asked(&request(Action::Click, five)), Some(Asked::Press(PartId(5))));
        assert_eq!(asked(&request(Action::Focus, five)), Some(Asked::Focus(PartId(5))));
        assert_eq!(asked(&request(Action::ScrollDown, five)), None);
        assert_eq!(asked(&request(Action::Click, WINDOW)), None);
    }
}

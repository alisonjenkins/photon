//! The hidden field, and the page's events that lead to and from it.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::Closure;
use web_sys::{
    CompositionEvent, Document, Event, FocusEvent, HtmlElement, HtmlInputElement, InputEvent,
    KeyboardEvent, KeyboardEventInit, TouchEvent,
};

use super::text::{Change, Composing, KEPT, changed};

/// The event the patched `iced_winit` sends the canvas once `data-typing` on it has changed.
const WANTED: &str = "photon-typing";

/// How far above or below the text cursor a finger still means the field that has it.
const NEAR: f64 = 60.0;

/// Let the page take text from every kind of keyboard, for as long as it is open.
///
/// # Errors
/// The browser's error value.
pub fn install() -> Result<(), JsValue> {
    let document = web_sys::window()
        .and_then(|window| window.document())
        .ok_or("no document")?;
    let typing = Rc::new(Typing {
        field: hidden_field(&document)?,
        canvas: RefCell::default(),
        composing: RefCell::default(),
        again: Cell::new(false),
    });
    // From the document down, so these come before the canvas's own listeners.
    listen(&document, WANTED, &typing, Typing::wanted)?;
    listen(&document, "focus", &typing, Typing::focused)?;
    listen(&document, "blur", &typing, Typing::blurred)?;
    listen(&document, "touchend", &typing, Typing::touched)?;
    let field = typing.field.clone();
    listen(&field, "keydown", &typing, Typing::key)?;
    listen(&field, "keyup", &typing, Typing::key)?;
    listen(&field, "compositionupdate", &typing, Typing::composed)?;
    listen(&field, "compositionend", &typing, Typing::finished)?;
    listen(&field, "beforeinput", &typing, Typing::line_ended)?;
    listen(&field, "input", &typing, Typing::given)?;
    Ok(())
}

fn listen<E: JsCast + wasm_bindgen::convert::FromWasmAbi + 'static>(
    target: &web_sys::EventTarget,
    name: &str,
    typing: &Rc<Typing>,
    heard: fn(&Typing, &E),
) -> Result<(), JsValue> {
    let typing = Rc::clone(typing);
    let listener = Closure::<dyn Fn(E)>::new(move |event: E| heard(&typing, &event));
    target.add_event_listener_with_callback_and_bool(
        name,
        listener.as_ref().unchecked_ref(),
        true,
    )?;
    listener.forget();
    Ok(())
}

/// A field that nobody sees or can press. Letters of 16 pixels keep a phone from zooming in.
fn hidden_field(document: &Document) -> Result<HtmlInputElement, JsValue> {
    let field: HtmlInputElement = document.create_element("input")?.unchecked_into();
    for (name, value) in [
        ("type", "text"),
        ("autocomplete", "off"),
        // The field never holds the start of a sentence, only what is typed now.
        ("autocapitalize", "off"),
        // Some browsers send what they check to a server.
        ("spellcheck", "false"),
        ("tabindex", "-1"),
        ("aria-hidden", "true"),
        (
            "style",
            "position:fixed;left:0;top:0;width:1px;height:1px;margin:0;padding:0;border:0;\
             outline:0;opacity:0;font-size:16px;pointer-events:none",
        ),
    ] {
        field.set_attribute(name, value)?;
    }
    field.set_value(KEPT);
    document.body().ok_or("no body")?.append_child(&field)?;
    Ok(field)
}

struct Typing {
    field: HtmlInputElement,
    /// The app's canvas while it wants text.
    canvas: RefCell<Option<HtmlElement>>,
    composing: RefCell<Composing>,
    /// The field is let go of only to be taken again.
    again: Cell<bool>,
}

impl Typing {
    /// The app wants text, wants it elsewhere, or wants none any more.
    fn wanted(&self, event: &Event) {
        let Some(canvas) = event
            .target()
            .and_then(|target| target.dyn_into::<HtmlElement>().ok())
        else {
            return;
        };
        let Some(place) = canvas.get_attribute("data-typing") else {
            let had = self.has_focus();
            self.canvas.replace(None);
            if had {
                let _ = canvas.focus();
            }
            return;
        };
        self.go_to(&canvas, &place);
        self.canvas.replace(Some(canvas));
        self.take_focus();
    }

    /// Puts the field where the text cursor is, as lists of words to choose from open beside
    /// it. `place` is `<text or secret> <x> <y> <height>`, from the canvas's corner.
    fn go_to(&self, canvas: &HtmlElement, place: &str) {
        let mut parts = place.split(' ');
        let kind = match parts.next() {
            Some("secret") => "password",
            _ => "text",
        };
        if self.field.type_() != kind {
            self.field.set_type(kind);
        }
        let mut number = || parts.next().and_then(|part| part.parse::<f64>().ok());
        let (Some(x), Some(y), Some(height)) = (number(), number(), number()) else {
            return;
        };
        let corner = canvas.get_bounding_client_rect();
        let style = self.field.style();
        for (name, value) in [
            ("left", corner.left() + x),
            ("top", corner.top() + y),
            ("height", height),
        ] {
            let _ = style.set_property(name, &format!("{value}px"));
        }
    }

    fn has_focus(&self) -> bool {
        let active = self.field.owner_document();
        active
            .and_then(|document| document.active_element())
            .is_some_and(|active| active == *self.field.as_ref())
    }

    fn take_focus(&self) {
        if !self.has_focus() {
            let _ = self.field.focus();
        }
    }

    fn is_canvas(&self, target: Option<web_sys::EventTarget>) -> bool {
        let canvas = self.canvas.borrow();
        canvas
            .as_ref()
            .zip(target)
            .is_some_and(|(canvas, target)| target == *canvas.as_ref())
    }

    fn is_field(&self, target: Option<web_sys::EventTarget>) -> bool {
        target.is_some_and(|target| target == *self.field.as_ref())
    }

    /// The page's focus came to the canvas, which passes it on, or back to the field, which the
    /// app is to know as its own.
    fn focused(&self, event: &FocusEvent) {
        if !event.is_trusted() {
            return;
        }
        if self.is_canvas(event.target()) {
            self.take_focus();
        } else if self.is_field(event.target()) && !self.again.get() {
            self.tell("focus");
        }
    }

    /// Between the canvas and the field the app keeps the focus. Gone from both it is lost.
    fn blurred(&self, event: &FocusEvent) {
        if !event.is_trusted() {
            return;
        }
        if self.is_canvas(event.target()) && self.is_field(event.related_target()) {
            event.stop_immediate_propagation();
        } else if self.is_field(event.target())
            && !self.is_canvas(event.related_target())
            && !self.again.get()
        {
            self.tell("blur");
        }
    }

    /// A finger was lifted. Where the text cursor is, that asks for the keyboard, which may
    /// have been put away; and Safari brings it up at no other time than this.
    fn touched(&self, event: &TouchEvent) {
        if !self.is_canvas(event.target()) {
            return;
        }
        let place = self.field.get_bounding_client_rect();
        let near = event.changed_touches().get(0).is_some_and(|touch| {
            let y = f64::from(touch.client_y());
            y > place.top() - NEAR && y < place.bottom() + NEAR
        });
        if !near {
            return;
        }
        self.again.set(true);
        if self.has_focus() {
            let _ = self.field.blur();
        }
        self.take_focus();
        self.again.set(false);
    }

    /// Tells the canvas of the focus, as the browser would.
    fn tell(&self, name: &str) {
        let canvas = self.canvas.borrow().clone();
        if let (Some(canvas), Ok(event)) = (canvas, Event::new(name)) {
            let _ = canvas.dispatch_event(&event);
        }
    }

    /// A key that types on its own goes to the canvas as it came. One that is part of a word
    /// being put together, or that the keyboard keeps to itself, is left to the field.
    fn key(&self, event: &KeyboardEvent) {
        let key = event.key();
        if event.is_composing() || matches!(&*key, "Dead" | "Process" | "Unidentified" | "") {
            return;
        }
        event.prevent_default();
        let same = KeyboardEventInit::new();
        same.set_key(&key);
        same.set_code(&event.code());
        same.set_location(event.location());
        same.set_repeat(event.repeat());
        same.set_ctrl_key(event.ctrl_key());
        same.set_shift_key(event.shift_key());
        same.set_alt_key(event.alt_key());
        same.set_meta_key(event.meta_key());
        self.send(&event.type_(), &same);
    }

    fn composed(&self, event: &CompositionEvent) {
        let word = event.data().unwrap_or_default();
        let change = self.composing.borrow_mut().update(&word);
        self.type_in(&change);
    }

    fn finished(&self, event: &CompositionEvent) {
        let word = event.data().unwrap_or_default();
        let change = self.composing.borrow_mut().finish(&word);
        self.type_in(&change);
        self.field.set_value(KEPT);
    }

    /// Enter from a keyboard that does not tell its keys, which changes no field of one line.
    fn line_ended(&self, event: &InputEvent) {
        if matches!(&*event.input_type(), "insertLineBreak" | "insertParagraph") {
            event.prevent_default();
            self.press("Enter");
        }
    }

    /// The field was given text outside a word being put together, or the back key was pressed.
    fn given(&self, event: &InputEvent) {
        if event.is_composing() || event.input_type() == "insertCompositionText" {
            return;
        }
        let change = changed(&self.field.value());
        self.field.set_value(KEPT);
        self.type_in(&change);
    }

    fn type_in(&self, change: &Change) {
        for _ in 0..change.erase {
            self.press("Backspace");
        }
        let mut letter = [0; 4];
        for typed in change.typed.chars() {
            self.press(typed.encode_utf8(&mut letter));
        }
    }

    fn press(&self, key: &str) {
        let pressed = KeyboardEventInit::new();
        pressed.set_key(key);
        self.send("keydown", &pressed);
        self.send("keyup", &pressed);
    }

    fn send(&self, name: &str, key: &KeyboardEventInit) {
        // Not kept borrowed: the app may answer at once that it wants no more text.
        let canvas = self.canvas.borrow().clone();
        let event = KeyboardEvent::new_with_keyboard_event_init_dict(name, key);
        if let (Some(canvas), Ok(event)) = (canvas, event) {
            let _ = canvas.dispatch_event(&event);
        }
    }
}

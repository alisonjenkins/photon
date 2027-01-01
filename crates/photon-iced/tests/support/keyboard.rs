//! A user interface that lives across several key presses, so the focus a Tab moves stays put
//! between them, as it does in a running window.

use iced::{Element, Size, Theme};
use iced_test::core::event;
use iced_test::core::keyboard::key::Named;
use iced_test::core::mouse;
use iced_test::core::renderer::{self, Headless};
use iced_test::core::shell;
use iced_test::core::widget::operation::{Operation, Outcome, black_box, focusable};
use iced_test::core::{Font, keyboard, window};
use iced_test::runtime::UserInterface;
use iced_test::runtime::user_interface::{self, Cache};
use iced_test::simulator;
use photon_iced::spoken;
use photon_platform::screen_reader::Screen;

type Renderer = iced::Renderer;

/// What the window keeps between views: the renderer and each widget's state.
pub struct Keyboard {
    renderer: Renderer,
    cache: Option<Cache>,
}

/// The keys the tests press.
#[derive(Debug, Clone, Copy)]
pub enum Key {
    Tab,
    ShiftTab,
    Enter,
    Space,
    Up,
    Down,
    Escape,
    Menu,
    ShiftF10,
}

impl Key {
    /// The key itself, and the modifiers held with it.
    const fn named(self) -> (Named, keyboard::Modifiers) {
        match self {
            Self::Tab => (Named::Tab, keyboard::Modifiers::empty()),
            Self::ShiftTab => (Named::Tab, keyboard::Modifiers::SHIFT),
            Self::Enter => (Named::Enter, keyboard::Modifiers::empty()),
            Self::Space => (Named::Space, keyboard::Modifiers::empty()),
            Self::Up => (Named::ArrowUp, keyboard::Modifiers::empty()),
            Self::Down => (Named::ArrowDown, keyboard::Modifiers::empty()),
            Self::Escape => (Named::Escape, keyboard::Modifiers::empty()),
            Self::Menu => (Named::ContextMenu, keyboard::Modifiers::empty()),
            Self::ShiftF10 => (Named::F10, keyboard::Modifiers::SHIFT),
        }
    }
}

impl Keyboard {
    pub fn new() -> Self {
        let renderer = iced_test::futures::futures::executor::block_on(Renderer::new(
            renderer::Settings {
                font: Font::new("Fira Sans"),
                ..renderer::Settings::default()
            },
            None,
        ))
        .expect("a headless renderer");
        Self {
            renderer,
            cache: Some(Cache::default()),
        }
    }

    /// Press `key` on `view` and return the messages the widgets published. Tab and Shift+Tab
    /// that no widget takes run iced's focus operations, as the shell does.
    pub fn press<M>(&mut self, view: Element<'_, M, Theme, Renderer>, key: Key) -> Vec<M> {
        let mut ui = UserInterface::build(
            view,
            Size::new(800.0, 600.0),
            self.cache.take().unwrap_or_default(),
            &mut self.renderer,
        );
        let mut messages = shell::Bus::new();
        let (named, modifiers) = key.named();
        let mut pressed = simulator::press_key(named, None);
        if let iced::Event::Keyboard(keyboard::Event::KeyPressed {
            modifiers: held, ..
        }) = &mut pressed
        {
            *held = modifiers;
        }
        let (_, statuses) = ui.update(
            &window::Headless,
            &shell::Waker::noop(),
            &[pressed, simulator::release_key(named)],
            mouse::Cursor::Unavailable,
            &mut self.renderer,
            &mut messages,
        );
        let taken = statuses.first() == Some(&event::Status::Captured);
        match key {
            Key::Tab if !taken => {
                self.operate(&mut ui, Box::new(photon_iced::near_rows::focus_next()));
            }
            Key::ShiftTab if !taken => {
                self.operate(&mut ui, Box::new(photon_iced::near_rows::focus_previous()));
            }
            _ => {}
        }
        self.cache = Some(ui.into_cache());
        messages.into_iter().collect()
    }

    /// Move the focus to the widget with this id, as `iced::widget::operation::focus` does.
    pub fn focus<M>(&mut self, view: Element<'_, M, Theme, Renderer>, id: &'static str) {
        let mut ui = UserInterface::build(
            view,
            Size::new(800.0, 600.0),
            self.cache.take().unwrap_or_default(),
            &mut self.renderer,
        );
        self.operate(
            &mut ui,
            Box::new(focusable::focus(iced_test::core::widget::Id::new(id))),
        );
        self.cache = Some(ui.into_cache());
    }

    /// What a screen reader is told of `view`.
    pub fn read<M>(&mut self, view: Element<'_, M, Theme, Renderer>) -> Vec<Screen> {
        self.read_at(Size::new(1024.0, 768.0), view)
    }

    /// What a screen reader is told of `view` in a window of `size`.
    pub fn read_at<M>(
        &mut self,
        size: Size,
        view: Element<'_, M, Theme, Renderer>,
    ) -> Vec<Screen> {
        let mut ui = UserInterface::build(view, size, Cache::default(), &mut self.renderer);
        let mut read = spoken::read();
        ui.operate(&self.renderer, &mut black_box::<Vec<Screen>, ()>(&mut read));
        match read.finish() {
            Outcome::Some(screens) => screens,
            Outcome::None | Outcome::Chain(_) => Vec::new(),
        }
    }

    /// Run `operation` on `view`, then draw a frame, and return the messages the widgets
    /// published.
    pub fn run<M>(
        &mut self,
        view: Element<'_, M, Theme, Renderer>,
        operation: Box<dyn Operation>,
    ) -> Vec<M> {
        let mut ui = UserInterface::build(
            view,
            Size::new(800.0, 600.0),
            self.cache.take().unwrap_or_default(),
            &mut self.renderer,
        );
        self.operate(&mut ui, operation);
        let mut messages = shell::Bus::new();
        let frame = window::Event::RedrawRequested(iced::time::Instant::now());
        ui.update(
            &window::Headless,
            &shell::Waker::noop(),
            &[iced::Event::Window(frame)],
            mouse::Cursor::Unavailable,
            &mut self.renderer,
            &mut messages,
        );
        self.cache = Some(ui.into_cache());
        messages.into_iter().collect()
    }

    /// The mouse cursor `view` asks for with the pointer at `position`.
    pub fn cursor_over<M>(
        &mut self,
        view: Element<'_, M, Theme, Renderer>,
        position: iced::Point,
    ) -> mouse::Interaction {
        let mut ui = UserInterface::build(
            view,
            Size::new(800.0, 600.0),
            self.cache.take().unwrap_or_default(),
            &mut self.renderer,
        );
        let mut messages = shell::Bus::new();
        let (state, _) = ui.update(
            &window::Headless,
            &shell::Waker::noop(),
            &[iced::Event::Mouse(mouse::Event::CursorMoved { position })],
            mouse::Cursor::Available(position),
            &mut self.renderer,
            &mut messages,
        );
        self.cache = Some(ui.into_cache());
        match state {
            user_interface::State::Updated {
                mouse_interaction, ..
            } => mouse_interaction,
            user_interface::State::Outdated => mouse::Interaction::None,
        }
    }

    fn operate<'a, M: 'a>(
        &self,
        ui: &mut UserInterface<'a, M, Theme, Renderer>,
        first: Box<dyn Operation>,
    ) {
        let mut current = Some(first);
        while let Some(mut operation) = current.take() {
            ui.operate(&self.renderer, operation.as_mut());
            if let Outcome::Chain(next) = operation.finish() {
                current = Some(next);
            }
        }
    }
}

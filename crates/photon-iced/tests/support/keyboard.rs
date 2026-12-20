//! A user interface that lives across several key presses, so the focus a Tab moves stays put
//! between them, as it does in a running window.

use iced::{Element, Size, Theme};
use iced_test::core::mouse;
use iced_test::core::renderer::{self, Headless};
use iced_test::core::shell;
use iced_test::core::widget::operation::{self, Operation, Outcome};
use iced_test::core::{Font, keyboard, window};
use iced_test::runtime::UserInterface;
use iced_test::runtime::user_interface::{self, Cache};
use iced_test::simulator;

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
    /// run iced's focus operations, as the shell does when no widget takes the key.
    pub fn press<M>(&mut self, view: Element<'_, M, Theme, Renderer>, key: Key) -> Vec<M> {
        let mut ui = UserInterface::build(
            view,
            Size::new(800.0, 600.0),
            self.cache.take().unwrap_or_default(),
            &mut self.renderer,
        );
        let mut messages = shell::Bus::new();
        match key {
            Key::Tab => self.operate(&mut ui, Box::new(operation::focusable::focus_next())),
            Key::ShiftTab => {
                self.operate(&mut ui, Box::new(operation::focusable::focus_previous()));
            }
            Key::Enter | Key::Space => {
                let named = if matches!(key, Key::Enter) {
                    keyboard::key::Named::Enter
                } else {
                    keyboard::key::Named::Space
                };
                let _ = ui.update(
                    &window::Headless,
                    &shell::Waker::noop(),
                    &[
                        simulator::press_key(named, None),
                        simulator::release_key(named),
                    ],
                    mouse::Cursor::Unavailable,
                    &mut self.renderer,
                    &mut messages,
                );
            }
        }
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

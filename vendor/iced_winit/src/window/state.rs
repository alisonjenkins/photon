use crate::conversion;
use crate::core::renderer;
use crate::core::{Color, Size};
use crate::core::{mouse, theme, window};
use crate::graphics::Viewport;
use crate::program::{self, Program};

use winit::event::{Touch, TouchPhase, WindowEvent};
use winit::window::Window;

use std::fmt::{Debug, Formatter};

/// Where the mouse or the finger is.
#[derive(Debug, Default)]
struct Pointer {
    position: Option<winit::dpi::PhysicalPosition<f64>>,
    /// Photon change: the finger is off the glass, but the widgets have yet to hear of it.
    lifted: bool,
}

impl Pointer {
    fn moved(&mut self, position: winit::dpi::PhysicalPosition<f64>) {
        self.position = Some(position);
        self.lifted = false;
    }

    fn touched(&mut self, position: winit::dpi::PhysicalPosition<f64>, phase: TouchPhase) {
        self.moved(position);
        self.lifted = matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled);
    }

    fn forget_lifted(&mut self) -> bool {
        if !self.lifted {
            return false;
        }
        *self = Self::default();
        true
    }
}

/// The state of the window of a [`Program`].
pub struct State<P: Program>
where
    P::Theme: theme::Base,
{
    title: String,
    viewport: Viewport,
    surface_version: u64,
    pointer: Pointer,
    modifiers: winit::keyboard::ModifiersState,
    theme: Option<P::Theme>,
    theme_mode: theme::Mode,
    default_theme: P::Theme,
    style: theme::Style,
}

impl<P: Program> Debug for State<P>
where
    P::Theme: theme::Base,
{
    fn fmt(&self, f: &mut Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("window::State")
            .field("title", &self.title)
            .field("viewport", &self.viewport)
            .field("pointer", &self.pointer)
            .field("style", &self.style)
            .finish()
    }
}

impl<P: Program> State<P>
where
    P::Theme: theme::Base,
{
    /// Creates a new [`State`] for the provided [`Program`]'s `window`.
    pub fn new(
        program: &program::Instance<P>,
        window_id: window::Id,
        window: &Window,
        system_theme: theme::Mode,
    ) -> Self {
        let title = program.title(window_id);
        let scale_factor = program.scale_factor(window_id);
        let theme = program.theme(window_id);
        let theme_mode = theme.as_ref().map(theme::Base::mode).unwrap_or_default();
        let default_theme = <P::Theme as theme::Base>::default(system_theme);
        let style = program.style(theme.as_ref().unwrap_or(&default_theme));

        let viewport = {
            let physical_size = window.inner_size();

            Viewport::with_physical_size(
                Size::new(physical_size.width, physical_size.height),
                renderer::Scale {
                    window: window.scale_factor() as f32,
                    application: scale_factor,
                },
            )
        };

        Self {
            title,
            viewport,
            surface_version: 0,
            pointer: Pointer::default(),
            modifiers: winit::keyboard::ModifiersState::default(),
            theme,
            theme_mode,
            default_theme,
            style,
        }
    }

    pub fn viewport(&self) -> &Viewport {
        &self.viewport
    }

    pub fn surface_version(&self) -> u64 {
        self.surface_version
    }

    pub fn physical_size(&self) -> Size<u32> {
        self.viewport.physical_size()
    }

    pub fn logical_size(&self) -> Size<f32> {
        self.viewport.logical_size()
    }

    pub fn scale(&self) -> renderer::Scale {
        self.viewport.scale()
    }

    pub fn scale_factor(&self) -> f32 {
        self.viewport.scale_factor()
    }

    pub fn cursor(&self) -> mouse::Cursor {
        self.pointer
            .position
            .map(|cursor_position| {
                conversion::cursor_position(cursor_position, self.viewport.scale_factor())
            })
            .map(mouse::Cursor::Available)
            .unwrap_or(mouse::Cursor::Unavailable)
    }

    pub fn modifiers(&self) -> winit::keyboard::ModifiersState {
        self.modifiers
    }

    pub fn theme(&self) -> &P::Theme {
        self.theme.as_ref().unwrap_or(&self.default_theme)
    }

    pub fn theme_mode(&self) -> theme::Mode {
        self.theme_mode
    }

    pub fn background_color(&self) -> Color {
        self.style.background_color
    }

    pub fn text_color(&self) -> Color {
        self.style.text_color
    }

    pub fn update(&mut self, program: &program::Instance<P>, window: &Window, event: &WindowEvent) {
        match event {
            WindowEvent::Resized(new_size) => {
                let size = Size::new(new_size.width, new_size.height);

                self.viewport = Viewport::with_physical_size(
                    size,
                    renderer::Scale {
                        window: window.scale_factor() as f32,
                        application: self.viewport.scale().application,
                    },
                );
                self.surface_version += 1;
            }
            WindowEvent::ScaleFactorChanged {
                scale_factor: new_scale_factor,
                ..
            } => {
                let size = self.viewport.physical_size();

                self.viewport = Viewport::with_physical_size(
                    size,
                    renderer::Scale {
                        window: *new_scale_factor as f32,
                        application: self.viewport.scale().application,
                    },
                );
                self.surface_version += 1;
            }
            WindowEvent::CursorMoved { position, .. } => self.pointer.moved(*position),
            WindowEvent::Touch(Touch {
                location, phase, ..
            }) => self.pointer.touched(*location, *phase),
            WindowEvent::CursorLeft { .. } => self.pointer = Pointer::default(),
            WindowEvent::ModifiersChanged(new_modifiers) => {
                self.modifiers = new_modifiers.state();
            }
            WindowEvent::ThemeChanged(theme) => {
                self.default_theme =
                    <P::Theme as theme::Base>::default(conversion::theme_mode(*theme));

                if self.theme.is_none() {
                    self.style = program.style(&self.default_theme);
                    crate::redraw::request(window);
                }
            }
            _ => {}
        }
    }

    /// Photon change: forgets where a finger was once the widgets handled its lift, so nothing
    /// stays hovered. Tells whether there was one; the window then needs a redraw.
    pub fn forget_lifted_finger(&mut self) -> bool {
        self.pointer.forget_lifted()
    }

    pub fn synchronize(
        &mut self,
        program: &program::Instance<P>,
        window_id: window::Id,
        window: &Window,
    ) {
        // Update window title
        let new_title = program.title(window_id);

        if self.title != new_title {
            window.set_title(&new_title);
            self.title = new_title;
        }

        // Update scale factor
        let new_scale_factor = program.scale_factor(window_id);

        if self.viewport.scale().application != new_scale_factor {
            self.viewport = Viewport::with_physical_size(
                self.viewport.physical_size(),
                renderer::Scale {
                    window: window.scale_factor() as f32,
                    application: new_scale_factor,
                },
            );
        }

        // Update theme and appearance
        self.theme = program.theme(window_id);
        self.style = program.style(self.theme());

        let new_mode = self
            .theme
            .as_ref()
            .map(theme::Base::mode)
            .unwrap_or_default();

        if self.theme_mode != new_mode {
            #[cfg(not(target_os = "linux"))]
            {
                window.set_theme(conversion::window_theme(new_mode));

                // Assume the old mode matches the system one
                // We will be notified otherwise
                if new_mode == theme::Mode::None {
                    self.default_theme = <P::Theme as theme::Base>::default(self.theme_mode);

                    if self.theme.is_none() {
                        self.style = program.style(&self.default_theme);
                    }
                }
            }

            #[cfg(target_os = "linux")]
            {
                // mundy always notifies system theme changes, so we
                // just restore the default theme mode.
                let new_mode = if new_mode == theme::Mode::None {
                    theme::Base::mode(&self.default_theme)
                } else {
                    new_mode
                };

                window.set_theme(conversion::window_theme(new_mode));
            }

            self.theme_mode = new_mode;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Pointer, TouchPhase};
    use winit::dpi::PhysicalPosition;

    const AT: PhysicalPosition<f64> = PhysicalPosition { x: 3.0, y: 4.0 };

    #[test]
    fn a_lifted_finger_is_there_for_its_lift_and_gone_after() {
        let mut pointer = Pointer::default();
        for phase in [TouchPhase::Ended, TouchPhase::Cancelled] {
            pointer.touched(AT, TouchPhase::Started);
            assert!(!pointer.forget_lifted());
            pointer.touched(AT, phase);
            assert_eq!(pointer.position, Some(AT));
            assert!(pointer.forget_lifted());
            assert_eq!(pointer.position, None);
            assert!(!pointer.forget_lifted());
        }
    }

    #[test]
    fn a_mouse_stays_where_it_is() {
        let mut pointer = Pointer::default();
        pointer.touched(AT, TouchPhase::Ended);
        pointer.moved(AT);
        assert!(!pointer.forget_lifted());
        assert_eq!(pointer.position, Some(AT));
    }
}

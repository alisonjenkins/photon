//! Translate in a message's menu, and the translation under the message (spec 021 B68).

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::Row;
use iced::widget::container;
use iced::widget::popover;
use iced::widget::popover::Position;
use iced::widget::scrollable;
use iced::widget::text;
use photon_api::EventId;
use photon_api::translations::Language;
use photon_api::translations::Translation;
use photon_api::translations::TranslationAsk;
use photon_api::translations::TranslationState;
use photon_api::translations::TranslationsVm;
use photon_text::tr;

use crate::focusable_button::focusable_button;
use crate::look;
use crate::shell::Message;

/// The menu line that translates a message.
pub const TRANSLATE: &str = "Translate";
/// Takes the translation away again.
pub const HIDE_TRANSLATION: &str = "Hide translation";
/// In place of a language nobody could tell.
pub const PICK_LANGUAGE: &str = "Pick its language";
/// Said while it is translated.
pub const TRANSLATING: &str = "Translating…";
/// Said when there is nothing to translate.
pub const SAME: &str = "It seems to be in this language already. If it is not, pick its language.";

/// Said before a language is fetched.
const EXPLAINED: &str = "This computer translates it: the message is sent nowhere. The \
    languages are fetched first, once, from Mozilla's server, which makes them for Firefox.";

/// How wide the words may get.
const WIDEST: u32 = 480;
const LIST_WIDTH: u32 = 220;
const LIST_HEIGHT: u32 = 280;

/// One of the two languages of a translation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    From,
    Into,
}

/// Something about translations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TranslationMsg {
    Ask(EventId, TranslationAsk),
    /// What was asked for is there, or cannot be.
    Asked,
    Hide(EventId),
    /// Open the list of languages for this side, or close it.
    Languages(EventId, Side),
    CloseLanguages,
}

/// The translations as the iced GUI draws them.
#[derive(Debug, Default)]
pub struct TranslationsArea {
    vm: TranslationsVm,
    /// The list of languages that is open.
    open: Option<(EventId, Side)>,
}

const fn send(message: TranslationMsg) -> Message {
    Message::Translation(message)
}

impl TranslationsArea {
    pub fn show(&mut self, vm: TranslationsVm) {
        self.vm = vm;
    }

    /// Opens the list of `side` for `event`, or closes it when it is open.
    pub fn languages(&mut self, event: EventId, side: Side) {
        let wanted = Some((event, side));
        self.open = if self.open == wanted { None } else { wanted };
    }

    pub fn close(&mut self) {
        self.open = None;
    }

    /// The menu line for `event`; `None` where nothing can be translated.
    #[must_use]
    pub fn offer(&self, event: &EventId) -> Option<(&'static str, Message)> {
        if self.vm.from.is_empty() {
            return None;
        }
        Some(if self.vm.messages.contains_key(event) {
            (tr(HIDE_TRANSLATION), send(TranslationMsg::Hide(event.clone())))
        } else {
            let ask = TranslationMsg::Ask(event.clone(), TranslationAsk::default());
            (tr(TRANSLATE), send(ask))
        })
    }

    /// Whether no message is translated.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.vm.messages.is_empty()
    }

    /// The translation of `event`, by which its row is measured anew.
    #[must_use]
    pub fn of(&self, event: &EventId) -> Option<&Translation> {
        self.vm.messages.get(event)
    }

    /// What is under the message `event`, whose words are drawn `scale` times as large as usual.
    #[must_use]
    pub fn view<'a>(&'a self, event: &EventId, scale: f32) -> Option<Element<'a, Message>> {
        let translation = self.of(event)?;
        let small = |words: String| text(words).size(12).style(look::quiet_text).boxed();
        let hide = focusable_button(text(tr!("Hide")).size(12), send(TranslationMsg::Hide(event.clone())))
            .padding([2, 6])
            .style(look::ghost);
        let head = Row::new()
            .push(small(tr!("From").to_owned()))
            .push(self.side(event, Side::From, translation.from.as_deref()))
            .push(small("into".to_owned()))
            .push(self.side(event, Side::Into, Some(&translation.into)))
            .push(hide.boxed())
            .spacing(4)
            .align_y(Center);
        let mut lines = Column::<Element<'a, Message>>::new().spacing(4).push(head.boxed());
        lines = match &translation.state {
            // The head asks for it.
            TranslationState::WhichLanguage => lines,
            TranslationState::Same => lines.push(small(tr(SAME).to_owned())),
            TranslationState::NeedsModel { bytes } => {
                let ask = TranslationAsk {
                    fetch: true,
                    ..TranslationAsk::default()
                };
                let label = tr!("Fetch {size} MB", size = bytes.div_ceil(1_000_000));
                let fetch = focusable_button(
                    text(label).size(look::size::SMALL),
                    send(TranslationMsg::Ask(event.clone(), ask)),
                )
                .padding([6, 12])
                .style(look::primary);
                lines.push(small(tr(EXPLAINED).to_owned())).push(fetch.boxed())
            }
            TranslationState::Fetching { percent } => {
                lines.push(small(tr!("Fetching the languages: {percent} %", percent = percent)))
            }
            TranslationState::Working => lines.push(small(tr(TRANSLATING).to_owned())),
            TranslationState::Done(said) => lines.push(
                text(said.to_string())
                    .size(look::size::BODY * scale)
                    .style(look::main_text)
                    .selectable(true)
                    .boxed(),
            ),
            TranslationState::Failed { reason } => lines.push(
                text(tr!("It could not be translated: {reason}.", reason = reason))
                    .size(12)
                    .style(look::alarm_text)
                    .boxed(),
            ),
        };
        Some(container(lines).width(Fit.max(WIDEST)).boxed())
    }

    /// The language of one side, which opens the list of the others.
    fn side<'a>(&'a self, event: &EventId, side: Side, code: Option<&str>) -> Element<'a, Message> {
        let all = match side {
            Side::From => &self.vm.from,
            Side::Into => &self.vm.into,
        };
        let known = all.iter().find(|language| Some(&*language.code) == code);
        let label = known.map_or_else(|| tr(PICK_LANGUAGE), |language| &*language.name);
        let button = focusable_button(
            text(format!("{label} ▾")).size(12),
            send(TranslationMsg::Languages(event.clone(), side)),
        )
        .padding([2, 6])
        .style(look::secondary);
        let is_open = self.open.as_ref().is_some_and(|(of, open)| of == event && *open == side);
        popover(button, is_open.then(|| list(event, side, all)))
            .position(Position::Bottom)
            .gap(4)
            .on_close(send(TranslationMsg::CloseLanguages))
            .boxed()
    }
}

fn list<'a>(event: &EventId, side: Side, all: &'a [Language]) -> Element<'a, Message> {
    let lines = all.iter().map(|language| {
        let code = Some(language.code.clone());
        let ask = match side {
            Side::From => TranslationAsk {
                from: code,
                ..TranslationAsk::default()
            },
            Side::Into => TranslationAsk {
                into: code,
                ..TranslationAsk::default()
            },
        };
        focusable_button(
            text(&*language.name).size(look::size::SMALL),
            send(TranslationMsg::Ask(event.clone(), ask)),
        )
        .width(Fill)
        .padding([5, 10])
        .style(look::plain_row)
        .boxed()
    });
    container(scrollable(Column::with_children(lines)).spacing(look::space::BESIDE_BAR))
        .width(LIST_WIDTH)
        .height(Fit.max(LIST_HEIGHT))
        .padding(4)
        .style(look::raised)
        .boxed()
}

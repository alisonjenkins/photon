//! The list of the account's sessions (parity row A1): rename, verify and sign them out.
//!
//! The list is the core's ([`photon_api::sessions::SessionsApi`]). The area keeps that copy,
//! and what is being typed: a session's new name, or the password a sign-out needs.

use std::collections::BTreeSet;

use iced::Center;
use iced::Element;
use iced::Fill;
use iced::Fit;
use iced::Widget as _;
use iced::widget::Column;
use iced::widget::Row;
use iced::widget::Space;
use iced::widget::column;
use iced::widget::container;
use iced::widget::row;
use iced::widget::scrollable;
use iced::widget::text;
use photon_api::DeviceId;
use photon_api::session::Password;
use photon_api::sessions::EndSession;
use photon_api::sessions::SessionRow;
use photon_api::sessions::SessionTrust;
use photon_api::sessions::SessionsVm;
use photon_text::tr;
use photon_text::trn;

use crate::field::text_input;
use crate::focusable_button::focusable_button;
use crate::focusable_controls::bare_checkbox;
use crate::focusable_controls::focusable_checkbox;
use crate::look;
use crate::shell::Handoff;
use crate::shell::LINK_NOT_OPENED;
use crate::shell::Message;

/// The new name's field, which takes focus when a rename starts.
pub const NAME_FIELD: &str = "session-name";
/// The password's field, which takes focus when a sign-out needs it.
pub const PASSWORD_FIELD: &str = "session-password";

const WIDTH: f32 = 640.0;
const LIST_HEIGHT: f32 = 420.0;

/// What the list of sessions reacts to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SessionsMsg {
    /// Open the list, or read it again.
    Open,
    /// The user said that these new sessions are theirs.
    Accept(Vec<DeviceId>),
    /// The list was read, or a rename ended; the core has published it.
    Changed,
    Close,
    /// Edit a session's name.
    Rename(DeviceId),
    /// Text typed into the name.
    Name(String),
    SaveName,
    /// Leave the name as it was.
    KeepName,
    /// Verify a session.
    Verify(DeviceId),
    /// Choose a session to sign out with others, or no longer.
    Choose(DeviceId, bool),
    /// Choose every session but this one, or none.
    ChooseAll(bool),
    /// Ask whether to sign sessions out.
    AskEnd(Vec<DeviceId>),
    /// Text typed into the password.
    Password(Handoff<Password>),
    /// The user said yes.
    End,
    /// The user said no.
    Keep,
    /// A sign-out ended; the web page to go on at, if there is one.
    Ended(Option<std::sync::Arc<str>>),
}

/// The list as the iced GUI draws it.
#[derive(Debug, Default)]
pub struct SessionsArea {
    list: Option<SessionsVm>,
    /// The session being renamed, and its new name as typed.
    renaming: Option<(DeviceId, String)>,
    password: Option<Password>,
    /// The sessions chosen to sign out together.
    chosen: BTreeSet<DeviceId>,
    /// The web page a sign-out goes on at would not open.
    page_failed: bool,
}

const fn send(message: SessionsMsg) -> Message {
    Message::Sessions(message)
}

impl SessionsArea {
    /// Take the core's list: `None` while it is closed.
    pub fn show(&mut self, list: Option<&SessionsVm>) {
        self.list = list.cloned();
        if self.ending().is_none() {
            self.password = None;
        }
        // One that was signed out is chosen no longer.
        let listed: BTreeSet<_> = self.others().map(|row| row.device.clone()).collect();
        self.chosen.retain(|device| listed.contains(device));
        if self.list.is_none() {
            self.renaming = None;
            self.page_failed = false;
        }
    }

    /// Whether the list is open.
    #[must_use]
    pub const fn is_open(&self) -> bool {
        self.list.is_some()
    }

    /// The session of the list on `device`.
    #[must_use]
    pub fn row(&self, device: &DeviceId) -> Option<&SessionRow> {
        self.list
            .as_ref()?
            .rows
            .iter()
            .find(|row| row.device == *device)
    }

    /// The sessions of the list but this one.
    fn others(&self) -> impl Iterator<Item = &SessionRow> {
        self.list
            .iter()
            .flat_map(|list| list.rows.iter())
            .filter(|row| !row.current)
    }

    /// Choose the session on `device` to sign out with others, or no longer.
    pub fn choose(&mut self, device: DeviceId, chosen: bool) {
        if chosen {
            self.chosen.insert(device);
        } else {
            self.chosen.remove(&device);
        }
    }

    /// Choose every session but this one, or none.
    pub fn choose_all(&mut self, all: bool) {
        self.chosen = self
            .others()
            .filter(|_| all)
            .map(|row| row.device.clone())
            .collect();
    }

    /// The sign-out the user is asked about.
    #[must_use]
    pub fn ending(&self) -> Option<&EndSession> {
        self.list.as_ref()?.ending.as_ref()
    }

    /// Edit the name of the session on `device`.
    pub fn rename(&mut self, device: DeviceId) {
        let name = self.row(&device).map(|row| row.name.to_string());
        self.renaming = name.map(|name| (device, name));
    }

    /// The name was typed into.
    pub fn set_name(&mut self, typed: String) {
        if let Some((_, name)) = &mut self.renaming {
            *name = typed;
        }
    }

    /// Stop editing a name: the session and the name as typed.
    pub const fn take_name(&mut self) -> Option<(DeviceId, String)> {
        self.renaming.take()
    }

    /// The password was typed into.
    pub fn set_password(&mut self, password: Password) {
        self.password = Some(password);
    }

    /// The password as typed, which the area forgets.
    pub const fn take_password(&mut self) -> Option<Password> {
        self.password.take()
    }

    /// Whether the web page a sign-out goes on at would not open.
    pub const fn set_page_failed(&mut self, failed: bool) {
        self.page_failed = failed;
    }

    /// The list, or `None` while it is closed.
    #[must_use]
    pub fn card(&self) -> Option<Element<'_, Message>> {
        let list = self.list.as_ref()?;
        let header = row![
            text(tr!("Your sessions"))
                .size(look::size::TITLE)
                .style(look::main_text),
            Space::new().width(Fill),
            small_button(tr!("Refresh"), SessionsMsg::Open),
            small_button(tr!("Close sessions"), SessionsMsg::Close),
        ]
        .spacing(8)
        .align_y(Center);
        let mut card = Column::<Element<'_, Message>>::new()
            .push(header.boxed())
            .spacing(12);
        if self.page_failed {
            card = card.push(failure(tr(LINK_NOT_OPENED).to_owned()));
        } else if let Some(notice) = list.notice {
            card = card.push(if notice.is_failure() {
                failure(notice.to_string())
            } else {
                quiet(notice.to_string())
            });
        }
        if list.reading && list.rows.is_empty() {
            card = card.push(quiet(tr!("Reading your sessions…").to_owned()));
        }
        if self.others().nth(1).is_some() {
            card = card.push(self.together(list));
        }
        let mut rows = Column::<Element<'_, Message>>::new().width(Fill);
        for (index, session) in list.rows.iter().enumerate() {
            if index > 0 {
                rows = rows.push(
                    container(Space::new().width(Fill).height(1))
                        .style(look::hairline)
                        .boxed(),
                );
            }
            rows = rows.push(self.session(session, list));
        }
        card = card.push(
            scrollable(container(rows).padding([0, 12]))
                .height(Fit.max(LIST_HEIGHT))
                .boxed(),
        );
        Some(container(card).padding(16).width(Fit.max(WIDTH)).boxed())
    }

    fn session<'a>(
        &'a self,
        session: &'a SessionRow,
        list: &'a SessionsVm,
    ) -> Element<'a, Message> {
        if let Some((device, name)) = &self.renaming
            && *device == session.device
        {
            return rename_row(name);
        }
        let mut words = column![
            text(session.name.to_string())
                .size(look::size::BODY)
                .style(look::main_text),
            trust_line(session),
        ]
        .spacing(2)
        .width(Fill);
        if let Some(seen) = &session.last_seen {
            words = words.push(quiet(seen.to_string()));
        }
        let ending = list
            .ending
            .as_ref()
            .filter(|ending| *ending.devices == [session.device.clone()]);
        if let Some(ending) = ending {
            let question = tr!(
                "Sign out {name}? It has to sign in again to use this account.",
                name = session.name
            );
            return column![words, self.question(question, ending, list.busy)]
                .spacing(8)
                .padding([10, 0])
                .boxed();
        }
        let mut buttons = Row::<Element<'_, Message>>::new().spacing(8);
        if !list.busy {
            let device = || session.device.clone();
            buttons = buttons.push(small_button(tr!("Rename"), SessionsMsg::Rename(device())));
            if session.can_verify() {
                buttons = buttons.push(small_button(tr!("Verify"), SessionsMsg::Verify(device())));
            }
            buttons = buttons.push(small_button(tr!("Sign out…"), SessionsMsg::AskEnd(vec![device()])));
        }
        let several = self.others().nth(1).is_some();
        let choice = (several && !session.current).then(|| {
            let device = session.device.clone();
            bare_checkbox(session.name.to_string(), self.chosen.contains(&device), move |chosen| {
                send(SessionsMsg::Choose(device.clone(), chosen))
            })
        });
        Row::new()
            .extend(choice)
            .push(words.boxed())
            .push(buttons.boxed())
            .spacing(16)
            .padding([10, 0])
            .align_y(Center)
            .boxed()
    }

    /// Choosing several sessions, and signing them out together.
    fn together<'a>(&'a self, list: &'a SessionsVm) -> Element<'a, Message> {
        if let Some(ending) = &list.ending
            && ending.devices.len() > 1
        {
            let count = ending.devices.len();
            let question = trn!(
                count,
                "Sign out one session? It has to sign in again to use this account.",
                "Sign out {n} sessions? They have to sign in again to use this account."
            );
            return self.question(question, ending, list.busy);
        }
        let others = self.others().count();
        let all = self.chosen.len() == others;
        let mut line = Row::<Element<'_, Message>>::new()
            .push(focusable_checkbox(
                tr!("Choose all but this one"),
                all,
                |all| send(SessionsMsg::ChooseAll(all)),
            ))
            .push(Space::new().width(Fill).boxed())
            .spacing(8)
            .align_y(Center);
        if !self.chosen.is_empty() && !list.busy {
            let ask = SessionsMsg::AskEnd(self.chosen.iter().cloned().collect());
            let label = trn!(self.chosen.len(), "Sign out 1 chosen…", "Sign out {n} chosen…");
            line = line.push(
                focusable_button(text(label).size(look::size::SMALL), send(ask))
                    .padding([4, 10])
                    .style(look::secondary)
                    .boxed(),
            );
        }
        line.boxed()
    }

    /// `question`, whether to sign out, with the password when the homeserver wants it.
    fn question<'a>(
        &'a self,
        question: String,
        ending: &EndSession,
        busy: bool,
    ) -> Element<'a, Message> {
        if busy {
            return quiet(tr!("Signing out…").to_owned());
        }
        let (yes, no) = if ending.devices.len() == 1 {
            (tr!("Sign it out"), tr!("Keep it"))
        } else {
            (tr!("Sign them out"), tr!("Keep them"))
        };
        let mut lines = Column::<Element<'_, Message>>::new().spacing(8).push(
            text(question)
                .size(look::size::BODY)
                .boxed(),
        );
        if ending.needs_password {
            let typed = self.password.as_ref().map_or("", Password::expose);
            lines = lines
                .push(quiet(
                    tr!("Your server wants your password for this.").to_owned(),
                ))
                .push(
                    text_input(tr!("Password"), typed)
                        .id(PASSWORD_FIELD)
                        .secure(true)
                        .on_input(|typed| {
                            send(SessionsMsg::Password(Handoff::new(Password::new(typed))))
                        })
                        .on_submit(send(SessionsMsg::End))
                        .style(look::field)
                        .boxed(),
                );
        }
        lines
            .push(
                row![
                    focusable_button(
                        text(yes).size(look::size::SMALL),
                        send(SessionsMsg::End)
                    )
                    .padding([4, 10])
                    .style(look::danger),
                    small_button(no, SessionsMsg::Keep),
                ]
                .spacing(8)
                .boxed(),
            )
            .boxed()
    }
}

fn rename_row(name: &str) -> Element<'_, Message> {
    row![
        text_input(tr!("Name"), name)
            .id(NAME_FIELD)
            .on_input(|typed| send(SessionsMsg::Name(typed)))
            .on_submit(send(SessionsMsg::SaveName))
            .style(look::field),
        small_button(tr!("Save"), SessionsMsg::SaveName),
        small_button(tr!("Cancel"), SessionsMsg::KeepName),
    ]
    .spacing(8)
    .padding([10, 0])
    .align_y(Center)
    .boxed()
}

fn trust_line(session: &SessionRow) -> Element<'static, Message> {
    let color: fn(&iced::Theme) -> iced::Color = match session.trust {
        SessionTrust::Verified => look::live,
        SessionTrust::Unverified => look::alarm,
        SessionTrust::Unknown | SessionTrust::NoKeys => look::faint,
    };
    let words = if session.current {
        tr!("This session · {trust}", trust = session.trust.text())
    } else {
        session.trust.text().to_owned()
    };
    text(words).size(look::size::SMALL).style(look::in_colour(color)).boxed()
}

fn small_button(label: &'static str, message: SessionsMsg) -> Element<'static, Message> {
    focusable_button(text(label).size(look::size::SMALL), send(message))
        .padding([4, 10])
        .style(look::secondary)
        .boxed()
}

fn quiet(line: String) -> Element<'static, Message> {
    text(line)
        .size(look::size::SMALL)
        .style(look::faint_text)
        .boxed()
}

fn failure(line: String) -> Element<'static, Message> {
    text(line)
        .size(look::size::SMALL)
        .style(look::alarm_text)
        .boxed()
}

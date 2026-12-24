//! The live connection readout (spec 021 B13): the control that opens it, and the card of
//! numbers for each person over the call.

use iced::Element;
use iced::Fit;
use iced::Length;
use iced::Widget as _;
use iced::widget::column;
use iced::widget::container;
use iced::widget::scrollable;
use iced::widget::stack;
use iced::widget::text;
use photon_api::live_stats::LiveStatsVm;
use photon_api::live_stats::PersonStats;
use photon_api::live_stats::PictureStats;

use crate::call_bar::CallBarMsg;
use crate::call_bar::Style;
use crate::call_bar::control;
use crate::icons::Icon;
use crate::look;
use crate::shell::Message;
use crate::tile_chrome::fallback_name;

/// Wide enough for the longest line of numbers.
const CARD_WIDTH: f32 = 340.0;
/// The card scrolls past this, so a large call does not cover the whole stage.
const CARD_HEIGHT: f32 = 360.0;
const UNKNOWN: &str = "–";

/// The control that opens and closes the readout: lit while it is open.
pub(crate) fn toggle<'a>(stats: &LiveStatsVm) -> Element<'a, Message> {
    if stats.is_open() {
        control(
            Icon::Signal,
            "Hide stats",
            CallBarMsg::LiveStats(false),
            Style::On,
        )
    } else {
        control(
            Icon::Signal,
            "Show stats",
            CallBarMsg::LiveStats(true),
            Style::Quiet,
        )
    }
}

/// `stage` with the readout in its top right corner while it is open.
pub(crate) fn over<'a>(stage: Element<'a, Message>, stats: &LiveStatsVm) -> Element<'a, Message> {
    if !stats.is_open() {
        return stage;
    }
    let corner = container(card(stats)).align_right(Length::Fill).padding(8);
    stack![stage, corner].boxed()
}

fn card<'a>(stats: &LiveStatsVm) -> Element<'a, Message> {
    let blocks = blocks(stats).into_iter().map(|block| {
        let numbers = block.numbers.into_iter().map(|line| {
            text(line)
                .size(look::size::SMALL)
                .color(look::TEXT_3)
                .boxed()
        });
        column(std::iter::once(text(block.title).size(look::size::BODY).boxed()).chain(numbers))
            .spacing(2)
            .boxed()
    });
    let people = scrollable(column(blocks).spacing(10).width(Length::Fill));
    container(people.height(Fit.max(CARD_HEIGHT)))
        .width(CARD_WIDTH)
        .padding(12)
        .style(look::raised)
        .boxed()
}

/// A title and the lines under it.
#[derive(Debug, PartialEq, Eq)]
struct Block {
    title: String,
    numbers: Vec<String>,
}

impl Block {
    fn note(title: &str) -> Vec<Self> {
        vec![Self {
            title: title.to_owned(),
            numbers: Vec::new(),
        }]
    }
}

fn blocks(stats: &LiveStatsVm) -> Vec<Block> {
    match stats {
        LiveStatsVm::Closed => Vec::new(),
        LiveStatsVm::Measuring => Block::note("Measuring…"),
        LiveStatsVm::NotMeasured => Block::note("Stats are not available here."),
        LiveStatsVm::People(people) if people.is_empty() => {
            Block::note("Nobody's sound or picture is arriving.")
        }
        LiveStatsVm::People(people) => std::iter::once(Block {
            title: "What reaches you".to_owned(),
            numbers: vec!["From the call server to this device.".to_owned()],
        })
        .chain(people.iter().map(of_person))
        .collect(),
    }
}

fn of_person(person: &PersonStats) -> Block {
    let name = fallback_name(&person.user);
    let title = match &person.device {
        Some(device) => format!("{name} ({device})"),
        None => name,
    };
    let link = format!(
        "Round trip {} · Jitter {}",
        shown(person.round_trip_ms, |ms| format!("{ms} ms")),
        shown(person.jitter_ms, |ms| format!("{ms} ms")),
    );
    let flow = format!(
        "Loss {} · Bitrate {}",
        shown(person.loss_pct, |pct| format!("{pct:.1}%")),
        shown(person.kbps, rate),
    );
    let pictures = [("Camera", person.camera), ("Screen", person.screen)]
        .into_iter()
        .filter_map(|(what, picture)| Some(picture_line(what, picture?)));
    Block {
        title,
        numbers: [link, flow].into_iter().chain(pictures).collect(),
    }
}

fn picture_line(what: &str, picture: PictureStats) -> String {
    format!(
        "{what} {} · {}",
        shown(picture.size, |(width, height)| format!("{width}×{height}")),
        shown(picture.fps, |fps| format!("{fps} fps")),
    )
}

fn shown<T>(value: Option<T>, say: impl FnOnce(T) -> String) -> String {
    value.map_or_else(|| UNKNOWN.to_owned(), say)
}

fn rate(kbps: u32) -> String {
    if kbps < 1_000 {
        format!("{kbps} kbit/s")
    } else {
        format!("{:.1} Mbit/s", f64::from(kbps) / 1_000.0)
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "a test that panics is a failing test")]
mod tests {
    use super::Block;
    use super::blocks;
    use photon_api::UserId;
    use photon_api::live_stats::LiveStatsVm;
    use photon_api::live_stats::PersonStats;
    use photon_api::live_stats::PictureStats;

    fn unmeasured() -> PersonStats {
        PersonStats {
            user: UserId::new("@bob:x.test"),
            device: None,
            round_trip_ms: None,
            loss_pct: None,
            jitter_ms: None,
            kbps: None,
            camera: None,
            screen: None,
        }
    }

    fn block_of(person: PersonStats) -> Block {
        blocks(&LiveStatsVm::People([person].into()))
            .pop()
            .expect("a block for the person")
    }

    #[test]
    fn every_number_is_shown_with_its_unit() {
        let block = block_of(PersonStats {
            device: Some("PHONE".into()),
            round_trip_ms: Some(42),
            loss_pct: Some(2.0),
            jitter_ms: Some(9),
            kbps: Some(1_540),
            camera: Some(PictureStats {
                size: Some((1280, 720)),
                fps: Some(30),
            }),
            screen: Some(PictureStats::default()),
            ..unmeasured()
        });
        assert_eq!(block.title, "bob (PHONE)");
        assert_eq!(
            block.numbers,
            [
                "Round trip 42 ms · Jitter 9 ms",
                "Loss 2.0% · Bitrate 1.5 Mbit/s",
                "Camera 1280×720 · 30 fps",
                "Screen – · –",
            ]
        );
    }

    #[test]
    fn what_was_not_measured_is_a_dash_and_never_a_zero() {
        let block = block_of(unmeasured());
        assert_eq!(block.title, "bob");
        assert_eq!(
            block.numbers,
            ["Round trip – · Jitter –", "Loss – · Bitrate –"]
        );
    }

    #[test]
    fn a_readout_with_no_numbers_says_why() {
        let titles = |stats| -> Vec<String> {
            blocks(&stats)
                .into_iter()
                .map(|block| block.title)
                .collect()
        };
        assert_eq!(titles(LiveStatsVm::Measuring), ["Measuring…"]);
        assert_eq!(
            titles(LiveStatsVm::NotMeasured),
            ["Stats are not available here."]
        );
        assert_eq!(
            titles(LiveStatsVm::People([].into())),
            ["Nobody's sound or picture is arriving."]
        );
        assert!(titles(LiveStatsVm::Closed).is_empty());
    }
}

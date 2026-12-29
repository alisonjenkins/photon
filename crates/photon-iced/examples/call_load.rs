//! What the iced window costs during a call, on a load that is the same every run.
//!
//! Signs in to the in-memory homeserver with 300 rooms, each with its own picture, opens a
//! room with a long timeline, joins a made-up call, and gives every camera tile a moving 720p
//! picture 30 times a second, each camera at its own rhythm. Once that has settled it measures
//! for a while, prints one tab-separated line per number, and closes.
//!
//! `scripts/measure-call-load.sh` builds it, runs it several times under Xvfb and prints the
//! medians; use that to compare two commits. By hand:
//!
//! ```bash
//! cargo run --release -p photon-iced --features fake --example call_load -- --cameras 6
//! ```
//!
//! Flags, each with a number: `--cameras` (2, this user's own included; 0 for a call with no
//! video), `--rooms` (300), `--messages` (500), `--seconds` (20, how long to measure) and
//! `--warm-up` (5, seconds of load before it).
//!
//! What it leaves out: the pictures are put where a decoder would put them, so nothing here
//! receives, decrypts, decodes or encodes (`photon-native`'s `camera_cost` measures encoding).
//! They are CPU pictures, not GPU frames. The `load-cameras` thread is the benchmark's own.
//!
//! The lines are `cpu <thread> <percent of one core>`, `frames_per_second` (frames the
//! window drew), `views_per_second` (times the widgets were rebuilt), `window_ms_per_frame`
//! (the window thread's CPU time over the frames drawn), `pictures_per_second` (put, by all
//! cameras) and `rss_mib`.

#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    clippy::as_conversions,
    clippy::cast_precision_loss,
    reason = "a measuring tool; its counts are far below 2^52"
)]

#[cfg(target_os = "linux")]
fn main() -> std::process::ExitCode {
    linux::main()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    println!("call_load reads /proc, so it runs on Linux only");
}

#[cfg(target_os = "linux")]
mod linux {
    use std::collections::BTreeMap;
    use std::process::ExitCode;
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::PoisonError;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use iced::Widget as _;
    use iced::widget::{shader, stack};
    use iced::{Element, Rectangle, Size, Task, mouse, wgpu, window};
    use photon_api::RoomId;
    use photon_client::fake::FakeClient;
    use photon_client::{
        CallMember, Decryption, EventItem, EventRef, ItemBody, ItemContent, Media, Membership,
        Reaction, RoomKind, RoomPowers, RoomSummary, SendState, Sender, TimelineItem, UnreadCounts,
    };
    use photon_core::call::owner::fake::FakeCallHarness;
    use photon_core::{CallShared, Core, FakePort};
    use photon_iced::call_bar::CallBarMsg;
    use photon_iced::shell::{Handoff, Message, Shell};
    use photon_iced::sign_in::Field;
    use photon_platform::call_media::{FrameSlot, ParticipantId, TrackKind};
    use photon_types::I420Frame;
    use tokio::sync::oneshot;

    const USER: &str = "@bench:example.org";
    const PASSWORD: &str = "bench";
    const OPEN_ROOM: &str = "!room0:example.org";
    /// The window's size, in logical pixels: a maximised window on a 1080p screen.
    const WINDOW: Size = Size::new(1920.0, 1080.0);
    const FPS: u32 = 30;
    /// How many different pictures each camera goes round.
    const PICTURES: u8 = 4;
    /// How many people the timeline's messages come from.
    const SENDERS: u32 = 20;
    /// How long the window has to open, sign in and join the call.
    const JOIN_TIMEOUT: Duration = Duration::from_mins(1);
    const START_MS: u64 = 1_700_000_000_000;
    const MINUTE_MS: u64 = 60_000;

    /// Frames the window drew.
    static FRAMES: AtomicU64 = AtomicU64::new(0);
    /// Times the window's widgets were built.
    static VIEWS: AtomicU64 = AtomicU64::new(0);
    /// Pictures put on the camera tiles.
    static PUT: AtomicU64 = AtomicU64::new(0);

    /// The load, and how long to measure it.
    #[derive(Debug, Clone, Copy)]
    struct Load {
        cameras: u32,
        rooms: u32,
        messages: u32,
        seconds: u32,
        warm_up: u32,
    }

    impl Load {
        fn parse(mut args: impl Iterator<Item = String>) -> Result<Self, String> {
            let mut load = Self {
                cameras: 2,
                rooms: 300,
                messages: 500,
                seconds: 20,
                warm_up: 5,
            };
            while let Some(flag) = args.next() {
                let slot = match flag.as_str() {
                    "--cameras" => &mut load.cameras,
                    "--rooms" => &mut load.rooms,
                    "--messages" => &mut load.messages,
                    "--seconds" => &mut load.seconds,
                    "--warm-up" => &mut load.warm_up,
                    _ => return Err(format!("unknown flag {flag}")),
                };
                *slot = args
                    .next()
                    .and_then(|value| value.parse().ok())
                    .ok_or_else(|| format!("{flag} needs a whole number"))?;
            }
            if load.rooms == 0 || load.seconds == 0 {
                return Err("--rooms and --seconds must be at least 1".to_owned());
            }
            Ok(load)
        }
    }

    /// Draws nothing, and counts how often the window is drawn.
    struct CountFrames;

    impl shader::Program<Message> for CountFrames {
        type State = ();
        type Primitive = Nothing;

        fn draw(&self, (): &(), _: mouse::Cursor, _: Rectangle) -> Nothing {
            FRAMES.fetch_add(1, Ordering::Relaxed);
            Nothing
        }
    }

    #[derive(Debug)]
    struct Nothing;

    impl shader::Primitive for Nothing {
        type Pipeline = NoPipeline;

        fn prepare(
            &self,
            _: &mut NoPipeline,
            _: &wgpu::Device,
            _: &wgpu::Queue,
            _: &Rectangle,
            _: &shader::Viewport,
        ) {
        }

        fn draw(&self, _: &NoPipeline, _: &mut wgpu::RenderPass<'_>) -> bool {
            true
        }
    }

    #[derive(Debug)]
    struct NoPipeline;

    impl shader::Pipeline for NoPipeline {
        fn new(_: &wgpu::Device, _: &wgpu::Queue, _: wgpu::TextureFormat) -> Self {
            Self
        }
    }

    fn avatar_uri(owner: &str) -> String {
        format!("mxc://example.org/{owner}")
    }

    /// A small square picture in a colour of its own.
    fn avatar_bytes(index: u32) -> Result<Vec<u8>, image::ImageError> {
        let [r, g, b, _] = index.wrapping_mul(0x9e37_79b1).to_le_bytes();
        let picture = image::RgbaImage::from_pixel(96, 96, image::Rgba([r, g, b, 255]));
        let mut bytes = Vec::new();
        picture.write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )?;
        Ok(bytes)
    }

    fn caller(index: u32) -> ParticipantId {
        ParticipantId {
            user_id: format!("@person{index}:example.org"),
            device_id: format!("DEVICE{index}"),
        }
    }

    fn room(index: u32, call: Vec<CallMember>) -> RoomSummary {
        RoomSummary {
            powers: RoomPowers::default(),
            marks: photon_client::RoomMarks::default(),
            topic: None,
            versions: photon_client::RoomVersions::default(),
            public: false,
            call,
            avatar: Some(Media::plain(&avatar_uri(&format!("room{index}")))),
            room_id: format!("!room{index}:example.org"),
            display_name: format!("Room number {index}"),
            encrypted: true,
            call_intent: photon_client::CallIntent::Unspecified,
            unread: UnreadCounts {
                messages: 0,
                notifications: u64::from(index % 5),
                highlights: 0,
            },
            membership: Membership::Joined,
            kind: RoomKind::Room,
        }
    }

    /// The message at `index`: short and long ones, and a reaction on every tenth.
    fn message(index: u32) -> TimelineItem {
        let from = index % SENDERS;
        let body = match index % 4 {
            0 => "Sounds good to me.".to_owned(),
            1 => {
                format!("Has anybody looked at number {index} yet? It came up again this morning.")
            }
            2 => {
                "Yes, and I think it is the same thing we saw last week. The first try works, the \
                  second one waits for something that has already gone, and after that it never \
                  comes back until the window is opened again. I will write it up properly."
                    .to_owned()
            }
            _ => format!("See https://example.org/notes/{index} for the details."),
        };
        let reactions = if index.is_multiple_of(10) {
            vec![Reaction {
                key: "👍".to_owned(),
                count: 2,
                mine: false,
                others: Vec::new(),
            }]
        } else {
            Vec::new()
        };
        TimelineItem {
            id: index.to_string(),
            body: ItemBody::Event(Box::new(EventItem {
                event_ref: EventRef::Remote {
                    event_id: format!("$message{index}"),
                },
                sender: Sender {
                    avatar: Some(Media::plain(&avatar_uri(&format!("person{from}")))),
                    user_id: format!("@person{from}:example.org"),
                    display_name: Some(format!("Person {from}")),
                },
                timestamp_ms: START_MS.saturating_add(u64::from(index).saturating_mul(MINUTE_MS)),
                content: ItemContent::Text { body },
                decryption: Decryption::Plain,
                send_state: Some(SendState::Sent),
                thread_root: None,
                thread_replies: 0,
                in_reply_to: None,
                reactions,
                edited: false,
                highlighted: false,
                formatted: None,
                readers: Vec::new(),
                mentions: Vec::new(),
            })),
        }
    }

    /// The homeserver: `load.rooms` rooms, the first with the long timeline and the call.
    fn client(load: Load) -> Result<FakeClient, image::ImageError> {
        let callers = (1..load.cameras)
            .map(|index| CallMember {
                user_id: caller(index).user_id,
                display_name: Some(format!("Person {index}")),
                avatar: Some(Media::plain(&avatar_uri(&format!("person{index}")))),
            })
            .collect();
        let open = FakeClient::new()
            .with_account(USER, PASSWORD)
            .with_room(room(0, callers), (0..load.messages).map(message).collect());
        let client = (1..load.rooms).fold(open, |client, index| {
            client.with_room(room(index, Vec::new()), Vec::new())
        });
        for index in 0..load.rooms {
            client.set_media(&avatar_uri(&format!("room{index}")), avatar_bytes(index)?);
        }
        for index in 0..SENDERS.max(load.cameras) {
            let bytes = avatar_bytes(index.saturating_add(load.rooms))?;
            client.set_media(&avatar_uri(&format!("person{index}")), bytes);
        }
        Ok(client)
    }

    /// A 720p picture of a soft slope that moves with `step`.
    fn camera_picture(step: u8) -> Option<I420Frame> {
        let shift = step.wrapping_mul(8);
        let luma: Vec<u8> = (0..720_u32)
            .flat_map(|y| (0..1280_u32).map(move |x| x.wrapping_add(y) / 8))
            .map(|slope| u8::try_from(slope % 200).unwrap_or(0).wrapping_add(shift))
            .collect();
        let chroma = vec![120; 640 * 360];
        I420Frame::from_planes(1280, 720, &luma, &chroma, &chroma, 0)
    }

    /// The CPU time each thread has used, in nanoseconds, by what the thread is. Threads that
    /// differ only in a number at the end are one entry, as are tokio's.
    fn threads() -> std::io::Result<BTreeMap<String, u64>> {
        let main = std::process::id().to_string();
        // A thread nobody named carries the program's own name.
        let program = std::fs::read_to_string("/proc/self/comm")?;
        let mut out = BTreeMap::new();
        for task in std::fs::read_dir("/proc/self/task")? {
            let task = task?;
            let read = |file| std::fs::read_to_string(task.path().join(file)).unwrap_or_default();
            let ran = read("schedstat")
                .split_whitespace()
                .next()
                .and_then(|ns| ns.parse::<u64>().ok())
                .unwrap_or(0);
            let comm = read("comm");
            let name = if task.file_name().to_string_lossy() == main {
                "window"
            } else if comm == program {
                "unnamed"
            } else {
                comm.trim()
                    .trim_end_matches(|c: char| c.is_ascii_digit())
                    .trim_end_matches(['-', ':'])
            };
            let used = out.entry(name.to_owned()).or_insert(0_u64);
            *used = used.saturating_add(ran);
        }
        Ok(out)
    }

    /// The counts and CPU times at one moment.
    struct Reading {
        at: Instant,
        threads: BTreeMap<String, u64>,
        frames: u64,
        views: u64,
        put: u64,
    }

    impl Reading {
        fn take() -> std::io::Result<Self> {
            Ok(Self {
                at: Instant::now(),
                threads: threads()?,
                frames: FRAMES.load(Ordering::Relaxed),
                views: VIEWS.load(Ordering::Relaxed),
                put: PUT.load(Ordering::Relaxed),
            })
        }

        /// Print what happened between `before` and this reading.
        fn print_since(&self, before: &Self) {
            let seconds = self.at.duration_since(before.at).as_secs_f64();
            let mut window_ns = 0;
            for (name, ns) in &self.threads {
                let used = ns.saturating_sub(before.threads.get(name).copied().unwrap_or(0));
                if name == "window" {
                    window_ns = used;
                }
                println!("cpu {name}\t{:.2}", used as f64 / 1e9 / seconds * 100.0);
            }
            let frames = self.frames.saturating_sub(before.frames);
            let rate = |count: u64| count as f64 / seconds;
            println!("frames_per_second\t{:.2}", rate(frames));
            println!(
                "views_per_second\t{:.2}",
                rate(self.views.saturating_sub(before.views))
            );
            if frames > 0 {
                println!(
                    "window_ms_per_frame\t{:.3}",
                    window_ns as f64 / 1e6 / frames as f64
                );
            }
            println!(
                "pictures_per_second\t{:.2}",
                rate(self.put.saturating_sub(before.put))
            );
            if let Some(memory) = photon_native::memory::breakdown() {
                println!("rss_mib\t{:.1}", memory.total_kib() as f64 / 1024.0);
            }
        }
    }

    /// The camera tiles' slots, once the call shows `load.cameras` of them.
    fn camera_slots(calls: &CallShared, load: Load) -> Result<Vec<FrameSlot>, String> {
        let deadline = Instant::now().checked_add(JOIN_TIMEOUT);
        let mut found = 0;
        while deadline.is_some_and(|deadline| Instant::now() < deadline) {
            let detail = calls.detail().1;
            let slots: Vec<_> = detail
                .tiles
                .iter()
                .filter(|tile| tile.kind == TrackKind::Camera)
                .map(|tile| tile.slot.clone())
                .collect();
            found = slots.len();
            if load.cameras == 0 && found > 0 {
                return Ok(Vec::new());
            }
            if load.cameras > 0 && u32::try_from(found) == Ok(load.cameras) {
                return Ok(slots);
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Err(format!(
            "the call shows {found} camera tiles, not {}",
            load.cameras
        ))
    }

    /// Put pictures on `slots` for `length`, each [`FPS`] times a second and evenly spread, so
    /// no two cameras' pictures come together.
    fn feed(slots: &[FrameSlot], pictures: &[I420Frame], length: Duration) {
        let start = Instant::now();
        let Some(gap) = u32::try_from(slots.len())
            .ok()
            .and_then(|cameras| Duration::from_secs(1).checked_div(FPS.saturating_mul(cameras)))
        else {
            std::thread::sleep(length);
            return;
        };
        let turns = pictures
            .iter()
            .cycle()
            .flat_map(|picture| slots.iter().map(move |slot| (slot, picture)));
        let mut due = Duration::ZERO;
        for (slot, picture) in turns {
            if due >= length {
                break;
            }
            std::thread::sleep(due.saturating_sub(start.elapsed()));
            slot.put(picture.clone());
            PUT.fetch_add(1, Ordering::Relaxed);
            due = due.saturating_add(gap);
        }
    }

    /// Wait for the call, load it and print what that cost.
    fn measure(calls: &CallShared, load: Load) -> Result<(), String> {
        let slots = camera_slots(calls, load)?;
        let pictures: Vec<_> = (0..PICTURES).filter_map(camera_picture).collect();
        feed(
            &slots,
            &pictures,
            Duration::from_secs(u64::from(load.warm_up)),
        );
        let unread = |error| format!("/proc/self/task not read: {error}");
        let before = Reading::take().map_err(unread)?;
        feed(
            &slots,
            &pictures,
            Duration::from_secs(u64::from(load.seconds)),
        );
        Reading::take().map_err(unread)?.print_since(&before);
        Ok(())
    }

    /// Sign in, open the long room and join its call, as a person would.
    fn drive() -> Task<Message> {
        let pause = || Task::future(tokio::time::sleep(Duration::from_secs(2))).discard();
        Task::batch([
            Task::done(Message::SignIn(Field::Homeserver, "example.org".to_owned())),
            Task::done(Message::SignIn(Field::Username, USER.to_owned())),
            Task::done(Message::SignIn(Field::Password, PASSWORD.to_owned())),
        ])
        .chain(Task::done(Message::SubmitSignIn))
        .chain(pause())
        .chain(Task::done(Message::OpenRoom(RoomId::new(OPEN_ROOM))))
        .chain(pause())
        .chain(Task::done(Message::CallBar(CallBarMsg::Join)))
    }

    /// The window's view, with the frame counter over one corner.
    fn view<C: photon_api::PhotonCore>(shell: &Shell<C>, id: window::Id) -> Element<'_, Message> {
        VIEWS.fetch_add(1, Ordering::Relaxed);
        stack![
            shell.view_of(id),
            shader(CountFrames).width(1.0).height(1.0)
        ]
        .boxed()
    }

    pub fn main() -> ExitCode {
        let load = match Load::parse(std::env::args().skip(1)) {
            Ok(load) => load,
            Err(error) => {
                eprintln!("call_load: {error}");
                return ExitCode::from(2);
            }
        };
        match run(load) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("call_load: {error}");
                ExitCode::FAILURE
            }
        }
    }

    fn run(load: Load) -> Result<(), String> {
        // The app's own subscriber, as spans and log lines are part of what a frame costs.
        let _logging = photon_iced::logging::start();
        let client = client(load).map_err(|error| format!("no avatar pictures: {error}"))?;
        let (core, signed_out) = Core::new(FakePort::new(client));
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .thread_name("fake-call")
            .enable_all()
            .build()
            .map_err(|error| format!("no runtime for the call: {error}"))?;
        let handle = runtime.handle().clone();
        core.calls().wire(
            Arc::new(FakeCallHarness::new(
                (1..load.cameras).map(caller).collect(),
            )),
            Arc::new(move |task| {
                handle.spawn(task);
            }),
        );
        let (done, measured) = oneshot::channel();
        let calls = Arc::clone(core.calls());
        std::thread::Builder::new()
            .name("load-cameras".to_owned())
            .spawn(move || {
                // Fails only if the window has gone, and then nobody waits for it.
                let _ = done.send(measure(&calls, load));
            })
            .map_err(|error| format!("no camera thread: {error}"))?;
        let core = Arc::new(core);
        let start = Handoff::new((signed_out, measured));
        let outcome = Arc::new(Mutex::new(Err(
            "the window closed before the end".to_owned()
        )));
        let result = Arc::clone(&outcome);
        iced::daemon(
            move || {
                let taken = start.take();
                let (session, measured) = taken.unzip();
                let mut shell = session.map_or_else(
                    || Shell::without_session(Arc::clone(&core)),
                    |session| Shell::new(Arc::clone(&core), session),
                );
                let open = shell
                    .open_main()
                    .chain(window::latest().and_then(|id| window::resize(id, WINDOW)));
                let result = Arc::clone(&result);
                let finish = Task::future(async move {
                    if let Some(measured) = measured
                        && let Ok(measured) = measured.await
                    {
                        *result.lock().unwrap_or_else(PoisonError::into_inner) = measured;
                    }
                })
                .then(|()| iced::exit());
                (shell, Task::batch([open, drive(), finish]))
            },
            Shell::update,
            view,
        )
        .title(Shell::title)
        .theme(photon_iced::look::theme())
        .style(|_, theme| photon_iced::look::window(theme))
        .subscription(Shell::subscription)
        .run()
        .map_err(|error| format!("the window failed: {error}"))?;
        runtime.shutdown_background();
        let outcome = outcome.lock().unwrap_or_else(PoisonError::into_inner);
        outcome.clone()
    }
}

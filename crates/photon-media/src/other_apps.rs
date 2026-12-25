//! Turning down what other apps play, through `PipeWire`.
//!
//! Each app stream has two volumes: `channelVolumes`, which the user sets in a mixer, and
//! `softVolumes`, the gain that is really applied. Only the second is written here, so mixers
//! go on showing the user's own setting, and the session manager, which remembers the first,
//! never remembers a lowered one. An app is back at its own volume once both are equal.
//!
//! One thread listens to the graph while a call runs. It sleeps until a stream or the wanted
//! level changes, and out of a call there is no thread and no connection.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;

use libspa::param::ParamType;
use libspa::pod::deserialize::PodDeserializer;
use libspa::pod::serialize::PodSerializer;
use libspa::pod::{Object, Pod, Property, PropertyFlags, Value, ValueArray};
use libspa::utils::SpaTypes;
use libspa::utils::dict::DictRef;
use photon_platform::other_apps::{OtherApps, OthersLevel};
use pipewire::channel::{Receiver, Sender, channel};
use pipewire::main_loop::MainLoopRc;
use pipewire::node::{Node, NodeListener};
use pipewire::registry::{GlobalObject, RegistryRc};
use pipewire::types::ObjectType;

use crate::pipewire_nodes::{
    AudioSourceClass, PipewireError, Props, arm_deadline, audio_source_from_props, dict_to_props,
    node_client_id, run_until_synced,
};

/// How long everyone is quiet before other apps come back.
const HOLD: Duration = Duration::from_millis(1200);
/// The time between two steps of a fade.
const FADE_TICK: Duration = Duration::from_millis(20);
/// How much the gain changes in one step: from full to a fifth in 160 ms.
const FADE_STEP: f32 = 0.1;
/// How long the daemon gets to take the last volumes when the call ends.
const GOODBYE: Duration = Duration::from_millis(500);

/// The apps playing on this desktop.
#[derive(Default)]
pub struct DesktopOtherApps {
    listening: Mutex<Option<Listening>>,
}

/// The thread that follows the graph.
struct Listening {
    level: Sender<OthersLevel>,
    thread: JoinHandle<()>,
}

impl std::fmt::Debug for DesktopOtherApps {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DesktopOtherApps").finish_non_exhaustive()
    }
}

impl OtherApps for DesktopOtherApps {
    fn set(&self, level: OthersLevel) {
        let mut listening = self.listening.lock().unwrap_or_else(PoisonError::into_inner);
        if level == OthersLevel::LeftAlone {
            if let Some(running) = listening.take() {
                running.tell(level);
            }
            return;
        }
        // The thread ends by itself when the daemon goes away; the next word starts another.
        let ended = listening.as_ref().is_none_or(|running| running.thread.is_finished());
        if ended {
            *listening = Listening::start();
        }
        if let Some(running) = &*listening {
            running.tell(level);
        }
        drop(listening);
    }
}

impl Drop for DesktopOtherApps {
    fn drop(&mut self) {
        let listening = self.listening.get_mut().unwrap_or_else(PoisonError::into_inner);
        if let Some(running) = listening.take() {
            running.tell(OthersLevel::LeftAlone);
            if running.thread.join().is_err() {
                tracing::warn!("the thread that turns other apps down panicked");
            }
        }
    }
}

impl Listening {
    fn start() -> Option<Self> {
        let (level, levels) = channel();
        let spawned = std::thread::Builder::new()
            .name("other-apps".to_owned())
            .spawn(move || {
                if let Err(error) = follow(levels, std::process::id()) {
                    tracing::warn!(%error, "other apps cannot be turned down");
                }
            });
        match spawned {
            Ok(thread) => Some(Self { level, thread }),
            Err(error) => {
                tracing::warn!(%error, "could not start the thread that turns other apps down");
                None
            }
        }
    }

    fn tell(&self, level: OthersLevel) {
        if self.level.send(level).is_err() {
            tracing::warn!("other apps could not be told how loud to play");
        }
    }
}

/// Follows the graph and `levels` until told [`OthersLevel::LeftAlone`] or the daemon goes.
/// Streams of the process `own_pid` are Photon's: they carry the voices.
fn follow(levels: Receiver<OthersLevel>, own_pid: u32) -> Result<(), PipewireError> {
    pipewire::init();
    let mainloop = MainLoopRc::new(None).map_err(PipewireError::Init)?;
    let context =
        pipewire::context::ContextRc::new(&mainloop, None).map_err(PipewireError::Init)?;
    let core = context.connect_rc(None).map_err(PipewireError::Connect)?;
    let registry = core.get_registry_rc().map_err(PipewireError::Connect)?;

    let apps = Rc::new(RefCell::new(Apps::new(own_pid)));
    let _graph = {
        let (appeared, gone) = (Rc::clone(&apps), Rc::clone(&apps));
        let bind_in = registry.clone();
        registry
            .add_listener_local()
            .global(move |global| appear(&appeared, &bind_in, global))
            .global_remove(move |id| gone.borrow_mut().forget(id))
            .register()
    };
    let lost = Rc::new(Cell::new(false));
    let (is_lost, lost_loop) = (Rc::clone(&lost), mainloop.clone());
    let _core_listener = core
        .add_listener_local()
        .error(move |id, _, _, message| {
            // An error about one stream only means that it went away meanwhile.
            if id == pipewire::core::PW_ID_CORE {
                tracing::info!(message, "lost the sound server; other apps are left alone");
                is_lost.set(true);
                lost_loop.quit();
            }
        })
        .register();
    let told = Rc::new(Cell::new(None));
    let (word, word_loop) = (Rc::clone(&told), mainloop.clone());
    let _levels = levels.attach(mainloop.loop_(), move |level| {
        word.set(Some(level));
        word_loop.quit();
    });
    let tick_loop = mainloop.clone();
    let timer = mainloop.loop_().add_timer(move |_| tick_loop.quit());

    // The loop runs until there is a word or the time for the next step of a fade; graph
    // events are taken in on the way without ending it.
    let mut fade = Fade::default();
    loop {
        if let Err(error) = timer.update_timer(fade.wait, None).into_result() {
            // No fade then, but the level still holds.
            tracing::warn!(%error, "no timer to fade other apps with");
            fade = Fade::at(fade.target);
            apps.borrow_mut().play_at(fade.gain);
        }
        mainloop.run();
        if lost.get() {
            return Ok(());
        }
        match told.take() {
            Some(OthersLevel::LeftAlone) => break,
            Some(OthersLevel::Full) => fade.raise(),
            Some(OthersLevel::Lowered(percent)) => fade.lower(percent),
            None => {
                fade.step();
                apps.borrow_mut().play_at(fade.gain);
            }
        }
    }
    apps.borrow_mut().play_at(1.0);
    let (_deadline, timed_out) = arm_deadline(&mainloop, GOODBYE);
    run_until_synced(&mainloop, &core, &timed_out, "other apps")
}

/// The way from the gain other apps have to the one they should have.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Fade {
    gain: f32,
    target: f32,
    /// Until the next [`Self::step`]; `None` once there.
    wait: Option<Duration>,
}

impl Default for Fade {
    fn default() -> Self {
        Self::at(1.0)
    }
}

impl Fade {
    const fn at(gain: f32) -> Self {
        Self {
            gain,
            target: gain,
            wait: None,
        }
    }

    fn lower(&mut self, percent: u8) {
        self.target = f32::from(percent.min(100)) / 100.0;
        self.wait = self.is_under_way().then_some(FADE_TICK);
    }

    fn raise(&mut self) {
        self.target = 1.0;
        self.wait = self.is_under_way().then_some(HOLD);
    }

    fn step(&mut self) {
        let left = self.target - self.gain;
        self.gain = if left.abs() <= FADE_STEP {
            self.target
        } else {
            FADE_STEP.mul_add(left.signum(), self.gain)
        };
        self.wait = self.is_under_way().then_some(FADE_TICK);
    }

    fn is_under_way(&self) -> bool {
        (self.target - self.gain).abs() > f32::EPSILON
    }
}

/// The streams other apps play, and the gain they are at.
struct Apps {
    own_pid: u32,
    /// Client global id -> `pipewire.sec.pid`.
    client_pids: HashMap<u32, u32>,
    streams: HashMap<u32, Stream>,
    gain: f32,
}

struct Stream {
    node: Node,
    _listener: NodeListener,
    /// Whether it belongs to another app, once its info says so. The voices never do.
    is_other: bool,
    volumes: Volumes,
}

impl Apps {
    fn new(own_pid: u32) -> Self {
        Self {
            own_pid,
            client_pids: HashMap::new(),
            streams: HashMap::new(),
            gain: 1.0,
        }
    }

    fn forget(&mut self, id: u32) {
        self.streams.remove(&id);
        self.client_pids.remove(&id);
    }

    fn play_at(&mut self, gain: f32) {
        self.gain = gain;
        for stream in self.streams.values_mut() {
            stream.play_at(gain);
        }
    }

    /// The stream `id`, announced with `global`, told more about itself.
    fn describe(&mut self, id: u32, global: &Props, info: &Props) {
        let client = node_client_id(global, Some(info));
        let pid = client.and_then(|client| self.client_pids.get(&client).copied());
        let is_other = is_other_app(id, global, info, pid, self.own_pid);
        let gain = self.gain;
        if let Some(stream) = self.streams.get_mut(&id) {
            stream.is_other = is_other;
            stream.play_at(gain);
        }
    }

    /// The volumes of the stream `id` changed, here or in a mixer.
    fn volumes(&mut self, id: u32, set: Vec<f32>, applied: Vec<f32>) {
        let gain = self.gain;
        if let Some(stream) = self.streams.get_mut(&id) {
            stream.volumes.set = set;
            stream.volumes.applied = applied;
            stream.play_at(gain);
        }
    }
}

impl Stream {
    fn play_at(&mut self, gain: f32) {
        if !self.is_other {
            return;
        }
        let Some(volumes) = self.volumes.ask_for(gain) else {
            return;
        };
        let written = write_volumes(volumes);
        if let Some(param) = Pod::from_bytes(&written) {
            self.node.set_param(ParamType::Props, 0, param);
        }
    }
}

/// The volumes of one stream, each a gain per channel.
#[derive(Debug, Default)]
struct Volumes {
    /// What the user set.
    set: Vec<f32>,
    /// What the stream plays at.
    applied: Vec<f32>,
    /// What was last asked for. A stream that settles on something near it is not asked again.
    asked: Vec<f32>,
}

impl Volumes {
    /// The gains that bring the stream to `gain` of the user's volume, unless it is there.
    ///
    /// A stream found lower than its user set it, as after Photon was killed in a call, is
    /// brought back too.
    fn ask_for(&mut self, gain: f32) -> Option<Vec<f32>> {
        let wanted: Vec<f32> = self.set.iter().map(|volume| volume * gain).collect();
        if wanted.is_empty() || near(&wanted, &self.applied) || near(&wanted, &self.asked) {
            return None;
        }
        self.asked.clone_from(&wanted);
        Some(wanted)
    }
}

/// Whether two sets of gains sound the same.
fn near(a: &[f32], b: &[f32]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.001)
}

/// Whether a stream is another app's own sound, not Photon's and not a filter that carries
/// other streams, Photon's voices among them.
fn is_other_app(id: u32, global: &Props, info: &Props, client: Option<u32>, own: u32) -> bool {
    audio_source_from_props(id, global, Some(info), client).is_some_and(|source| {
        source.class == AudioSourceClass::AppStream
            && !source.virtual_output
            && source.application_pid != Some(own)
            && source.client_pid != Some(own)
    })
}

/// Takes in a new object of the graph, and follows it when it is a playing stream.
fn appear(apps: &Rc<RefCell<Apps>>, registry: &RegistryRc, global: &GlobalObject<&DictRef>) {
    let Some(props) = global.props else { return };
    if global.type_ == ObjectType::Client {
        if let Some(pid) = props.get("pipewire.sec.pid").and_then(|pid| pid.parse().ok()) {
            apps.borrow_mut().client_pids.insert(global.id, pid);
        }
        return;
    }
    let class = props.get("media.class").and_then(AudioSourceClass::from_media_class);
    if global.type_ != ObjectType::Node || class != Some(AudioSourceClass::AppStream) {
        return;
    }
    let id = global.id;
    let node = match registry.bind::<Node, _>(global) {
        Ok(node) => node,
        Err(error) => {
            tracing::warn!(node_id = id, %error, "could not follow another app's sound");
            return;
        }
    };
    let announced = dict_to_props(props);
    let (described, changed) = (Rc::clone(apps), Rc::clone(apps));
    let listener = node
        .add_listener_local()
        .info(move |info| {
            if let Some(props) = info.props() {
                described.borrow_mut().describe(id, &announced, &dict_to_props(props));
            }
        })
        .param(move |_, param, _, _, pod| {
            if param == ParamType::Props
                && let Some((set, applied)) = pod.and_then(read_volumes)
            {
                changed.borrow_mut().volumes(id, set, applied);
            }
        })
        .register();
    node.subscribe_params(&[ParamType::Props]);
    apps.borrow_mut().streams.insert(
        id,
        Stream {
            node,
            _listener: listener,
            is_other: false,
            volumes: Volumes::default(),
        },
    );
}

/// What the user set and what is applied, from a stream's `Props`.
fn read_volumes(pod: &Pod) -> Option<(Vec<f32>, Vec<f32>)> {
    let (_, value) = PodDeserializer::deserialize_any_from(pod.as_bytes()).ok()?;
    let Value::Object(props) = value else {
        return None;
    };
    let gains = |key| {
        props.properties.iter().find(|prop| prop.key == key).and_then(|prop| match &prop.value {
            Value::ValueArray(ValueArray::Float(gains)) => Some(gains.clone()),
            _ => None,
        })
    };
    let set = gains(libspa::sys::SPA_PROP_channelVolumes)?;
    let applied = gains(libspa::sys::SPA_PROP_softVolumes).unwrap_or_else(|| set.clone());
    Some((set, applied))
}

/// `Props` that change only the gains a stream plays at.
fn write_volumes(gains: Vec<f32>) -> Vec<u8> {
    let props = Object {
        type_: SpaTypes::ObjectParamProps.as_raw(),
        id: ParamType::Props.as_raw(),
        properties: vec![Property {
            key: libspa::sys::SPA_PROP_softVolumes,
            flags: PropertyFlags::empty(),
            value: Value::ValueArray(ValueArray::Float(gains)),
        }],
    };
    PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &Value::Object(props))
        .map(|(written, _)| written.into_inner())
        .unwrap_or_default()
}

#[cfg(test)]
#[allow(clippy::arithmetic_side_effects, clippy::expect_used)]
mod tests {
    use super::*;

    fn steps(fade: &mut Fade) -> usize {
        let mut steps = 0;
        while fade.wait.is_some() {
            fade.step();
            steps += 1;
            assert!(steps < 100, "the fade never arrives");
        }
        steps
    }

    #[test]
    fn a_word_fades_other_apps_down_and_silence_waits_before_it_brings_them_back() {
        let mut fade = Fade::default();
        fade.lower(20);
        assert_eq!(fade.wait, Some(FADE_TICK));
        assert_eq!(steps(&mut fade), 8);
        assert!((fade.gain - 0.2).abs() < f32::EPSILON);

        fade.raise();
        assert_eq!(fade.wait, Some(HOLD));
        assert_eq!(steps(&mut fade), 8);
        assert!((fade.gain - 1.0).abs() < f32::EPSILON);
    }

    #[test]
    fn someone_who_goes_on_talking_after_a_pause_changes_nothing() {
        let mut fade = Fade::default();
        fade.lower(50);
        steps(&mut fade);
        fade.raise();
        fade.lower(50);
        assert_eq!(fade.wait, None);
    }

    #[test]
    fn a_stream_is_asked_once_and_again_when_its_user_turns_it() {
        let mut volumes = Volumes {
            set: vec![0.8, 0.8],
            applied: vec![0.8, 0.8],
            asked: Vec::new(),
        };
        assert_eq!(volumes.ask_for(1.0), None, "a stream at its own volume is left alone");
        assert_eq!(volumes.ask_for(0.5), Some(vec![0.4, 0.4]));
        assert_eq!(volumes.ask_for(0.5), None);

        // The mixer writes both.
        volumes.set = vec![0.6, 0.6];
        volumes.applied = vec![0.6, 0.6];
        assert_eq!(volumes.ask_for(0.5), Some(vec![0.3, 0.3]));
        volumes.applied = vec![0.3, 0.3];
        assert_eq!(volumes.ask_for(1.0), Some(vec![0.6, 0.6]));
    }

    #[test]
    fn the_volumes_written_are_read_back() {
        let mut both = write_volumes(vec![0.25, 0.5]);
        let pod = Pod::from_bytes(&both).expect("a pod");
        assert_eq!(read_volumes(pod), None, "what the user set is not there");
        both.clear();
        assert!(Pod::from_bytes(&both).is_none());
    }

    #[test]
    fn photons_own_streams_and_filters_are_left_alone() {
        let props = |pairs: &[(&str, &str)]| -> Props {
            pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
        };
        let stream = props(&[("media.class", "Stream/Output/Audio")]);
        let other = |info: &[(&str, &str)], client| is_other_app(5, &stream, &props(info), client, 7);
        assert!(other(&[("application.process.id", "8")], None));
        assert!(!other(&[("application.process.id", "7")], None));
        assert!(!other(&[], Some(7)));
        assert!(other(&[], Some(8)));
        assert!(!other(&[("node.virtual", "true")], Some(8)));
        assert!(!other(&[("node.link-group", "easyeffects")], Some(8)));
        let sink = props(&[("media.class", "Audio/Sink")]);
        assert!(!is_other_app(5, &sink, &Props::new(), Some(8), 7));
    }
}

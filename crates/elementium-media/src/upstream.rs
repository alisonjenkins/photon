//! The Linux [`UpstreamProbe`]: asks `PipeWire` which node is the microphone and whether that
//! node is Easy Effects, a filter chain or `NoiseTorch` (spec 020, lane V4).
//!
//! The native microphone opens through `cpal`, which cannot name a `PipeWire` node, so a
//! device it names is matched against the source nodes by name or description, and the
//! default source (`default.audio.source` in the `default` metadata) is used otherwise. Easy
//! Effects is usually found that way: it makes itself the default source without being picked
//! by name (research R6).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use elementium_platform::{ProbeError, UpstreamFound, UpstreamProbe, UpstreamProcessor};

/// A node's properties, by key.
pub type NodeProps = HashMap<String, String>;

/// Bound on one probe's round trips to the daemon.
const PROBE_DEADLINE: Duration = Duration::from_secs(2);

/// What processes the source node with `props`, judged by how each processor names its node.
///
/// Easy Effects makes `easyeffects_source`, a `libpipewire-module-filter-chain` node is in a
/// `filter-chain-…` group, and `NoiseTorch` makes a `nui_…` source it describes as a
/// "`NoiseTorch` Microphone".
#[must_use]
pub fn classify_source(props: &NodeProps) -> Option<UpstreamProcessor> {
    let prop = |key: &str| props.get(key).map_or("", String::as_str);
    let name = prop("node.name");
    let description = prop("node.description");
    if name.starts_with("easyeffects") || description.starts_with("Easy Effects") {
        return Some(UpstreamProcessor::EasyEffects);
    }
    if name.starts_with("nui_") || description.contains("NoiseTorch") {
        return Some(UpstreamProcessor::NoiseTorch);
    }
    let filter_chain = ["node.group", "node.link-group"]
        .iter()
        .any(|key| prop(key).starts_with("filter-chain-"));
    if filter_chain {
        let shown = if description.is_empty() {
            name
        } else {
            description
        };
        return Some(UpstreamProcessor::FilterChain {
            name: shown.to_owned(),
        });
    }
    None
}

/// The node name in a `default.audio.source` metadata value, `{"name":"<node.name>"}`.
#[must_use]
pub fn default_source_name(value: &str) -> Option<String> {
    let (_, after_key) = value.split_once("\"name\"")?;
    let (_, after_colon) = after_key.split_once(':')?;
    let quoted = after_colon.trim_start().strip_prefix('"')?;
    let mut name = String::new();
    let mut chars = quoted.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => return Some(name),
            '\\' => name.push(chars.next()?),
            other => name.push(other),
        }
    }
    None
}

/// Of `sources`, the one Photon reads: the one `device` names (by node name or description),
/// else the default source.
#[must_use]
pub fn chosen_source<'a>(
    sources: &'a [NodeProps],
    device: Option<&str>,
    default: Option<&str>,
) -> Option<&'a NodeProps> {
    let named = |wanted: &str, keys: &[&str]| {
        sources.iter().find(|props| {
            keys.iter()
                .any(|key| props.get(*key).is_some_and(|value| value == wanted))
        })
    };
    device
        .and_then(|device| named(device, &["node.name", "node.description", "node.nick"]))
        .or_else(|| default.and_then(|default| named(default, &["node.name"])))
}

/// What processes the source chosen from `sources`.
#[must_use]
pub fn upstream_of(
    sources: &[NodeProps],
    device: Option<&str>,
    default: Option<&str>,
) -> Option<UpstreamFound> {
    let processor = classify_source(chosen_source(sources, device, default)?)?;
    Some(UpstreamFound {
        processor,
        latency_ms: None,
    })
}

/// Probes `PipeWire` each time it is asked; nothing is kept between probes.
#[derive(Debug, Clone, Copy, Default)]
pub struct PipewireUpstreamProbe;

impl UpstreamProbe for PipewireUpstreamProbe {
    fn probe(&self, device: Option<&str>) -> Result<Option<UpstreamFound>, ProbeError> {
        let (sources, default) = read_sources()?;
        let found = upstream_of(&sources, device, default.as_deref());
        tracing::info!(
            device,
            default = default.as_deref(),
            sources = sources.len(),
            found = ?found.as_ref().map(|found| &found.processor),
            "voice.upstream_probe"
        );
        Ok(found)
    }
}

/// What the registry announced: the audio source nodes and the default metadata's id.
#[derive(Default)]
struct Seen {
    sources: Vec<NodeProps>,
    default_metadata: Option<u32>,
}

/// Every audio source node's props, and the default source's node name.
fn read_sources() -> Result<(Vec<NodeProps>, Option<String>), ProbeError> {
    let failed = |error: pipewire::Error| ProbeError(Box::new(error));
    pipewire::init();
    let mainloop = pipewire::main_loop::MainLoopRc::new(None).map_err(failed)?;
    let context = pipewire::context::ContextRc::new(&mainloop, None).map_err(failed)?;
    let core = context.connect_rc(None).map_err(failed)?;
    let registry = core.get_registry_rc().map_err(failed)?;

    let seen: Rc<RefCell<Seen>> = Rc::default();
    let sink = Rc::clone(&seen);
    let _listener = registry
        .add_listener_local()
        .global(move |global| {
            let Some(props) = global.props else { return };
            match global.type_ {
                pipewire::types::ObjectType::Node => {
                    let source = props
                        .get("media.class")
                        .is_some_and(|class| class.starts_with("Audio/Source"));
                    if source {
                        sink.borrow_mut().sources.push(
                            props
                                .iter()
                                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                                .collect(),
                        );
                    }
                }
                pipewire::types::ObjectType::Metadata
                    if props.get("metadata.name") == Some("default") =>
                {
                    sink.borrow_mut().default_metadata = Some(global.id);
                }
                _ => {}
            }
        })
        .register();

    let timed_out = Rc::new(Cell::new(false));
    let timer_flag = Rc::clone(&timed_out);
    let timer_loop = mainloop.clone();
    let timer = mainloop.loop_().add_timer(move |_| {
        timer_flag.set(true);
        timer_loop.quit();
    });
    if let Err(error) = timer.update_timer(Some(PROBE_DEADLINE), None).into_result() {
        tracing::warn!(%error, "upstream probe: no deadline timer");
    }

    sync(&mainloop, &core, &timed_out)?;

    let default: Rc<RefCell<Option<String>>> = Rc::default();
    let metadata_id = seen.borrow().default_metadata;
    let _metadata = match metadata_id {
        Some(id) => {
            let global = pipewire::registry::GlobalObject::<&pipewire::spa::utils::dict::DictRef> {
                id,
                permissions: pipewire::permissions::PermissionFlags::empty(),
                type_: pipewire::types::ObjectType::Metadata,
                version: 0,
                props: None,
            };
            let metadata = registry
                .bind::<pipewire::metadata::Metadata, _>(&global)
                .map_err(failed)?;
            let out = Rc::clone(&default);
            let listener = metadata
                .add_listener_local()
                .property(move |subject, key, _type, value| {
                    if subject == pipewire::core::PW_ID_CORE && key == Some("default.audio.source")
                    {
                        *out.borrow_mut() = value.and_then(default_source_name);
                    }
                    0
                })
                .register();
            sync(&mainloop, &core, &timed_out)?;
            Some((metadata, listener))
        }
        None => None,
    };
    if timed_out.get() {
        tracing::warn!("upstream probe: PipeWire did not answer in time");
    }
    let sources = std::mem::take(&mut seen.borrow_mut().sources);
    let default = default.borrow_mut().take();
    Ok((sources, default))
}

/// Run the loop until the daemon has answered everything sent so far, or the deadline.
fn sync(
    mainloop: &pipewire::main_loop::MainLoopRc,
    core: &pipewire::core::CoreRc,
    timed_out: &Rc<Cell<bool>>,
) -> Result<(), ProbeError> {
    let pending = core.sync(0).map_err(|error| ProbeError(Box::new(error)))?;
    let done = Rc::new(Cell::new(false));
    let done_flag = Rc::clone(&done);
    let quit_loop = mainloop.clone();
    let _core_listener = core
        .add_listener_local()
        .done(move |id, seq| {
            if id == pipewire::core::PW_ID_CORE && seq == pending {
                done_flag.set(true);
                quit_loop.quit();
            }
        })
        .register();
    while !done.get() && !timed_out.get() {
        mainloop.run();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(pairs: &[(&str, &str)]) -> NodeProps {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect()
    }

    fn hardware() -> NodeProps {
        node(&[
            ("node.name", "alsa_input.usb-Blue_Yeti-00.analog-stereo"),
            ("node.description", "Yeti Stereo Microphone"),
            ("media.class", "Audio/Source"),
        ])
    }

    fn easy_effects() -> NodeProps {
        node(&[
            ("node.name", "easyeffects_source"),
            ("node.description", "Easy Effects Source"),
            ("media.class", "Audio/Source/Virtual"),
        ])
    }

    #[test]
    fn a_hardware_microphone_has_nothing_upstream() {
        assert_eq!(classify_source(&hardware()), None);
    }

    #[test]
    fn each_processor_is_known_by_how_it_names_its_node() {
        assert_eq!(
            classify_source(&easy_effects()),
            Some(UpstreamProcessor::EasyEffects)
        );
        assert_eq!(
            classify_source(&node(&[
                ("node.name", "nui_mic_remap"),
                ("node.description", "NoiseTorch Microphone for Yeti"),
            ])),
            Some(UpstreamProcessor::NoiseTorch)
        );
        assert_eq!(
            classify_source(&node(&[
                ("node.name", "rnnoise_source"),
                ("node.description", "Noise Canceling source"),
                ("node.group", "filter-chain-1234-56"),
            ])),
            Some(UpstreamProcessor::FilterChain {
                name: "Noise Canceling source".to_owned()
            })
        );
        assert_eq!(
            classify_source(&node(&[
                ("node.name", "deepfilter_source"),
                ("node.link-group", "filter-chain-1234-57"),
            ])),
            Some(UpstreamProcessor::FilterChain {
                name: "deepfilter_source".to_owned()
            })
        );
    }

    #[test]
    fn the_default_source_is_read_from_its_metadata_value() {
        assert_eq!(
            default_source_name(r#"{"name":"easyeffects_source"}"#).as_deref(),
            Some("easyeffects_source")
        );
        assert_eq!(
            default_source_name(r#"{ "name" : "odd\"name" }"#).as_deref(),
            Some("odd\"name")
        );
        assert_eq!(default_source_name("{}"), None);
        assert_eq!(default_source_name(r#"{"name":"unterminated"#), None);
    }

    #[test]
    fn a_named_device_is_probed_else_the_default_source() {
        let sources = [hardware(), easy_effects()];
        assert_eq!(
            upstream_of(&sources, None, Some("easyeffects_source")).map(|f| f.processor),
            Some(UpstreamProcessor::EasyEffects),
            "Easy Effects as the default source, not picked by name (R6)"
        );
        assert_eq!(
            upstream_of(
                &sources,
                Some("Yeti Stereo Microphone"),
                Some("easyeffects_source")
            ),
            None,
            "the hardware microphone picked by name bypasses Easy Effects"
        );
        assert_eq!(
            upstream_of(&sources, Some("Easy Effects Source"), None).map(|f| f.processor),
            Some(UpstreamProcessor::EasyEffects)
        );
        assert_eq!(
            upstream_of(&sources, Some("a device PipeWire does not know"), None),
            None
        );
    }
}

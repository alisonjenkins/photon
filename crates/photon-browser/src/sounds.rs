//! Short sounds in a page, such as the one for a mention.

use photon_platform::sound::SoundClip;
use photon_platform::sound::SoundError;
use photon_platform::sound::SoundOutput;
use wasm_bindgen::JsCast as _;
use wasm_bindgen::JsValue;
use wasm_bindgen::prelude::Closure;
use web_sys::AudioContext;
use web_sys::AudioScheduledSourceNode;

use crate::browser_pump::sample_rate_f32;
use crate::page_hook::was_touched;

/// Plays sounds with the browser's Web Audio. It holds nothing between them, so the browser
/// lets its audio thread and the speaker rest.
#[derive(Debug, Clone, Copy, Default)]
pub struct PageSounds;

impl SoundOutput for PageSounds {
    /// A page the user has not touched yet may make no sound, and the browser would keep the
    /// clip to play it later. It is dropped then.
    fn play(&self, clip: SoundClip, volume: f32) -> Result<(), SoundError> {
        if !was_touched() {
            tracing::debug!("the page may not make a sound yet");
            return Ok(());
        }
        start(&clip, volume).map_err(|error| SoundError::Backend {
            source: format!("{error:?}").into(),
        })
    }
}

fn start(clip: &SoundClip, volume: f32) -> Result<(), JsValue> {
    let context = AudioContext::new()?;
    let started = play_through(&context, clip, volume);
    if started.is_err() {
        let _ = context.close();
    }
    started
}

/// Play `clip` through `context`, which closes at its end.
fn play_through(context: &AudioContext, clip: &SoundClip, volume: f32) -> Result<(), JsValue> {
    let samples = u32::try_from(clip.samples.len()).unwrap_or(u32::MAX);
    let buffer = context.create_buffer(1, samples, sample_rate_f32(clip.sample_rate))?;
    buffer.copy_to_channel(&clip.samples, 0)?;
    let gain = context.create_gain()?;
    gain.gain().set_value(volume);
    gain.connect_with_audio_node(&context.destination())?;
    let source = context.create_buffer_source()?;
    source.set_buffer(Some(&buffer));
    source.connect_with_audio_node(&gain)?;
    let ending = context.clone();
    let ended = Closure::once_into_js(move || {
        let _ = ending.close();
    });
    let scheduled: &AudioScheduledSourceNode = source.as_ref();
    scheduled.set_onended(Some(ended.unchecked_ref()));
    source.start()
}

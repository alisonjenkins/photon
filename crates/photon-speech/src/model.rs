//! The speech model, run with `tract`.
//!
//! It has three parts. The encoder turns 650 ms of sound into seven numbers-of-the-sound,
//! remembering the 5.6 s before. For each of them the joiner says which piece of a word
//! comes next, or none, with the help of the predictor, which knows the pieces so far.

use std::io::Cursor;
use std::sync::Arc;

use tract_onnx::prelude::{
    Datum, DatumType, Framework, InferenceFact, InferenceModelExt, IntoRunnable, IntoTValue,
    TValue, TVec, Tensor, TractResult, TypedRunnableModel, tvec,
};

use crate::spectrum::BANDS;
use crate::words::Pieces;

/// Steps the encoder looks at in one go.
pub const LOOK: usize = 65;
/// Steps from one go to the next.
pub const GO: usize = 56;
/// Values that say how one moment sounds.
const SOUND: usize = 512;
/// Values the predictor remembers.
const MEMORY: usize = 640;
/// The encoder's layers, and what each keeps of the sound before.
const LAYERS: usize = 17;
const PAST: usize = 70;
const PAST_TIME: usize = 8;
/// Pieces one moment may give; more only comes of a sound the model makes nothing of.
const MOST_PIECES: usize = 8;

/// Why words cannot be made.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("speech recognition failed: {reason}")]
pub struct SpeechError {
    reason: String,
}

pub fn failed(error: impl std::fmt::Display) -> SpeechError {
    SpeechError {
        reason: format!("{error:#}"),
    }
}

/// The files of the model, as [`crate::files`] lists them.
#[derive(Debug, Clone, Copy)]
pub struct ModelBytes<'a> {
    pub encoder: &'a [u8],
    pub predictor: &'a [u8],
    pub joiner: &'a [u8],
    pub pieces: &'a [u8],
}

type Plan = Arc<TypedRunnableModel>;

/// The loaded model. A clone shares it.
#[derive(Clone)]
pub struct SpeechModel {
    encoder: Plan,
    predictor: Plan,
    joiner: Plan,
    pub(crate) pieces: Arc<Pieces>,
}

impl std::fmt::Debug for SpeechModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SpeechModel").finish_non_exhaustive()
    }
}

/// What the model remembers of one voice.
pub struct Memory {
    channel: TValue,
    time: TValue,
    filled: TValue,
    /// The predictor's two states, and what it said of the last piece.
    states: [TValue; 2],
    guess: TValue,
}

impl SpeechModel {
    /// Reads the model. It takes seconds, so do it on a thread of its own.
    ///
    /// # Errors
    /// [`SpeechError`] when the files are not the model's.
    pub fn load(bytes: ModelBytes<'_>) -> Result<Self, SpeechError> {
        let real = f32::datum_type();
        let whole = i32::datum_type();
        let long = i64::datum_type();
        let encoder = plan(
            bytes.encoder,
            &[
                (real, &[1, BANDS, LOOK]),
                (long, &[1]),
                (real, &[1, LAYERS, PAST, SOUND]),
                (real, &[1, LAYERS, SOUND, PAST_TIME]),
                (long, &[1]),
            ],
        );
        let predictor = plan(
            bytes.predictor,
            &[
                (whole, &[1, 1]),
                (whole, &[1]),
                (real, &[1, 1, MEMORY]),
                (real, &[1, 1, MEMORY]),
            ],
        );
        let joiner = plan(
            bytes.joiner,
            &[(real, &[1, SOUND, 1]), (real, &[1, MEMORY, 1])],
        );
        Ok(Self {
            encoder: encoder.map_err(failed)?,
            predictor: predictor.map_err(failed)?,
            joiner: joiner.map_err(failed)?,
            pieces: Arc::new(Pieces::read(bytes.pieces)?),
        })
    }

    /// The memory of a voice that has said nothing.
    ///
    /// # Errors
    /// [`SpeechError`] when the model fails.
    pub fn fresh(&self) -> Result<Memory, SpeechError> {
        let none = |shape: &[usize]| {
            Tensor::zero::<f32>(shape)
                .map(IntoTValue::into_tvalue)
                .map_err(failed)
        };
        let mut memory = Memory {
            channel: none(&[1, LAYERS, PAST, SOUND])?,
            time: none(&[1, LAYERS, SOUND, PAST_TIME])?,
            filled: long(0)?,
            states: [none(&[1, 1, MEMORY])?, none(&[1, 1, MEMORY])?],
            guess: none(&[1, MEMORY, 1])?,
        };
        self.predict(&mut memory, self.pieces.nothing())?;
        Ok(memory)
    }

    /// The pieces said in [`LOOK`] steps, given band by band.
    ///
    /// # Errors
    /// [`SpeechError`] when the model fails, or `steps` are not that many.
    pub fn hear(&self, memory: &mut Memory, steps: &[f32]) -> Result<Vec<usize>, SpeechError> {
        let sound = Tensor::from_shape(&[1, BANDS, LOOK], steps).map_err(failed)?;
        let steps = i64::try_from(LOOK).map_err(failed)?;
        let out = self
            .encoder
            .run(tvec!(
                sound.into_tvalue(),
                long(steps)?,
                memory.channel.clone(),
                memory.time.clone(),
                memory.filled.clone(),
            ))
            .map_err(failed)?;
        let [moments, _, channel, time, filled] = exactly(out)?;
        memory.channel = channel;
        memory.time = time;
        // tract works out sizes in a type of its own.
        let filled = filled.cast_to::<i64>().map_err(failed)?;
        memory.filled = filled.into_owned().into_tvalue();
        self.pick(memory, &moments)
    }

    /// The likeliest pieces of `moments`, one after another.
    fn pick(&self, memory: &mut Memory, moments: &Tensor) -> Result<Vec<usize>, SpeechError> {
        let mut said = Vec::new();
        let count = moments.shape().get(2).copied().unwrap_or(0);
        for at in 0..count {
            let end = at.saturating_add(1);
            let moment = moments.slice(2, at, end).map_err(failed)?.into_tvalue();
            for _ in 0..MOST_PIECES {
                let out = self
                    .joiner
                    .run(tvec!(moment.clone(), memory.guess.clone()))
                    .map_err(failed)?;
                let [chances] = exactly(out)?;
                let chances = chances.to_plain_array_view::<f32>().map_err(failed)?;
                let best = chances.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1));
                let piece = best.map_or_else(|| self.pieces.nothing(), |(piece, _)| piece);
                if piece == self.pieces.nothing() {
                    break;
                }
                said.push(piece);
                self.predict(memory, piece)?;
            }
        }
        Ok(said)
    }

    /// Tells the predictor that `piece` was said.
    fn predict(&self, memory: &mut Memory, piece: usize) -> Result<(), SpeechError> {
        let piece = i32::try_from(piece).map_err(failed)?;
        let [first, second] = memory.states.clone();
        let out = self
            .predictor
            .run(tvec!(
                Tensor::from_shape(&[1, 1], &[piece])
                    .map_err(failed)?
                    .into_tvalue(),
                Tensor::from_shape(&[1], &[1_i32])
                    .map_err(failed)?
                    .into_tvalue(),
                first,
                second,
            ))
            .map_err(failed)?;
        let [guess, _, first, second] = exactly(out)?;
        memory.guess = guess;
        memory.states = [first, second];
        Ok(())
    }
}

fn long(value: i64) -> Result<TValue, SpeechError> {
    Tensor::from_shape(&[1], &[value])
        .map(IntoTValue::into_tvalue)
        .map_err(failed)
}

fn exactly<const N: usize>(out: TVec<TValue>) -> Result<[TValue; N], SpeechError> {
    let count = out.len();
    <[TValue; N]>::try_from(out.into_vec())
        .map_err(|_| failed(format!("the model gave {count} outputs and not {N}")))
}

/// Keeps tract from Intel's AMX instructions, which only server processors have.
///
/// With them the app crashes (a segmentation fault in `avx512amx_mmm_i32_8x8`, tract-linalg
/// 0.23.12) while a voice message is written out. This has to come before anything else asks
/// tract for a model, because it looks at the processor once.
#[cfg(target_arch = "x86_64")]
fn leave_out_amx() {
    // It only fails for a name tract does not know, and the test below knows of that.
    let _ = tract_onnx::tract_core::knobs::set_app_global("TRACT_CPU_ISA", "-amx-int8");
}

#[cfg(not(target_arch = "x86_64"))]
const fn leave_out_amx() {}

/// Reads one part, for inputs of just these shapes.
fn plan(bytes: &[u8], inputs: &[(DatumType, &[usize])]) -> TractResult<Plan> {
    leave_out_amx();
    // The files name sizes that are fixed here; what they say of them is left out so that
    // the two do not disagree.
    let mut model = tract_onnx::onnx()
        .with_ignore_value_info(true)
        .with_ignore_output_shapes(true)
        .model_for_read(&mut Cursor::new(bytes))?;
    for (at, (kind, shape)) in inputs.iter().enumerate() {
        model = model.with_input_fact(at, InferenceFact::dt_shape(*kind, *shape))?;
    }
    model.into_optimized()?.into_runnable()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_arch = "x86_64")]
    fn tract_does_not_use_amx() {
        assert!(plan(b"no model", &[]).is_err());
        let knobs = tract_onnx::tract_core::knobs::all();
        let isa = knobs.iter().find(|knob| knob.name == "TRACT_CPU_ISA");
        assert!(isa.is_some_and(|isa| (isa.current)().contains("-amx-int8")));
    }
}

//! Writes down what is said in WAV files, and how long that took:
//! `hear <folder of the model> <16 kHz mono 16-bit WAV>...`

use std::path::Path;
use std::time::Instant;

use photon_speech::{Listener, ModelBytes, SpeechModel, files};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let folder = args.next().ok_or("give the folder of the model")?;
    let read = |file: files::ModelFile| std::fs::read(Path::new(&folder).join(file.name));
    let start = Instant::now();
    let model = SpeechModel::load(ModelBytes {
        encoder: &read(files::ENCODER)?,
        predictor: &read(files::PREDICTOR)?,
        joiner: &read(files::JOINER)?,
        pieces: &read(files::PIECES)?,
    })?;
    println!("loaded in {:?}", start.elapsed());
    for path in args {
        let bytes = std::fs::read(&path)?;
        let sound: Vec<f32> = bytes
            .get(44..)
            .unwrap_or_default()
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| f32::from(i16::from_le_bytes(*pair)) / 32_768.0)
            .chain(std::iter::repeat_n(0.0, 32_000))
            .collect();
        let (start, mut heard) = (Instant::now(), Vec::new());
        let mut listener = Listener::new(model.clone());
        for piece in sound.chunks(320) {
            listener.hear(piece, &mut heard)?;
        }
        let spent = start.elapsed();
        println!("{path}: {spent:?} for {} ms of sound", sound.len() / 16);
        for line in heard.iter().filter(|line| line.ended) {
            println!("  {}", line.text);
        }
    }
    Ok(())
}

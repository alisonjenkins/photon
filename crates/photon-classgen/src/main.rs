//! `photon-classgen <out-dir>`: writes `<out-dir>/<CLASS_NAME>.class`, ready for d8.

use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage: photon-classgen <out-dir>";

fn write_class(out: &Path) -> Result<PathBuf, Box<dyn Error>> {
    let bytes = photon_classgen::generate()?;
    let file = out.join(format!("{}.class", photon_classgen::CLASS_NAME));
    let dir = out.join(
        photon_classgen::CLASS_NAME
            .rsplit_once('/')
            .map_or("", |(dir, _)| dir),
    );
    fs::create_dir_all(&dir)?;
    fs::write(&file, bytes)?;
    Ok(file)
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let (Some(out), None) = (args.next(), args.next()) else {
        eprintln!("{USAGE}");
        return ExitCode::from(64);
    };
    let out = PathBuf::from(out);
    match write_class(&out) {
        Ok(file) => {
            println!("{}", file.display());
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("photon-classgen: {error}");
            ExitCode::FAILURE
        }
    }
}

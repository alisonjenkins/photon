//! Translates a text with models that are in a folder already:
//! `say <folder> <into> <text>`. Without a file it says where that is to be had.
#![allow(clippy::print_stdout, reason = "it prints what it was asked for")]

use std::time::Instant;

use photon_translate::guess;
use photon_translate::route;
use photon_translate::translate;

fn main() {
    let mut words = std::env::args().skip(1);
    let (Some(folder), Some(into), Some(text)) = (words.next(), words.next(), words.next()) else {
        println!("say <folder> <into> <text>");
        return;
    };
    let from = guess(&text, "");
    println!("it seems to be {from:?}");
    let pairs = route(from.unwrap_or_default(), &into);
    let start = Instant::now();
    let said = translate(&pairs, &text, &|file| {
        let path = std::path::Path::new(&folder).join(file.name());
        std::fs::read(path).inspect_err(|_| println!("{} is at {}", file.name(), file.url()))
    }, &|| true);
    match said {
        Ok(said) => println!("{said}\n{:?}", start.elapsed()),
        Err(error) => println!("{error}"),
    }
}

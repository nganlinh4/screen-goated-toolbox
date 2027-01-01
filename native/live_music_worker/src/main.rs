//! Plays for the program that started this one.

use sgt_live_music::{Stage, perform};

fn main() {
    let arguments = std::env::args_os().skip(1).collect();
    perform(
        || Stage::from_arguments(arguments),
        std::io::stdin(),
        std::io::stdout(),
    )
}

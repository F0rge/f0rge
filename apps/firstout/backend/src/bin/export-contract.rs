//! Writes the OpenAPI document to the path given, or to standard output.

use std::{env, fs, io};

use firstout_backend::app;

fn main() -> io::Result<()> {
    let document = app::openapi().to_pretty_json().map_err(io::Error::other)? + "\n";
    match env::args().nth(1) {
        Some(path) => fs::write(path, document),
        None => {
            print!("{document}");
            Ok(())
        }
    }
}

//! Makes the release note (`update.json`) that the updater reads.
//!
//! `note VERSION FOLDER` describes the setup program in that folder, and `note-dev` the one of
//! Hedgewren Dev.

use std::error::Error;
use std::fs;
use std::path::Path;

use hedgewren_updater::{NOTE, Note, SETUP};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [kind @ ("note" | "note-dev"), version, folder] => {
            let folder = Path::new(folder);
            let note = Note::new(kind == "note-dev", version.parse()?, &folder.join(SETUP))?;
            fs::write(folder.join(NOTE), serde_json::to_string_pretty(&note)?)?;
        }
        _ => return Err("note[-dev] VERSION FOLDER".into()),
    }
    Ok(())
}

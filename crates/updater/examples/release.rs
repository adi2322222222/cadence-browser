//! Makes the files of a release that the updater reads.
//!
//! `note VERSION FOLDER` describes the setup program in that folder, and `note-dev` the one of
//! Hedgewren Dev.
//! `test-key KEY_FOLDER` and `test-sign KEY_FOLDER FOLDER` stand in for the real key in `tests/update.ps1`.

use std::error::Error;
use std::fs::{self, File};
use std::path::Path;

use hedgewren_updater::{NOTE, Note, SETUP, SIGNATURE};
use minisign::{KeyAlgorithm, KeyPair, PublicKey, SecretKeyBox};

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        [kind @ ("note" | "note-dev"), version, folder] => {
            let folder = Path::new(folder);
            let note = Note::new(kind == "note-dev", version.parse()?, &folder.join(SETUP))?;
            fs::write(folder.join(NOTE), serde_json::to_string_pretty(&note)?)?;
        }
        ["test-key", folder] => {
            let keys = KeyPair::generate_unencrypted_keypair(KeyAlgorithm::SlhDsa)?;
            fs::write(Path::new(folder).join("test.key"), keys.sk.to_box(None)?.into_string())?;
            println!("{}", keys.pk.to_base64());
        }
        ["test-sign", key_folder, folder] => {
            let folder = Path::new(folder);
            let key = fs::read_to_string(Path::new(key_folder).join("test.key"))?;
            let key = SecretKeyBox::from_string(&key)?.into_unencrypted_secret_key()?;
            let note = File::open(folder.join(NOTE))?;
            let public = PublicKey::from_secret_key(&key)?;
            let signature = minisign::sign(Some(&public), &key, note, None, None)?;
            fs::write(folder.join(SIGNATURE), signature.to_bytes())?;
        }
        _ => {
            return Err(
                "note[-dev] VERSION FOLDER | test-key KEY_FOLDER | test-sign KEY_FOLDER FOLDER"
                    .into(),
            );
        }
    }
    Ok(())
}

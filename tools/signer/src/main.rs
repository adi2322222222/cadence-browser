//! Makes the key that signs new versions, and signs with it.
//!
//! `installer/make-key.ps1` and `installer/publish.ps1` show a window for the passphrase and send it
//! to the standard input, as numbers like `70-61-73-73`. It is never an argument, because other
//! programs can read those.

use std::error::Error;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;

use minisign::{KeyAlgorithm, KeyPair, PublicKey, SecretKey, SecretKeyBox};

const PRIVATE: &str = "hedgewren.key";
const PUBLIC: &str = "hedgewren.pub";

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["key", folder] => println!("{}", make_key(Path::new(folder), &passphrase()?)?),
        ["sign", folder, file, comment] => sign(Path::new(folder), file, comment, &passphrase()?)?,
        _ => return Err("key FOLDER | sign FOLDER FILE COMMENT".into()),
    }
    Ok(())
}

fn passphrase() -> Result<String, Box<dyn Error>> {
    let mut text = String::new();
    io::stdin().read_to_string(&mut text)?;
    let numbers = text.trim_matches(|sign: char| !sign.is_ascii_hexdigit()).split('-');
    let bytes: Result<_, _> = numbers.map(|number| u8::from_str_radix(number, 16)).collect();
    Ok(String::from_utf8(bytes?)?)
}

/// Returns the public half. It is safe from quantum computers, as far as anyone knows.
fn make_key(folder: &Path, passphrase: &str) -> Result<String, Box<dyn Error>> {
    let (mut public, mut private) = (Vec::new(), Vec::new());
    let keys = KeyPair::generate_and_write_encrypted_keypair(
        KeyAlgorithm::SlhDsa,
        &mut public,
        &mut private,
        None,
        Some(passphrase.to_owned()),
    )?;
    fs::create_dir_all(folder)?;
    for (name, contents) in [(PRIVATE, private), (PUBLIC, public)] {
        // An older key is never replaced.
        let mut file = File::create_new(folder.join(name))?;
        file.write_all(&contents)?;
        file.sync_all()?;
    }
    // Better to find out now than at the first update whether the file and the passphrase work.
    open(folder, passphrase)?;
    Ok(keys.pk.to_base64())
}

fn open(folder: &Path, passphrase: &str) -> Result<SecretKey, Box<dyn Error>> {
    let key = SecretKeyBox::from_string(&fs::read_to_string(folder.join(PRIVATE))?)?;
    let key = key.into_secret_key(Some(passphrase.to_owned()));
    key.map_err(|error| format!("The passphrase doesn't open the key: {error}").into())
}

/// Puts the signature next to the file.
fn sign(folder: &Path, file: &str, comment: &str, passphrase: &str) -> Result<(), Box<dyn Error>> {
    let key = open(folder, passphrase)?;
    let public = PublicKey::from_secret_key(&key)?;
    // The comment is public. Without one, the signature only says when it was made.
    let signature = minisign::sign(Some(&public), &key, File::open(file)?, Some(comment), None)?;
    minisign::verify(&public, &signature, File::open(file)?, true, false, false)?;
    fs::write(format!("{file}{}", key.algorithm().signature_suffix()), signature.to_bytes())?;
    Ok(())
}

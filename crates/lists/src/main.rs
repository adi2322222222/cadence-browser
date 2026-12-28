//! The daily job: takes the lists from their makers, checks them, and writes the two files to
//! publish.
//!
//! `hedgewren-lists OUT [PUBLISHED]` writes `lists.json.gz` and `lists.json` into the folder `OUT`,
//! unless the lists are the same as the ones that `PUBLISHED`, the note that is out now, is about.

use std::error::Error;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use std::{env, fs};

use hedgewren_blocker::pack::PASSING;
use hedgewren_lists::{BUNDLE, LOGS, Lists, NOTE, Note, bundle, ready, upstream};
use hedgewren_transparency::Logs;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

const FROM: &str = "https://raw.githubusercontent.com/uBlockOrigin/uAssets/master";
/// The list of public logs for certificates, in the source of Chrome.
const LOGS_FROM: &str = "https://raw.githubusercontent.com/chromium/chromium/main/components/\
                         certificate_transparency/data/log_list.json";
/// The copies in the repository, to notice a list that shrank or grew out of all proportion.
const COPIES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../blocker/lists");
/// The size of the list of websites that are harmful right now, in bytes, on an ordinary day.
const USUAL: u64 = 64 * 1024;
const LARGEST_LIST: u64 = 16 * 1024 * 1024;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args().skip(1).collect();
    let (out, published) = match args.as_slice() {
        [out] => (Path::new(out), None),
        [out, published] => (Path::new(out), Some(Path::new(published))),
        _ => return Err("hedgewren-lists OUT [PUBLISHED]".into()),
    };
    let tls = TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build();
    let agent: Agent = Agent::config_builder()
        .tls_config(tls)
        .https_only(true)
        .user_agent("Hedgewren")
        .timeout_global(Some(Duration::from_secs(5 * 60)))
        .build()
        .into();
    let mut lists = Lists::new();
    for (name, path) in upstream() {
        let text = agent.get(format!("{FROM}/{path}")).call().and_then(|answer| {
            answer.into_body().with_config().limit(LARGEST_LIST).read_to_string()
        });
        if name == PASSING {
            // There is no copy here, and the others are worth more than this one.
            match text {
                Ok(text) if looks_like(name, &text, USUAL).is_ok() => {
                    lists.insert(name.to_owned(), text);
                }
                _ => println!("{name} is left out today."),
            }
            continue;
        }
        let text = text?;
        looks_like(name, &text, fs::metadata(format!("{COPIES}/{name}.txt"))?.len())?;
        lists.insert(name.to_owned(), text);
    }
    ready(&lists)?;
    // The browser has one of its own, and the block lists are worth more than this one.
    let logs = agent.get(LOGS_FROM).call().and_then(|answer| answer.into_body().read_to_string());
    match logs {
        Ok(logs) if Logs::read(&logs).is_some_and(|logs| logs.is_complete()) => {
            lists.insert(LOGS.to_owned(), logs);
        }
        _ => println!("{LOGS} is left out today."),
    }

    let made = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();
    let (note, bytes) = bundle(&lists, made)?;
    let published = published.and_then(|path| fs::read(path).ok());
    let published = published.and_then(|note| serde_json::from_slice::<Note>(&note).ok());
    if published.is_some_and(|published| published.sha256 == note.sha256) {
        println!("Nothing changed since the last time.");
        return Ok(());
    }
    fs::create_dir_all(out)?;
    fs::write(out.join(BUNDLE), bytes)?;
    fs::write(out.join(NOTE), serde_json::to_vec_pretty(&note)?)?;
    println!("{} lists, {} bytes", lists.len(), note.size);
    Ok(())
}

/// A list that is no list, or far off its old size, is a mistake somewhere.
fn looks_like(name: &str, text: &str, copy: u64) -> Result<(), String> {
    let size = text.len() as u64;
    if text.trim_start().starts_with('<') {
        return Err(format!("{name} is a web page, not a list"));
    }
    if size < copy / 2 || size > copy * 4 {
        return Err(format!("{name} has {size} bytes, and the copy here {copy}"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_broken_list_stops_the_job() {
        assert!(looks_like("a", "||x.example^\n", 14).is_ok());
        assert!(looks_like("a", "<!DOCTYPE html>", 15).is_err());
        assert!(looks_like("a", "", 100).is_err());
        assert!(looks_like("a", &"x".repeat(500), 100).is_err());
    }
}

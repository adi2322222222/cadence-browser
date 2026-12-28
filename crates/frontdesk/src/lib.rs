//! The front desk: where an AI agent arrives that works somewhere else, such as Claude on a phone.
//!
//! It speaks HTTP with the internet, so it is the part of Hedgewren that anyone can send something to.
//! That is why it runs in a process of its own, in the same container as the page of a website. It has
//! no network and no files there. The browser passes on the bytes of each connection (`reception.rs`),
//! and gets back only lines of the Model Context Protocol from programs that the person paired. So
//! whoever breaks into this process can do what such a program can do, and no more.
//!
//! - `address.rs` is the address at which programs find it.
//! - `keys.rs` decides who gets in: the one-time code, and the keys that come after it.
//! - `mcp.rs` checks what programs want before the browser hears of it.
//! - `sign_in.rs` has the page on which the person types the code.
//! - `desk.rs` puts these together in the process, and `stream.rs` has its connections.

mod address;
mod desk;
mod keys;
mod mcp;
mod message;
mod reception;
mod sign_in;
mod stream;

pub use address::{Address, NoAddress};
pub use desk::{token, work};
pub use keys::{CODE_LETTERS, INVITED, MOST_PROGRAMS, MOST_TRIES, Paired, Said, new_code};
pub use message::Program;
pub use reception::{News, Reception};

/// The time in seconds since 1970.
fn now() -> u64 {
    std::time::UNIX_EPOCH.elapsed().map_or(0, |time| time.as_secs())
}

/// For `fuzz`: everything that a stranger can send before and after signing in, and what must hold
/// for it. The first line is a question or the headers, and the rest a message.
#[cfg(any(fuzzing, test))]
pub fn read_anything(bytes: &[u8]) {
    let text = String::from_utf8_lossy(bytes);
    if let Ok(address) = Address::read(&text) {
        assert!(address.is_host(address.host()), "{address:?}");
        assert!(!address.host().contains(['/', '@', ' ', '\r', '\n']), "{address:?}");
    }
    let (first, body) = text.split_once('\n').unwrap_or((&text, ""));
    let address = Address::read("https://my-pc.tail1234.ts.net").expect("this is one");
    if let Some(question) = sign_in::Request::read(first)
        && let Some(wish) = question.wish(&address)
    {
        // Whatever else is in the question, a grant goes only to a program that we know.
        let place = question.way_back(&wish, "code", "grant", &address);
        let (program, query) = place.split_once('?').expect("the grant comes after this");
        assert!(sign_in::program(program).is_some(), "{place}");
        assert!(query.starts_with("code=grant&") && !place.contains(['\r', '\n']), "{place}");
        // And none of it can add anything to the page.
        let marks = |question: &sign_in::Request| {
            let page = sign_in::ask_for_code(question, &wish, None);
            ['<', '>', '"', '\''].map(|mark| page.matches(mark).count())
        };
        assert_eq!(marks(&question), marks(&question.without_words()));
    }
    let mut words = first.split(' ');
    let all = mcp::Headers { version: words.next(), method: words.next(), name: words.next() };
    for headers in [all, mcp::Headers::default()] {
        if let Ok(mcp::Message::Request(request)) = mcp::Message::read(&headers, body.as_bytes()) {
            // It is one line for the browser, with our number and not with theirs.
            let (line, asked) = request.line(7);
            assert!(!line.contains(['\r', '\n']), "{line}");
            let (number, answer) = mcp::answer(&line).expect("it has a number");
            assert_eq!(number, 7);
            assert_eq!(asked.reply(answer).body["id"], asked.id);
        }
    }
}

#[cfg(test)]
mod tests {
    /// The inputs that the machine in `fuzz` begins with.
    #[test]
    fn what_strangers_send_is_harmless() {
        let start =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fuzz/start/visitor");
        let files: Vec<_> = std::fs::read_dir(start).unwrap().collect();
        assert!(files.len() > 2);
        for file in files {
            super::read_anything(&std::fs::read(file.unwrap().path()).unwrap());
        }
    }
}

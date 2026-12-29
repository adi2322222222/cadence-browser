//! Rules from a list whose owner turned bad. They may hide things and block things, and that is all.
#![no_main]

use cssparser::{Parser, Token};
use hedgewren_blocker::{Blocker, pack};
use hedgewren_core::{Preset, Request, RequestKind, Url};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|list: &str| {
    // No list of uBlock Origin or our own: those may do more.
    let read =
        |name: &str| Ok(if name == "easylist/easylist" { list.to_owned() } else { String::new() });
    let Ok(packed) = pack(read) else { return };
    assert!(packed.powerful.is_empty() && packed.ways.is_empty(), "{packed:?}");
    let blocker = Blocker::from_packed(packed).expect("the same code wrote it");
    let page = Url::parse("https://bank.example/login?user=1").unwrap();
    let dressing = blocker.dress(&page, Preset::Standard);
    let mut parser = Parser::new(&dressing.style);
    check(&mut parser, true, &dressing.style);
    let request = Request {
        url: Url::parse("https://cdn.example/a.js?b=1").unwrap(),
        page: Some(page.clone()),
        kind: RequestKind::Script,
        method: "GET".to_owned(),
        asked_by_person: false,
    };
    blocker.check(&request, Preset::Standard);
    assert_eq!(blocker.end(&request, false), None);
    // Leaving out a part of an address never leads to another website.
    if let Some(url) = blocker.without_codes(&request) {
        assert_eq!(url.origin(), request.url.origin());
    }
    // A policy names nobody who hears about the page.
    let visit = Request { url: page, kind: RequestKind::Page, ..request };
    let policy = blocker.policy(&visit).unwrap_or_default();
    for part in policy.split([',', ';']) {
        let name = part.split_ascii_whitespace().next().unwrap_or_default().to_ascii_lowercase();
        assert!(!name.starts_with("report"), "{policy}");
    }
});

/// Nothing in this style sheet loads something.
fn check(parser: &mut Parser, is_outside: bool, sheet: &str) {
    while let Ok(token) = parser.next() {
        let is_open = match token {
            Token::Function(name) => {
                let name = name.to_ascii_lowercase();
                assert!(!["url", "src", "image", "image-set"].contains(&name.as_str()), "{sheet}");
                true
            }
            Token::UnquotedUrl(_) => panic!("{sheet}"),
            Token::AtKeyword(_) => panic!("{sheet}"),
            Token::CloseCurlyBracket if is_outside => panic!("{sheet}"),
            Token::CurlyBracketBlock | Token::SquareBracketBlock | Token::ParenthesisBlock => true,
            _ => false,
        };
        if is_open {
            let _ = parser.parse_nested_block(|parser| {
                check(parser, false, sheet);
                Ok::<_, cssparser::ParseError<()>>(())
            });
        }
    }
}

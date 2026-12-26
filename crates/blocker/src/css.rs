//! Looks at the parts of a style sheet that come from a list.
//!
//! The browser puts them into pages in the name of the person. A rule that loads a picture could tell
//! its owner what is on the page: "if the password starts with an a, get this picture". And a rule
//! that writes something could say "Your account is locked, call this number" on the page of a bank.

use cssparser::{
    AtRuleParser, ParseError, Parser, ParserState, QualifiedRuleParser, StyleSheetParser, Token,
};

/// What can load something. Names count in any spelling, and `url(…)` without quotes is a token of
/// its own.
const LOADS: [&str; 5] = ["url", "src", "image", "image-set", "-webkit-image-set"];

/// Whether this makes one single rule that loads and writes nothing, and leaves the rules after it
/// alone.
pub fn is_harmless(selector: &str, style: &str) -> bool {
    // A bracket or a quote that stays open would swallow the second rule.
    let sheet = format!("{selector}{{{style}}}\nend{{}}");
    let mut parser = Parser::new(&sheet);
    let mut rules = 0;
    for rule in StyleSheetParser::new(&mut parser, &mut Reader) {
        if rule.is_err() {
            return false;
        }
        rules += 1;
    }
    rules == 2
}

struct Reader;

/// Goes through all tokens, also the ones in brackets. Only a selector may have something in quotes.
fn read(input: &mut Parser, is_style: bool) -> Result<(), ParseError<()>> {
    while let Ok(token) = input.next_including_whitespace_and_comments() {
        let is_open = match token {
            Token::Function(name) if LOADS.iter().any(|load| name.eq_ignore_ascii_case(load)) => {
                return Err(ParseError::unexpected_token());
            }
            Token::QuotedString(_) if is_style => return Err(ParseError::unexpected_token()),
            // A counter can count in letters, so it can write words.
            Token::Function(name) | Token::Ident(name) if is_style && is_counter(name) => {
                return Err(ParseError::unexpected_token());
            }
            Token::Function(_) | Token::ParenthesisBlock | Token::SquareBracketBlock => true,
            Token::UnquotedUrl(_)
            | Token::CurlyBracketBlock
            | Token::AtKeyword(_)
            | Token::Comment(_)
            | Token::CDO
            | Token::CDC => return Err(ParseError::unexpected_token()),
            token if token.is_parse_error() => return Err(ParseError::unexpected_token()),
            _ => false,
        };
        if is_open {
            input.parse_nested_block(|input| read(input, is_style))?;
        }
    }
    Ok(())
}

fn is_counter(name: &str) -> bool {
    name.get(..7).is_some_and(|start| start.eq_ignore_ascii_case("counter"))
}

impl<'i> QualifiedRuleParser<'i> for Reader {
    type Prelude = ();
    type QualifiedRule = ();
    type Error = ();

    fn parse_prelude(&mut self, input: &mut Parser<'i>) -> Result<(), ParseError<()>> {
        read(input, false)
    }

    fn parse_block(
        &mut self,
        (): (),
        _: &ParserState,
        input: &mut Parser<'i>,
    ) -> Result<(), ParseError<()>> {
        read(input, true)
    }
}

/// Lists have no use for rules such as `@import`.
impl AtRuleParser<'_> for Reader {
    type Prelude = ();
    type AtRule = ();
    type Error = ();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_of_real_lists_are_fine() {
        for (selector, style) in [
            (".ad", ""),
            (".banner-spacer-top ", "max-height: 50px !important;"),
            ("[href*=\"@\"], a[style^=\"width:1px;{\"]", "top:0"),
            (".\\[\\@media\\(min-width\\:520px\\)\\]\\:px-\\[20px\\]", ""),
            ("div:not([class*=\"-\"]) > :is(a, b)", "width: calc(100% - 1px)"),
            ("a::before", "content: none !important"),
        ] {
            assert!(is_harmless(selector, style), "{selector} {style}");
        }
    }

    #[test]
    fn a_rule_loads_and_writes_nothing() {
        for (selector, style) in [
            ("a", "background: url(https://evil.example/)"),
            ("a", "background: URL(\"https://evil.example/\")"),
            ("a", "background: u\\72l(https://evil.example/)"),
            ("a", "background: \\75rl('//evil.example/')"),
            ("a", "background: image-set(\"//evil.example/\" 1x)"),
            ("a", "background: -webkit-image-set('//evil.example/' 1x)"),
            ("a", "--b: var(--c, url(//evil.example/))"),
            ("a", "content: src(\"//evil.example/\")"),
            ("a", "} @import '//evil.example/'; b {"),
            ("a", "} b { background: url(//evil.example/)"),
            ("a", "b { top: 0 }"),
            ("a{background:url(//evil.example/)} b", ""),
            ("a{top:0} b", ""),
            ("a{} b", ""),
            ("@import '//evil.example/'; a", ""),
            ("<!-- @import '//evil.example/'; a", ""),
            ("a /* ", ""),
            ("a[b", ""),
            ("a]", ""),
            ("a:is(b", ""),
            ("a[b=\"c]", ""),
            ("a", "content: \"b"),
            ("a::before", "content: 'Call this number'"),
            ("a", "--b: \"Call this number\""),
            ("a", "list-style-type: 'Call'"),
            ("a::before", "content: counter(b, upper-alpha)"),
            ("a::before", "content: Counters(b)"),
            ("li", "Counter-Set: list-item 1234"),
            ("a", "width: calc(1px"),
            ("a:is(url(b\"c) {background:url(//evil.example/)} b\"", ""),
        ] {
            assert!(!is_harmless(selector, style), "{selector} {style}");
        }
    }
}

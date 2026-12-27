//! Starts the real browser through the program for terminals.

use std::path::Path;
use std::process::{Command, Stdio};

#[test]
fn a_terminal_gets_what_the_browser_says_and_how_it_ended() {
    let console = Path::new(env!("CARGO_BIN_EXE_hedgewren-console"));
    if !console.with_file_name(format!("hedgewren{}", std::env::consts::EXE_SUFFIX)).exists() {
        println!("not tested, because only a part of the workspace is built");
        return;
    }
    for (words, code, output, errors) in [
        (&["do", "--help"][..], 0, "read <address>", ""),
        (&["do", "read"][..], 2, "", "An address is missing."),
        (&["do", "shot", "a", "--out", "käuzchen nest.bmp"][..], 2, "", "has to end with .webp"),
        (&["--agent", "x"][..], 1, "", "takes nothing else"),
        // An AI program could start this one too.
        (&["--agent"][..], 0, "", ""),
    ] {
        let mut command = Command::new(console);
        let result = command.args(words).stdin(Stdio::null()).output().unwrap();
        let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
        let (said, wrong) = (text(&result.stdout), text(&result.stderr));
        assert_eq!(result.status.code(), Some(code), "{words:?}: {said}{wrong}");
        assert_eq!((said.is_empty(), wrong.is_empty()), (output.is_empty(), errors.is_empty()));
        assert!(said.contains(output) && wrong.contains(errors), "{words:?}: {said}{wrong}");
    }
}

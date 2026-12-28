//! Runs a hostile program in place of a page process and checks what it can still do.

#[cfg(windows)]
fn main() {
    use hedgewren_sandbox::{ATTACKS, MachineCode, break_in, hacked_page_token, play_hacked_page};

    if let Some(token) = hacked_page_token(std::env::args()) {
        play_hacked_page(token);
    }
    // The JIT gets what it needs and nothing else.
    let code = ["Make new machine code", "Change its machine code"];
    for (allowed, expected) in [(MachineCode::OnlyFromFiles, &[][..]), (MachineCode::New, &code)] {
        let (mut outside, mut inside) = (Vec::new(), Vec::new());
        break_in(allowed, |attempt| {
            let place = if attempt.is_locked_in { "in the container" } else { "without it" };
            println!("{place}, {allowed:?}: {}: {}", ATTACKS[attempt.attack], attempt.worked);
            let list = if attempt.is_locked_in { &mut inside } else { &mut outside };
            if attempt.worked {
                list.push(ATTACKS[attempt.attack]);
            }
        })
        .unwrap();
        // Without the container everything has to work. Otherwise this test would prove nothing.
        assert_eq!(outside, ATTACKS);
        assert_eq!(inside, expected, "{allowed:?}");
    }
    println!("ok: a hostile page process gets nowhere");
}

/// Linux has no container.
#[cfg(not(windows))]
fn main() {}

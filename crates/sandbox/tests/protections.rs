//! Checks which protections of Windows and the processor are on, seen from the inside.
#![cfg(windows)]

use std::env;

use hedgewren_sandbox::{MachineCode, PageProcess, enter_browser};
use ipc_channel::ipc::{IpcOneShotServer, IpcSender};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessMitigationPolicy, PROCESS_MITIGATION_POLICY,
    ProcessControlFlowGuardPolicy, ProcessDynamicCodePolicy, ProcessExtensionPointDisablePolicy,
    ProcessImageLoadPolicy, ProcessSideChannelIsolationPolicy, ProcessSystemCallDisablePolicy,
    ProcessUserShadowStackPolicy,
};

/// All of these structures are one number. This is their first bit.
const IS_ON: u32 = 1;
const IS_STRICT: u32 = 1 << 4;

/// What Windows says about a protection of this process, or nothing if it doesn't know it.
fn flags(policy: PROCESS_MITIGATION_POLICY) -> Option<u32> {
    let mut flags = 0_u32;
    // SAFETY: the pointer and the size describe `flags`.
    let ok = unsafe {
        let place = (&raw mut flags).cast();
        GetProcessMitigationPolicy(GetCurrentProcess(), policy, place, size_of_val(&flags))
    };
    (ok != 0).then_some(flags)
}

/// Guarded jumps, new machine code, shadow stacks, guesses of the processor, and system calls.
type Protections = [Option<u32>; 5];

fn protections() -> Protections {
    [
        flags(ProcessControlFlowGuardPolicy),
        flags(ProcessDynamicCodePolicy),
        flags(ProcessUserShadowStackPolicy),
        flags(ProcessSideChannelIsolationPolicy),
        flags(ProcessSystemCallDisablePolicy),
    ]
}

fn in_a_page(code: MachineCode) -> Protections {
    let (server, token) = IpcOneShotServer::<Protections>::new().unwrap();
    let test = "pages_have_all_protections";
    let page = PageProcess::start(&["--exact", test, "--nocapture", &token], &token, code).unwrap();
    let (_, found) = server.accept().unwrap();
    assert_eq!(page.wait().unwrap(), 0);
    println!("{code:?}: {found:x?}");
    found
}

#[test]
fn pages_have_all_protections() {
    if env::var("HEDGEWREN_DESK").is_ok() {
        hedgewren_sandbox::enter_page_process(|| {
            let report = IpcSender::connect(env::args().next_back().unwrap()).unwrap();
            report.send(protections()).unwrap();
        });
    }
    let is_on = |flags: Option<u32>| flags.is_some_and(|flags| flags & IS_ON != 0);
    let [jumps, new_code, shadow, guesses, calls] = in_a_page(MachineCode::OnlyFromFiles);
    assert!(is_on(jumps) && is_on(new_code) && is_on(guesses) && is_on(calls));
    // Only newer processors have shadow stacks. If this one does, no part of the process may do
    // without them.
    println!("shadow stacks: {}", is_on(shadow));
    assert!(!is_on(shadow) || shadow.is_some_and(|flags| flags & IS_STRICT != 0));

    let [jumps, new_code, shadow, guesses, calls] = in_a_page(MachineCode::New);
    assert!(is_on(jumps) && is_on(guesses) && is_on(calls));
    assert!(!is_on(new_code) && !is_on(shadow), "the JIT needs both");
}

#[test]
fn the_browser_closes_its_doors() {
    enter_browser();
    assert_eq!(flags(ProcessExtensionPointDisablePolicy), Some(1));
    assert_eq!(flags(ProcessImageLoadPolicy), Some(0b111));
}

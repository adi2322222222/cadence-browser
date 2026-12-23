use std::ffi::c_void;
use std::io::Error;
use std::mem::{offset_of, size_of};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_SUCCESS, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LUID,
};
use windows_sys::Win32::Security::{
    AdjustTokenPrivileges, GetTokenInformation, LUID_AND_ATTRIBUTES, LookupPrivilegeValueW,
    SE_CHANGE_NOTIFY_NAME, SE_PRIVILEGE_REMOVED, TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES,
    TOKEN_QUERY, TokenPrivileges,
};
use windows_sys::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOBOBJECT_BASIC_LIMIT_INFORMATION, JobObjectBasicLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, INFINITE, OpenProcess, OpenProcessToken, PROCESS_MITIGATION_POLICY,
    PROCESS_SYNCHRONIZE, ProcessChildProcessPolicy, ProcessDynamicCodePolicy,
    ProcessExtensionPointDisablePolicy, ProcessFontDisablePolicy, ProcessImageLoadPolicy,
    ProcessSignaturePolicy, ProcessStrictHandleCheckPolicy, SetProcessMitigationPolicy,
    TerminateProcess, WaitForSingleObject,
};

use crate::Lock;

pub fn lock_down_page_process() -> Vec<Lock> {
    vec![
        Lock { name: "ends with the browser", result: end_with_browser() },
        Lock { name: "no new programs (job object)", result: forbid_new_processes() },
        Lock { name: "no Windows privileges", result: drop_privileges() },
        // The bit values below come from the PROCESS_MITIGATION_*_POLICY structures.
        mitigation("no new programs (policy)", ProcessChildProcessPolicy, 0b1),
        // Needs the JIT to be off. See `cadence_engine::settings`.
        mitigation("no new machine code", ProcessDynamicCodePolicy, 0b1),
        mitigation("no third-party input hooks", ProcessExtensionPointDisablePolicy, 0b1),
        // Refuse DLLs from network shares or low-trust folders, and look in System32 first.
        mitigation("no DLLs from unsafe places", ProcessImageLoadPolicy, 0b111),
        mitigation("only DLLs signed by Microsoft", ProcessSignaturePolicy, 0b1),
        mitigation("no untrusted fonts in the Windows kernel", ProcessFontDisablePolicy, 0b1),
        // Crash on the first use of a wrong handle instead of ignoring it.
        mitigation("strict handle checks", ProcessStrictHandleCheckPolicy, 0b11),
    ]
}

fn mitigation(name: &'static str, policy: PROCESS_MITIGATION_POLICY, flags: u32) -> Lock {
    // SAFETY: each policy used in this file takes a structure that is exactly one u32 of
    // flags, and `flags` outlives the call.
    let ok =
        unsafe { SetProcessMitigationPolicy(policy, (&raw const flags).cast(), size_of::<u32>()) };
    Lock { name, result: check(ok) }
}

fn check(ok: i32) -> Result<(), String> {
    if ok != 0 { Ok(()) } else { Err(Error::last_os_error().to_string()) }
}

/// Closes a handle when it goes out of scope.
struct Owned(HANDLE);

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: this type is only built from a handle that a Windows call just returned
        // to us, and nothing else closes it.
        unsafe { CloseHandle(self.0) };
    }
}

/// Ends this process as soon as the browser is gone.
///
/// Without this, page processes stay when the browser is killed, with everything they know.
fn end_with_browser() -> Result<(), String> {
    // SAFETY: this call only returns a handle, which is checked below.
    let browser = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, 0, parent_process()?) };
    if browser.is_null() {
        return check(0);
    }
    // A raw handle can't move to another thread, but its number can.
    let browser = browser as usize;
    let wait = move || {
        // SAFETY: nothing ever closes `browser`, and ending our own process is always allowed.
        unsafe {
            WaitForSingleObject(browser as HANDLE, INFINITE);
            TerminateProcess(GetCurrentProcess(), 0);
        }
    };
    let thread = std::thread::Builder::new().name("wait for the browser to end".to_owned());
    thread.spawn(wait).map(drop).map_err(|error| error.to_string())
}

/// The id of the process that started this one.
fn parent_process() -> Result<u32, String> {
    // SAFETY: this takes no pointers. It returns a handle or INVALID_HANDLE_VALUE.
    let list = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
    if list == INVALID_HANDLE_VALUE {
        return Err(Error::last_os_error().to_string());
    }
    let list = Owned(list);
    let mut process =
        PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    // SAFETY: `list` is open and `process` has its size filled in, as both calls demand.
    let mut found = unsafe { Process32FirstW(list.0, &mut process) };
    while found != 0 {
        if process.th32ProcessID == std::process::id() {
            return Ok(process.th32ParentProcessID);
        }
        // SAFETY: as above.
        found = unsafe { Process32NextW(list.0, &mut process) };
    }
    Err("Windows doesn't list this process".to_owned())
}

/// Puts this process in a job that has room for one process only: this one.
fn forbid_new_processes() -> Result<(), String> {
    // SAFETY: both arguments may be null, which asks for an unnamed job with default access.
    let job = unsafe { CreateJobObjectW(null(), null()) };
    if job.is_null() {
        return check(0);
    }
    let job = Owned(job);
    let limits = JOBOBJECT_BASIC_LIMIT_INFORMATION {
        LimitFlags: JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
        ActiveProcessLimit: 1,
        ..Default::default()
    };
    // SAFETY: the pointer and the size describe `limits`, which matches the class we name.
    check(unsafe {
        SetInformationJobObject(
            job.0,
            JobObjectBasicLimitInformation,
            (&raw const limits).cast(),
            size_of::<JOBOBJECT_BASIC_LIMIT_INFORMATION>() as u32,
        )
    })?;
    // SAFETY: `job` is open, and the current-process handle is always valid. The job stays
    // alive after we close our handle because it has a process in it.
    check(unsafe { AssignProcessToJobObject(job.0, GetCurrentProcess()) })
}

/// Removes every privilege except the one that lets a process walk through folders.
fn drop_privileges() -> Result<(), String> {
    let mut token = null_mut();
    // SAFETY: `token` is a valid place for the handle.
    check(unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_ADJUST_PRIVILEGES, &mut token)
    })?;
    let token = Owned(token);

    let mut keep = LUID::default();
    // SAFETY: the name is a constant, zero-terminated string and `keep` is a valid output.
    check(unsafe { LookupPrivilegeValueW(null(), SE_CHANGE_NOTIFY_NAME, &mut keep) })?;

    let mut needed = 0;
    // SAFETY: a null buffer of size zero asks only for the size, written to `needed`.
    unsafe { GetTokenInformation(token.0, TokenPrivileges, null_mut(), 0, &mut needed) };
    // A u32 buffer has the 4-byte alignment that TOKEN_PRIVILEGES needs.
    let mut buffer = vec![0u32; (needed as usize).div_ceil(4)];
    // SAFETY: `buffer` is at least `needed` bytes long.
    check(unsafe {
        GetTokenInformation(
            token.0,
            TokenPrivileges,
            buffer.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    })?;

    let count = buffer.first().copied().unwrap_or(0) as usize;
    // SAFETY: Windows filled `buffer` with a TOKEN_PRIVILEGES that has `count` entries, and
    // nothing else refers to the buffer while this slice is alive.
    let privileges = unsafe {
        let first = buffer.as_mut_ptr().byte_add(offset_of!(TOKEN_PRIVILEGES, Privileges));
        std::slice::from_raw_parts_mut(first.cast::<LUID_AND_ATTRIBUTES>(), count)
    };
    for privilege in privileges {
        let is_kept =
            privilege.Luid.LowPart == keep.LowPart && privilege.Luid.HighPart == keep.HighPart;
        if !is_kept {
            privilege.Attributes = SE_PRIVILEGE_REMOVED;
        }
    }
    // SAFETY: `buffer` still holds a valid TOKEN_PRIVILEGES, and we ask for no old state.
    check(unsafe {
        AdjustTokenPrivileges(
            token.0,
            0,
            buffer.as_ptr().cast::<c_void>().cast::<TOKEN_PRIVILEGES>(),
            0,
            null_mut(),
            null_mut(),
        )
    })?;
    // This call can report success after changing only some of the privileges.
    // SAFETY: reading the last error has no preconditions.
    match unsafe { GetLastError() } {
        ERROR_SUCCESS => Ok(()),
        code => Err(Error::from_raw_os_error(code as i32).to_string()),
    }
}

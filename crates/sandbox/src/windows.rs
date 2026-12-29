//! Starts page processes inside a container that Windows closes off.

use std::ffi::{OsStr, OsString, c_void};
use std::io::{self, Error};
use std::marker::PhantomData;
use std::mem::size_of;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::time::Duration;
use std::{env, process, thread};

use crate::{Heap, Usage, cannot_start, work_and_end};
use ipc_channel::platform::cloakroom;
use windows_sys::Win32::Foundation::{
    FILETIME, HANDLE, HANDLE_FLAG_INHERIT, STILL_ACTIVE, SetHandleInformation, WAIT_FAILED,
    WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile,
};
use windows_sys::Win32::Security::{
    DuplicateTokenEx, FreeSid, PSID, RevertToSelf, SECURITY_CAPABILITIES, SecurityImpersonation,
    TOKEN_IMPERSONATE, TokenImpersonation,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_LIMIT_INFORMATION,
    JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOBOBJECTINFOCLASS,
    JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation, SetInformationJobObject,
    TerminateJobObject,
};
use windows_sys::Win32::System::LibraryLoader::{
    GetModuleHandleA, GetProcAddress, SetDllDirectoryW,
};
use windows_sys::Win32::System::Memory::{
    GetProcessHeap, HEAP_SUMMARY, HeapCompact, HeapOptimizeResources, HeapSetInformation,
    HeapSummary,
};
use windows_sys::Win32::System::Power::{
    ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows_sys::Win32::System::ProcessStatus::{
    K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    PROCESS_MEMORY_COUNTERS_EX2,
};
use windows_sys::Win32::System::SystemServices::{
    HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION, HEAP_OPTIMIZE_RESOURCES_INFORMATION,
};
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, CreateProcessW,
    CreateWaitableTimerExW, DETACHED_PROCESS, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, ExitThread, GetCurrentProcess, GetCurrentThread,
    GetExitCodeProcess, GetProcessMitigationPolicy, GetProcessTimes, INFINITE,
    InitializeProcThreadAttributeList, OpenProcess,
    PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, ProcessExtensionPointDisablePolicy, ProcessImageLoadPolicy,
    ProcessSystemCallDisablePolicy, QueryFullProcessImageNameW, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, SetProcessMitigationPolicy, SetThreadToken, SetWaitableTimer, TIMER_ALL_ACCESS,
    UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows_sys::Win32::System::WindowsProgramming::{
    PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT, PROCESS_CREATION_CHILD_PROCESS_RESTRICTED,
};

/// Tells a page process which of its handles is the desk.
pub const DESK: &str = "HEDGEWREN_DESK";

/// Tells a page process which of its handles lets it read the switches of Windows. See [`read_switches`].
const SWITCHES: &str = "HEDGEWREN_SWITCHES";

/// The only variables that a page process gets to see. The others tell a lot about the person.
///
/// Windows insists on `LOCALAPPDATA` and changes it to the folder of the container, which is gone
/// by the time the process runs. The name of the person is part of it.
///
/// A hidden window sets `TZ`, so that its pages don't know the time zone.
const VARIABLES: [&str; 6] = [
    "SystemRoot",
    "LOCALAPPDATA",
    "RUST_LOG",
    "RUST_BACKTRACE",
    "HEDGEWREN_REPORT_PROCESSES",
    "TZ",
];

/// Windows' protections against programs that get taken over. The names are those of the
/// `PROCESS_CREATION_MITIGATION_POLICY_*` constants in `winbase.h`.
const MITIGATIONS: u64 = always_on(8) // FORCE_RELOCATE_IMAGES
    | always_on(12) // HEAP_TERMINATE
    | always_on(16) // BOTTOM_UP_ASLR
    | always_on(20) // HIGH_ENTROPY_ASLR
    | always_on(24) // STRICT_HANDLE_CHECKS
    | always_on(32) // EXTENSION_POINT_DISABLE: no hooks from other programs
    | always_on(44) // BLOCK_NON_MICROSOFT_BINARIES
    | always_on(48) // FONT_DISABLE: no untrusted fonts in the Windows kernel
    | always_on(52) // IMAGE_LOAD_NO_REMOTE
    | always_on(56) // IMAGE_LOAD_NO_LOW_LABEL
    | always_on(60); // IMAGE_LOAD_PREFER_SYSTEM32

/// PROHIBIT_DYNAMIC_CODE
const NO_NEW_MACHINE_CODE: u64 = always_on(36);

/// More of them, for the second number that Windows takes. The names are those of the
/// `PROCESS_CREATION_MITIGATION_POLICY2_*` constants.
const MORE_MITIGATIONS: u64 = always_on(12) // MODULE_TAMPERING_PROTECTION
    | always_on(16); // RESTRICT_INDIRECT_BRANCH_PREDICTION: other programs can't steer its guesses

/// CET_USER_SHADOW_STACKS_STRICT_MODE: the processor keeps a second list of where each function has to
/// return to. Attackers like to change the first one. The JIT can't work with this.
const SHADOW_STACKS: u64 = 3 << 28;

/// FSCTL_SYSTEM_CALL_DISABLE: a large part of the Windows kernel for file systems.
const NO_FILE_SYSTEM_CALLS: u64 = always_on(56);

/// What to ask for in the second number, the best one first. Windows refuses the whole number if it is
/// too old for a part of it.
const LEVELS: [u64; 4] = [
    MORE_MITIGATIONS | SHADOW_STACKS | NO_FILE_SYSTEM_CALLS,
    MORE_MITIGATIONS | SHADOW_STACKS,
    MORE_MITIGATIONS,
    0,
];

const fn always_on(position: u32) -> u64 {
    1 << position
}

/// `DisallowWin32kSystemCalls` in `PROCESS_MITIGATION_SYSTEM_CALL_DISABLE_POLICY`.
const DISALLOW_WIN32K: u32 = 1;

/// How long a page process may take to end before we end it.
const ENDING_TIME: Duration = Duration::from_secs(5);

/// What a page process may run as a program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MachineCode {
    /// Only what comes from Windows and from our own program files. The JIT has to be off.
    OnlyFromFiles,
    /// Also what it makes itself, which the JIT needs.
    New,
}

/// A process that runs web pages. It ends when this is dropped or the browser ends.
pub struct PageProcess {
    process: OwnedHandle,
    id: u32,
    job: OwnedHandle,
}

impl PageProcess {
    /// Starts this program again with other arguments.
    ///
    /// `token` is the one for connecting to a one-shot server of `ipc-channel`.
    pub fn start(arguments: &[&str], token: &str, code: MachineCode) -> io::Result<Self> {
        let (desk, counter) = cloakroom::open_desk()?;
        let job = make_job()?;
        let (process, id) = start_with_best_level(arguments, code, &desk, &job)?;
        counter.serve(process.try_clone()?, token)?;
        Ok(Self { process, id, job })
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    /// Waits until the process ends, and ends it if that takes too long. Returns its exit code.
    pub fn wait(&self) -> io::Result<u32> {
        if !self.has_ended()? {
            self.end()?;
            // Windows only starts to end it, and until then there is no exit code.
            if !self.has_ended()? {
                return Err(io::ErrorKind::TimedOut.into());
            }
        }
        let mut code = 0;
        // SAFETY: `process` is open and `code` is a valid place for the answer.
        check(unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) })?;
        Ok(code)
    }

    /// Ends the process without asking it.
    pub fn end(&self) -> io::Result<()> {
        // SAFETY: `job` is open.
        check(unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) })
    }

    /// Waits a while for the process to end. Returns whether it did.
    fn has_ended(&self) -> io::Result<bool> {
        let time = ENDING_TIME.as_millis() as u32;
        // SAFETY: `process` is open.
        match unsafe { WaitForSingleObject(self.process.as_raw_handle(), time) } {
            WAIT_FAILED => Err(Error::last_os_error()),
            result => Ok(result != WAIT_TIMEOUT),
        }
    }
}

/// Closes the last doors of a page process and then lets it `work`. Has to run first.
///
/// `work` runs on a new thread, and the calling thread ends. Loading the program has made that one
/// a thread that uses win32k, and Windows never takes win32k away from such a thread.
pub fn enter_page_process(work: impl FnOnce() + Send + 'static) -> ! {
    // SAFETY: this stands for the calling thread, which is alive.
    let first = unsafe { BorrowedHandle::borrow_raw(GetCurrentThread()) }.try_clone_to_owned();
    thread::spawn(move || match first.and_then(|first| close_last_doors(&first)) {
        Ok(()) => work_and_end(work),
        Err(error) => cannot_start(&error),
    });
    // SAFETY: nothing on this thread's stack is used by another thread.
    unsafe { ExitThread(0) }
}

fn close_last_doors(first: &OwnedHandle) -> io::Result<()> {
    let desk = env::var(DESK).map_err(io::Error::other)?;
    let desk: usize = desk.parse().map_err(io::Error::other)?;
    // SAFETY: the browser made this handle for us alone, and this runs only once.
    cloakroom::use_desk(unsafe { OwnedHandle::from_raw_handle(desk as _) });
    read_switches()?;
    // SAFETY: `first` is open.
    if unsafe { WaitForSingleObject(first.as_raw_handle(), INFINITE) } != WAIT_OBJECT_0 {
        return Err(Error::last_os_error());
    }
    give_up_windows()
}

/// Reads the list of switches for new features, which the libraries of Windows ask for all the time.
///
/// Windows shows it to every container but the strictest kind, which is ours, and tells the others when
/// it changes. Here, each question went to the kernel, which said no. The decoder for H.264 in Windows 11
/// asks thousands of times for each picture, and took 0.2 seconds for a small one. Windows keeps the list
/// once it has it, so a single look is enough: the browser lends the process a token of a normal container
/// with the same name. This gives it back before anything of a page is there. If somebody changes a
/// switch later, this process is slow again, but not the next one.
fn read_switches() -> io::Result<()> {
    let Ok(token) = env::var(SWITCHES) else { return Ok(()) };
    let token: usize = token.parse().map_err(io::Error::other)?;
    // SAFETY: the browser made this handle for us alone, and this runs only once.
    let token = unsafe { OwnedHandle::from_raw_handle(token as _) };
    // SAFETY: null stands for this thread, and `token` is open.
    if unsafe { SetThreadToken(null(), raw(&token)) } == 0 {
        // Everything works without the list, only slower.
        return Ok(());
    }
    ask_for_a_switch();
    // A page must never run with this token, so an error here ends the process.
    // SAFETY: this has no conditions.
    check(unsafe { RevertToSelf() })
}

/// Any question makes Windows read the whole list, and any subscription starts the only connection over
/// which it hears of changes.
fn ask_for_a_switch() {
    /// `RtlQueryFeatureConfiguration`: the number of the switch, which of the lists, and places for the age
    /// of the list and for the answer, which has twelve bytes.
    type Ask = unsafe extern "system" fn(u32, i32, *mut u64, *mut [u32; 8]) -> i32;
    /// `RtlRegisterFeatureConfigurationChangeNotification`: what to call after a change and with what, the
    /// age of the list that we know, and a place for the subscription.
    type Subscribe = unsafe extern "system" fn(
        unsafe extern "system" fn(*mut c_void),
        *mut c_void,
        *const u64,
        *mut *mut c_void,
    ) -> i32;
    unsafe extern "system" fn ignore(_: *mut c_void) {}

    // SAFETY: all names end with a zero, and `ntdll.dll` is always there.
    let (ask, subscribe) = unsafe {
        let library = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        let subscribe = c"RtlRegisterFeatureConfigurationChangeNotification";
        (
            GetProcAddress(library, c"RtlQueryFeatureConfiguration".as_ptr().cast()),
            GetProcAddress(library, subscribe.as_ptr().cast()),
        )
    };
    // Versions before 2019 have neither the functions nor the switches.
    let (Some(ask), Some(subscribe)) = (ask, subscribe) else { return };
    // SAFETY: this is the type of the function.
    let ask: Ask = unsafe { std::mem::transmute(ask) };
    // SAFETY: as above.
    let subscribe: Subscribe = unsafe { std::mem::transmute(subscribe) };
    let (mut age, mut answer, mut subscription) = (0, [0; 8], null_mut());
    // SAFETY: all places are large enough. No switch has the number 1, and that is an answer too. `ignore`
    // is there for as long as the program, and so is the subscription.
    unsafe {
        ask(1, 0, &mut age, &mut answer);
        subscribe(ignore, null_mut(), &age, &mut subscription);
    }
}

/// Closes off win32k, the part of the Windows kernel for windows and drawing. Attackers like it,
/// and a page process has no window.
///
/// This can't be part of `MITIGATIONS`, because then the libraries that belong to win32k fail to
/// load and the process doesn't start. Windows refuses it on a thread that has used win32k.
fn give_up_windows() -> io::Result<()> {
    // The structure for this policy, PROCESS_MITIGATION_SYSTEM_CALL_DISABLE_POLICY, is one number.
    let mut flags = 0_u32;
    // Windows 11 24H2 closes some other system calls in such a container from the start. Asking for
    // win32k alone would mean to open those again, and Windows refuses that.
    // SAFETY: the pointer and the size describe `flags`.
    check(unsafe {
        GetProcessMitigationPolicy(
            GetCurrentProcess(),
            ProcessSystemCallDisablePolicy,
            (&raw mut flags).cast(),
            size_of_val(&flags),
        )
    })?;
    flags |= DISALLOW_WIN32K;
    // SAFETY: as above.
    check(unsafe {
        SetProcessMitigationPolicy(
            ProcessSystemCallDisablePolicy,
            (&raw const flags).cast(),
            size_of_val(&flags),
        )
    })
}

/// Closes the doors of the browser itself that it doesn't need. Has to run first.
///
/// Much less is possible here than for pages, because Windows and the graphics driver bring their own
/// libraries into the browser.
pub fn enter_browser() {
    /// `DisableExtensionPoints`: other programs can't put old kinds of hooks into the browser.
    const NO_HOOKS: u32 = 1;
    /// `NoRemoteImages`, `NoLowMandatoryLabelImages` and `PreferSystem32Images`: no libraries from other
    /// computers or from closed off programs, and the one from Windows if there are two.
    const ONLY_GOOD_LIBRARIES: u32 = 0b111;
    let policies = [
        (ProcessExtensionPointDisablePolicy, NO_HOOKS),
        (ProcessImageLoadPolicy, ONLY_GOOD_LIBRARIES),
    ];
    for (policy, flags) in policies {
        // The browser also works without these, so an error is no reason to stop.
        // SAFETY: the structures for both policies are one number, and the size is the one of `flags`.
        unsafe {
            SetProcessMitigationPolicy(policy, (&raw const flags).cast(), size_of_val(&flags))
        };
    }
    // Someone who opens a file starts the browser in the folder of that file. A library that lies
    // there must not get in.
    // SAFETY: the string ends with a zero.
    unsafe { SetDllDirectoryW([0].as_ptr()) };
}

fn check(ok: i32) -> io::Result<()> {
    if ok != 0 { Ok(()) } else { Err(Error::last_os_error()) }
}

/// A job has a list of things its processes can't do. This one also ends its process as soon as
/// nobody has the job open any more, so when the browser ends for whatever reason.
fn make_job() -> io::Result<OwnedHandle> {
    // SAFETY: both arguments may be null, which asks for an unnamed job with default access.
    let job = unsafe { CreateJobObjectW(null(), null()) };
    if job.is_null() {
        return Err(Error::last_os_error());
    }
    // SAFETY: Windows just gave us this handle.
    let job = unsafe { OwnedHandle::from_raw_handle(job) };
    let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
        BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
            LimitFlags: JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
            ActiveProcessLimit: 1,
            ..Default::default()
        },
        ..Default::default()
    };
    set_limits(&job, JobObjectExtendedLimitInformation, &limits)?;
    // No clipboard, no windows of other programs, no logging off and so on. These are all limits that
    // every Windows 10 knows. It refuses the newest one, which is about typing in other languages.
    let limits = JOBOBJECT_BASIC_UI_RESTRICTIONS { UIRestrictionsClass: 0xff };
    set_limits(&job, JobObjectBasicUIRestrictions, &limits)?;
    Ok(job)
}

/// `limits` has to be the structure that belongs to `class`.
fn set_limits<T>(job: &OwnedHandle, class: JOBOBJECTINFOCLASS, limits: &T) -> io::Result<()> {
    let limits: *const T = limits;
    // SAFETY: the pointer and the size describe `limits`.
    check(unsafe {
        SetInformationJobObject(job.as_raw_handle(), class, limits.cast(), size_of::<T>() as u32)
    })
}

/// Where this program is now. An update moves it away while an agent uses it, and its pages have to
/// be of the same version. `current_exe` still says where it was at the start.
fn this_program() -> io::Result<PathBuf> {
    let mut path = [0; 1024];
    let mut length = path.len() as u32;
    // SAFETY: `length` is the size of `path`, and Windows changes it to what it has written.
    check(unsafe {
        QueryFullProcessImageNameW(
            GetCurrentProcess(),
            PROCESS_NAME_WIN32,
            path.as_mut_ptr(),
            &mut length,
        )
    })?;
    Ok(OsString::from_wide(&path[..length as usize]).into())
}

/// Starts the process with the first of `LEVELS` that this Windows knows.
fn start_with_best_level(
    arguments: &[&str],
    code: MachineCode,
    desk: &OwnedHandle,
    job: &OwnedHandle,
) -> io::Result<(OwnedHandle, u32)> {
    static BEST: AtomicUsize = AtomicUsize::new(0);
    let mut level = BEST.load(Ordering::Relaxed);
    loop {
        let more = LEVELS[level];
        match start(arguments, code, more, desk, job, &Container::new()?) {
            Ok(started) => {
                BEST.store(level, Ordering::Relaxed);
                return Ok(started);
            }
            Err(error) if level + 1 == LEVELS.len() => return Err(error),
            Err(_) => level += 1,
        }
    }
}

fn start(
    arguments: &[&str],
    code: MachineCode,
    more: u64,
    desk: &OwnedHandle,
    job: &OwnedHandle,
    container: &Container,
) -> io::Result<(OwnedHandle, u32)> {
    let program = this_program()?;
    let mut command = format!("\"{}\"", program.display());
    for argument in arguments {
        assert!(!argument.contains(['"', '\\']), "{argument} would need more than quotes");
        command.push_str(&format!(" \"{argument}\""));
    }

    let output = inheritable(std::io::stdout().as_handle());
    let errors = inheritable(std::io::stderr().as_handle());
    let desk = inheritable(desk.as_handle()).ok_or_else(Error::last_os_error)?;
    let switches = container.token_for_switches();
    let switches = switches.as_ref().and_then(|token| inheritable(token.as_handle()));
    let inherited: Vec<HANDLE> = [Some(&desk), switches.as_ref(), output.as_ref(), errors.as_ref()]
        .into_iter()
        .flatten()
        .map(raw)
        .collect();

    let capabilities =
        SECURITY_CAPABILITIES { AppContainerSid: container.sid, ..Default::default() };
    // Without this, the container could still use everything that is open to all containers.
    let packages = PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT;
    let children = PROCESS_CREATION_CHILD_PROCESS_RESTRICTED;
    let job = raw(job);
    let mitigations = match code {
        MachineCode::OnlyFromFiles => [MITIGATIONS | NO_NEW_MACHINE_CODE, more],
        MachineCode::New => [MITIGATIONS, more & !SHADOW_STACKS],
    };

    let mut attributes = Attributes::new(6)?;
    attributes.add(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, inherited.as_slice())?;
    attributes.add(PROC_THREAD_ATTRIBUTE_JOB_LIST, &job)?;
    attributes.add(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, &mitigations)?;
    attributes.add(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, &children)?;
    attributes.add(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &capabilities)?;
    attributes.add(PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY, &packages)?;

    let mut startup = STARTUPINFOEXW::default();
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    startup.StartupInfo.hStdOutput = output.as_ref().map_or(null_mut(), raw);
    startup.StartupInfo.hStdError = errors.as_ref().map_or(null_mut(), raw);
    startup.lpAttributeList = attributes.list();

    let mut command = wide(OsStr::new(&command));
    let environment = environment(raw(&desk), switches.as_ref().map(raw));
    // A folder that a page process is allowed to look into.
    let folder = env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    let mut started = PROCESS_INFORMATION::default();
    // SAFETY: the strings end with a zero, and the environment with two. `startup` is of the kind
    // that EXTENDED_STARTUPINFO_PRESENT announces. Everything it points to is alive until the end
    // of this function.
    check(unsafe {
        CreateProcessW(
            wide(program.as_os_str()).as_ptr(),
            command.as_mut_ptr(),
            null(),
            null(),
            1,
            // The container has no access to the console of the browser.
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | DETACHED_PROCESS,
            environment.as_ptr().cast(),
            wide(&folder).as_ptr(),
            &startup.StartupInfo,
            &mut started,
        )
    })?;
    // SAFETY: Windows just gave us these two handles.
    unsafe {
        drop(OwnedHandle::from_raw_handle(started.hThread));
        Ok((OwnedHandle::from_raw_handle(started.hProcess), started.dwProcessId))
    }
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    handle.as_raw_handle()
}

/// A copy that a new process can get. There is none if the browser has no such handle.
fn inheritable(handle: BorrowedHandle) -> Option<OwnedHandle> {
    if handle.as_raw_handle().is_null() {
        return None;
    }
    let copy = handle.try_clone_to_owned().ok()?;
    // SAFETY: `copy` is open.
    let ok = unsafe {
        SetHandleInformation(copy.as_raw_handle(), HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT)
    };
    check(ok).ok().map(|()| copy)
}

fn environment(desk: HANDLE, switches: Option<HANDLE>) -> Vec<u16> {
    let known = VARIABLES.iter().filter_map(|name| Some((*name, env::var(name).ok()?)));
    let handles = [Some((DESK, desk)), switches.map(|token| (SWITCHES, token))];
    let handles = handles.into_iter().flatten();
    let handles = handles.map(|(name, handle)| (name, (handle as usize).to_string()));
    let mut variables: Vec<_> = known.chain(handles).collect();
    // Windows asks for this order.
    variables.sort_by_key(|(name, _)| name.to_ascii_uppercase());
    let mut block: Vec<u16> = variables
        .into_iter()
        .flat_map(|(name, value)| wide(format!("{name}={value}").as_ref()))
        .collect();
    block.push(0);
    block
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// An app container that no other process has, so page processes can't reach each other.
///
/// Windows notes every container in the registry and gives it a folder, which its process may write
/// to. Both are only needed to start the process and go away with this.
struct Container {
    name: Vec<u16>,
    sid: PSID,
}

impl Container {
    fn new() -> io::Result<Self> {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = wide(format!("Hedgewren.Page.{}.{number}", process::id()).as_ref());
        // An earlier browser with the same process id can have left this one behind if it was killed
        // at this very point.
        delete(&name);
        let mut sid = null_mut();
        // SAFETY: the strings end with a zero, and `sid` is a valid place for the result.
        let result = unsafe {
            CreateAppContainerProfile(
                name.as_ptr(),
                name.as_ptr(),
                name.as_ptr(),
                null(),
                0,
                &mut sid,
            )
        };
        if result < 0 {
            return Err(io::Error::other(format!("a new app container: {result:#x}")));
        }
        Ok(Self { name, sid })
    }

    /// A token of this container that isn't of the strictest kind. See [`read_switches`]. `None` if this
    /// Windows can't make one.
    fn token_for_switches(&self) -> Option<OwnedHandle> {
        /// `CreateAppContainerToken` from `securityappcontainer.h`.
        type MakeToken =
            unsafe extern "system" fn(HANDLE, *const SECURITY_CAPABILITIES, *mut HANDLE) -> i32;
        // SAFETY: both names end with a zero, and `kernelbase.dll` is always there.
        let make = unsafe {
            GetProcAddress(
                GetModuleHandleA(c"kernelbase.dll".as_ptr().cast()),
                c"CreateAppContainerToken".as_ptr().cast(),
            )
        }?;
        // SAFETY: this is the type of that function.
        let make: MakeToken = unsafe { std::mem::transmute(make) };
        let capabilities =
            SECURITY_CAPABILITIES { AppContainerSid: self.sid, ..Default::default() };
        let mut token = null_mut();
        // SAFETY: null stands for the token of the browser, and the two others are good places.
        check(unsafe { make(null_mut(), &capabilities, &mut token) }).ok()?;
        // SAFETY: Windows just gave us this handle.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let mut copy = null_mut();
        // The copy is only good for a thread, and can't be changed or copied again.
        // SAFETY: `token` is open, and `copy` is a good place.
        check(unsafe {
            DuplicateTokenEx(
                raw(&token),
                TOKEN_IMPERSONATE,
                null(),
                SecurityImpersonation,
                TokenImpersonation,
                &mut copy,
            )
        })
        .ok()?;
        // SAFETY: as above.
        Some(unsafe { OwnedHandle::from_raw_handle(copy) })
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: CreateAppContainerProfile made this, and nothing else frees it.
        unsafe { FreeSid(self.sid) };
        delete(&self.name);
    }
}

fn delete(name: &[u16]) {
    // SAFETY: every name in this file ends with a zero. Windows ignores names it doesn't know.
    unsafe { DeleteAppContainerProfile(name.as_ptr()) };
}

/// A list of extra wishes for a new process.
struct Attributes(Vec<usize>);

impl Attributes {
    fn new(count: u32) -> io::Result<Self> {
        let mut size = 0;
        // SAFETY: without a list, this call only says how large the list has to be.
        unsafe { InitializeProcThreadAttributeList(null_mut(), count, 0, &mut size) };
        let mut list = vec![0_usize; size.div_ceil(size_of::<usize>())];
        // SAFETY: the list has the size that Windows asked for.
        check(unsafe {
            InitializeProcThreadAttributeList(list.as_mut_ptr().cast(), count, 0, &mut size)
        })?;
        Ok(Self(list))
    }

    /// Adds a wish. `value` has to stay alive until the process has started, because the list only points to it.
    fn add<T: ?Sized>(&mut self, attribute: u32, value: &T) -> io::Result<()> {
        let size = size_of_val(value);
        let value: *const T = value;
        let list = self.list();
        // SAFETY: the list has room for every attribute, and `value` has the given size.
        check(unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                attribute as usize,
                value.cast::<c_void>(),
                size,
                null_mut(),
                null(),
            )
        })
        .map_err(|error| io::Error::other(format!("attribute {attribute:#x}: {error}")))
    }

    fn list(&mut self) -> *mut c_void {
        self.0.as_mut_ptr().cast()
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        // SAFETY: `new` prepared the list.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

/// Sleeps with sub-millisecond resolution on Windows so 60 FPS pacing doesn't round up to
/// two 15.625 ms OS timer ticks (~32 FPS).
pub struct PreciseTimer(Option<OwnedHandle>);

impl PreciseTimer {
    pub fn new() -> Self {
        // SAFETY: null pointers ask for an unnamed timer with default security attributes.
        let handle = unsafe {
            CreateWaitableTimerExW(
                null(),
                null(),
                CREATE_WAITABLE_TIMER_HIGH_RESOLUTION,
                TIMER_ALL_ACCESS,
            )
        };
        let handle = if handle.is_null() {
            None
        } else {
            // SAFETY: `handle` is a newly created waitable timer owned exclusively by this struct.
            Some(unsafe { OwnedHandle::from_raw_handle(handle) })
        };
        Self(handle)
    }

    pub fn sleep(&self, duration: Duration) {
        if duration.is_zero() {
            return;
        }
        let Some(handle) = &self.0 else {
            thread::sleep(duration);
            return;
        };
        // Windows relative waitable timer intervals are negative multiples of 100 nanoseconds.
        let ticks = (duration.as_nanos() / 100).clamp(1, i64::MAX as u128) as i64;
        let due = -ticks;
        // SAFETY: `handle` is a valid waitable timer and `due` is a valid stack pointer for the call.
        let ok = unsafe { SetWaitableTimer(handle.as_raw_handle(), &due, 0, None, null(), 0) };
        if ok != 0 {
            // SAFETY: `handle` is a valid waitable timer handle.
            unsafe { WaitForSingleObject(handle.as_raw_handle(), INFINITE) };
        } else {
            thread::sleep(duration);
        }
    }
}

impl Default for PreciseTimer {
    fn default() -> Self {
        Self::new()
    }
}

/// Keeps this computer from going to sleep by itself, until this is dropped. The screen can still turn
/// off. Windows counts this for each thread, so it has to stay on the one that made it.
pub struct Awake(PhantomData<*const ()>);

impl Awake {
    pub fn stay() -> Self {
        // SAFETY: this only tells Windows what the thread needs.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        Self(PhantomData)
    }
}

impl Drop for Awake {
    fn drop(&mut self) {
        // SAFETY: as above. The thread needs nothing any more.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }
}

/// How much memory this process has for itself, in bytes. This takes some microseconds.
pub fn own_memory() -> u64 {
    let mut sizes = PROCESS_MEMORY_COUNTERS_EX::default();
    let size = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
    let place = (&raw mut sizes).cast::<PROCESS_MEMORY_COUNTERS>();
    // SAFETY: `sizes` is as large as this says, and Windows writes no more than that.
    let known = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), place, size) } != 0;
    if known { sizes.PrivateUsage as u64 } else { 0 }
}

/// Gives back to Windows what the heap of this process has free. This takes a few milliseconds.
pub fn tidy_heap() {
    let how = HEAP_OPTIMIZE_RESOURCES_INFORMATION {
        Version: HEAP_OPTIMIZE_RESOURCES_CURRENT_VERSION,
        Flags: 0,
    };
    // SAFETY: `how` is what Windows wants to know for this order, and it reads it at once. The heap
    // of the process is there as long as the process is.
    unsafe {
        // Only Windows 8.1 and newer know this. Without it, the memory just stays.
        HeapSetInformation(
            null_mut(),
            HeapOptimizeResources,
            (&raw const how).cast(),
            size_of_val(&how),
        );
        HeapCompact(GetProcessHeap(), 0);
    }
}

pub fn usage(process: u32) -> Option<Usage> {
    // SAFETY: this takes only numbers.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, process) };
    if process.is_null() {
        return None;
    }
    // SAFETY: Windows just gave us this handle.
    let process = unsafe { OwnedHandle::from_raw_handle(process) };
    let mut code = 0;
    // SAFETY: `process` is open, and `code` is a valid place for the result.
    check(unsafe { GetExitCodeProcess(raw(&process), &mut code) }).ok()?;
    // A program that ended stays known for as long as anyone has it open.
    if code != STILL_ACTIVE as u32 {
        return None;
    }
    Some(Usage { memory: memory(&process)?, work: work(&process)? })
}

/// The number in the column "Memory" of the Task Manager.
fn memory(process: &OwnedHandle) -> Option<u64> {
    // Versions of Windows from before 2023 don't know that number. Some refuse the question, others
    // leave a zero there. What they do know also counts what lies in the page file.
    let mut sizes = PROCESS_MEMORY_COUNTERS_EX2::default();
    if ask_memory(process, &mut sizes) {
        let known = [sizes.PrivateWorkingSetSize, sizes.PrivateUsage];
        return known.into_iter().find(|size| *size > 0).map(|size| size as u64);
    }
    let mut sizes = PROCESS_MEMORY_COUNTERS_EX::default();
    ask_memory(process, &mut sizes).then_some(sizes.PrivateUsage as u64)
}

/// `sizes` has to be one of the structures that Windows fills here.
fn ask_memory<T>(process: &OwnedHandle, sizes: &mut T) -> bool {
    let size = size_of::<T>() as u32;
    let sizes: *mut T = sizes;
    // SAFETY: `sizes` is as large as this says, and Windows writes no more than that.
    unsafe { K32GetProcessMemoryInfo(raw(process), sizes.cast(), size) != 0 }
}

fn work(process: &OwnedHandle) -> Option<Duration> {
    let [mut start, mut end, mut system, mut own] = [FILETIME::default(); 4];
    // SAFETY: all four are valid places for the results.
    check(unsafe { GetProcessTimes(raw(process), &mut start, &mut end, &mut system, &mut own) })
        .ok()?;
    let steps =
        |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    // Windows counts in steps of 100 nanoseconds.
    Some(Duration::from_nanos((steps(system) + steps(own)) * 100))
}

pub fn heap() -> Heap {
    let mut sizes = HEAP_SUMMARY { cb: size_of::<HEAP_SUMMARY>() as u32, ..Default::default() };
    // SAFETY: the first heap of a program is there until it ends, and `sizes` says how large it is.
    if unsafe { HeapSummary(GetProcessHeap(), 0, &mut sizes) } == 0 {
        return Heap::default();
    }
    let used = sizes.cbAllocated as u64;
    Heap { used, spare: (sizes.cbCommitted as u64).saturating_sub(used) }
}

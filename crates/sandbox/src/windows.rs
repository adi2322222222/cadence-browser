//! Starts page processes inside a container that Windows closes off.

use std::env;
use std::ffi::{OsStr, c_void};
use std::io::{self, Error};
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::ptr::{null, null_mut};
use std::time::Duration;

use ipc_channel::platform::cloakroom;
use windows_sys::Win32::Foundation::{
    HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_FAILED, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::{
    AllocateAndInitializeSid, FreeSid, PSID, SECURITY_APP_PACKAGE_AUTHORITY, SECURITY_CAPABILITIES,
};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_LIMIT_INFORMATION,
    JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOBOBJECTINFOCLASS,
    JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation, SetInformationJobObject,
    TerminateJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DETACHED_PROCESS, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList,
    PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows_sys::Win32::System::WindowsProgramming::{
    PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT, PROCESS_CREATION_CHILD_PROCESS_RESTRICTED,
};

/// Tells a page process which of its handles is the desk.
const DESK: &str = "CADENCE_DESK";

/// The only variables that a page process gets to see. The others tell a lot about the person,
/// such as their name.
const VARIABLES: [&str; 4] =
    ["SystemRoot", "RUST_LOG", "RUST_BACKTRACE", "CADENCE_REPORT_PROCESSES"];

/// Windows' protections against programs that get taken over. The names are those of the
/// `PROCESS_CREATION_MITIGATION_POLICY_*` constants in `winbase.h`.
const MITIGATIONS: u64 = always_on(8) // FORCE_RELOCATE_IMAGES
    | always_on(12) // HEAP_TERMINATE
    | always_on(16) // BOTTOM_UP_ASLR
    | always_on(20) // HIGH_ENTROPY_ASLR
    | always_on(24) // STRICT_HANDLE_CHECKS
    | always_on(32) // EXTENSION_POINT_DISABLE: no hooks from other programs
    | always_on(36) // PROHIBIT_DYNAMIC_CODE: needs the JIT to be off
    | always_on(44) // BLOCK_NON_MICROSOFT_BINARIES
    | always_on(48) // FONT_DISABLE: no untrusted fonts in the Windows kernel
    | always_on(52) // IMAGE_LOAD_NO_REMOTE
    | always_on(56) // IMAGE_LOAD_NO_LOW_LABEL
    | always_on(60); // IMAGE_LOAD_PREFER_SYSTEM32

const fn always_on(position: u32) -> u64 {
    1 << position
}

/// How long a page process may take to end before we end it.
const ENDING_TIME: Duration = Duration::from_secs(5);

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
    pub fn start(arguments: &[&str], token: &str) -> io::Result<Self> {
        let (desk, counter) = cloakroom::open_desk()?;
        let job = make_job()?;
        let (process, id) = start(arguments, &desk, &job)?;
        counter.serve(process.try_clone()?, token)?;
        Ok(Self { process, id, job })
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    /// Waits until the process ends, and ends it if that takes too long. Returns its exit code.
    pub fn wait(&self) -> io::Result<u32> {
        // SAFETY: `process` is open.
        match unsafe {
            WaitForSingleObject(self.process.as_raw_handle(), ENDING_TIME.as_millis() as u32)
        } {
            WAIT_FAILED => return Err(Error::last_os_error()),
            WAIT_TIMEOUT => {
                // SAFETY: `job` is open.
                check(unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) })?;
            }
            _ => {}
        }
        let mut code = 0;
        // SAFETY: `process` is open and `code` is a valid place for the answer.
        check(unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) })?;
        Ok(code)
    }
}

/// Has to run first in a page process.
pub fn enter_page_process() -> io::Result<()> {
    let desk = env::var(DESK).map_err(io::Error::other)?;
    let desk: usize = desk.parse().map_err(io::Error::other)?;
    // SAFETY: the browser made this handle for us alone, and this runs only once.
    cloakroom::use_desk(unsafe { OwnedHandle::from_raw_handle(desk as _) });
    Ok(())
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

fn start(
    arguments: &[&str],
    desk: &OwnedHandle,
    job: &OwnedHandle,
) -> io::Result<(OwnedHandle, u32)> {
    let program = env::current_exe()?;
    let mut command = format!("\"{}\"", program.display());
    for argument in arguments {
        assert!(!argument.contains(['"', '\\']), "{argument} would need more than quotes");
        command.push_str(&format!(" \"{argument}\""));
    }

    let output = inheritable(std::io::stdout().as_handle());
    let errors = inheritable(std::io::stderr().as_handle());
    let desk = inheritable(desk.as_handle()).ok_or_else(Error::last_os_error)?;
    let inherited: Vec<HANDLE> =
        [Some(&desk), output.as_ref(), errors.as_ref()].into_iter().flatten().map(raw).collect();

    let container = Container::new()?;
    let capabilities = SECURITY_CAPABILITIES { AppContainerSid: container.0, ..Default::default() };
    // Without this, the container could still use everything that is open to all containers.
    let packages = PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT;
    let children = PROCESS_CREATION_CHILD_PROCESS_RESTRICTED;
    let job = raw(job);

    let mut attributes = Attributes::new(6)?;
    attributes.add(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, inherited.as_slice())?;
    attributes.add(PROC_THREAD_ATTRIBUTE_JOB_LIST, &job)?;
    attributes.add(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, &MIT.load(std::sync::atomic::Ordering::SeqCst))?;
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
    let environment = environment(raw(&desk));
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

fn environment(desk: HANDLE) -> Vec<u16> {
    let known = VARIABLES.iter().filter_map(|name| Some((*name, env::var(name).ok()?)));
    let desk = (DESK, (desk as usize).to_string());
    let mut block: Vec<u16> = known
        .chain([desk])
        .flat_map(|(name, value)| wide(format!("{name}={value}").as_ref()))
        .collect();
    block.push(0);
    block
}

fn wide(text: &OsStr) -> Vec<u16> {
    text.encode_wide().chain([0]).collect()
}

/// The name of a container that no other process has, so page processes can't reach each other.
struct Container(PSID);

impl Container {
    fn new() -> io::Result<Self> {
        let mut name = [0_u8; 28];
        getrandom::fill(&mut name).map_err(io::Error::other)?;
        let part = |index: usize| {
            let start = index * 4;
            u32::from_le_bytes([name[start], name[start + 1], name[start + 2], name[start + 3]])
        };
        let mut sid = null_mut();
        // SAFETY: `sid` is a valid place for the result. The 2 says that this is the name of an
        // app container, which has seven more parts.
        check(unsafe {
            AllocateAndInitializeSid(
                &SECURITY_APP_PACKAGE_AUTHORITY,
                8,
                2,
                part(0),
                part(1),
                part(2),
                part(3),
                part(4),
                part(5),
                part(6),
                &mut sid,
            )
        })?;
        Ok(Self(sid))
    }
}

impl Drop for Container {
    fn drop(&mut self) {
        // SAFETY: AllocateAndInitializeSid made this, and nothing else frees it.
        unsafe { FreeSid(self.0) };
    }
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
        if SKIP.load(std::sync::atomic::Ordering::SeqCst) == attribute {
            return Ok(());
        }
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

static SKIP: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static MIT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(MITIGATIONS);
#[test]
fn diagnose() {
    use std::sync::atomic::Ordering::SeqCst;
    let try_it = |what: String| {
        let (desk, _counter) = cloakroom::open_desk().unwrap();
        let job = make_job().unwrap();
        let result = start(&["--exact", "nothing"], &desk, &job);
        let result = result.map(|(process, _)| {
            let page = PageProcess { process, id: 0, job };
            format!("{:#x}", page.wait().unwrap())
        });
        println!("DIAG {what}: {result:?}");
    };
    try_it("all".to_owned());
    for skip in [
        PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
        PROC_THREAD_ATTRIBUTE_JOB_LIST,
        PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,
        PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY,
        PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
        PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
    ] {
        SKIP.store(skip, SeqCst);
        try_it(format!("without {skip:#x}"));
    }
    SKIP.store(0, SeqCst);
    for bit in (0..64).step_by(4) {
        if MITIGATIONS & (1 << bit) != 0 {
            MIT.store(MITIGATIONS & !(1 << bit), SeqCst);
            try_it(format!("without mitigation {bit}"));
        }
    }
    SKIP.store(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, SeqCst);
    MIT.store(1 << 16, SeqCst);
    try_it("only aslr, no container".to_owned());
    SKIP.store(0, SeqCst);
    try_it("only aslr".to_owned());
}

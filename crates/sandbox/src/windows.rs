//! Starts page processes inside a container that Windows closes off.

use std::ffi::{OsStr, c_void};
use std::io::{self, Error};
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsHandle, AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::Once;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;
use std::{env, fs, process, thread};

use ipc_channel::platform::cloakroom;
use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, SetHandleInformation, WAIT_FAILED, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile,
};
use windows_sys::Win32::Security::{FreeSid, PSID, SECURITY_CAPABILITIES};
use windows_sys::Win32::System::JobObjects::{
    CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_BASIC_LIMIT_INFORMATION,
    JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOBOBJECTINFOCLASS,
    JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation, SetInformationJobObject,
    TerminateJobObject,
};
use windows_sys::Win32::System::SystemServices::{
    PROCESS_MITIGATION_SYSTEM_CALL_DISABLE_POLICY, PROCESS_MITIGATION_SYSTEM_CALL_DISABLE_POLICY_0,
};
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DETACHED_PROCESS, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetExitCodeProcess, InitializeProcThreadAttributeList,
    OpenProcess, PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY,
    PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
    PROC_THREAD_ATTRIBUTE_JOB_LIST, PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION,
    PROCESS_QUERY_LIMITED_INFORMATION, ProcessSystemCallDisablePolicy, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, SetProcessMitigationPolicy, UpdateProcThreadAttribute, WaitForSingleObject,
};
use windows_sys::Win32::System::WindowsProgramming::{
    PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT, PROCESS_CREATION_CHILD_PROCESS_RESTRICTED,
};

/// Tells a page process which of its handles is the desk.
const DESK: &str = "CADENCE_DESK";

/// The only variables that a page process gets to see. The others tell a lot about the person.
///
/// Windows insists on `LOCALAPPDATA` and changes it to the folder of the container. The name of the
/// person is part of that folder.
const VARIABLES: [&str; 5] =
    ["SystemRoot", "LOCALAPPDATA", "RUST_LOG", "RUST_BACKTRACE", "CADENCE_REPORT_PROCESSES"];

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
    _container: Container,
}

// SAFETY: the only field that isn't `Send` by itself is a pointer in `Container`. Nothing else
// has that pointer, and any thread may use and free what it points to.
unsafe impl Send for PageProcess {}

impl PageProcess {
    /// Starts this program again with other arguments.
    ///
    /// `token` is the one for connecting to a one-shot server of `ipc-channel`.
    pub fn start(arguments: &[&str], token: &str) -> io::Result<Self> {
        let (desk, counter) = cloakroom::open_desk()?;
        let job = make_job()?;
        let container = Container::new()?;
        let (process, id) = start(arguments, &desk, &job, &container)?;
        counter.serve(process.try_clone()?, token)?;
        Ok(Self { process, id, job, _container: container })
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
    give_up_windows()
}

/// Closes off win32k, the part of the Windows kernel for windows and drawing. Attackers like it,
/// and a page process has no window.
///
/// This can't be part of `MITIGATIONS`, because then the libraries that belong to win32k fail to
/// load and the process doesn't start. Windows refuses it once a thread has used win32k.
fn give_up_windows() -> io::Result<()> {
    let no_win32k = PROCESS_MITIGATION_SYSTEM_CALL_DISABLE_POLICY {
        Anonymous: PROCESS_MITIGATION_SYSTEM_CALL_DISABLE_POLICY_0 { Flags: 1 },
    };
    let policy: *const PROCESS_MITIGATION_SYSTEM_CALL_DISABLE_POLICY = &no_win32k;
    // SAFETY: the pointer and the size describe `no_win32k`, which is the structure for this policy.
    check(unsafe {
        SetProcessMitigationPolicy(
            ProcessSystemCallDisablePolicy,
            policy.cast(),
            size_of_val(&no_win32k),
        )
    })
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
    container: &Container,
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

    let capabilities =
        SECURITY_CAPABILITIES { AppContainerSid: container.sid, ..Default::default() };
    // Without this, the container could still use everything that is open to all containers.
    let packages = PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT;
    let children = PROCESS_CREATION_CHILD_PROCESS_RESTRICTED;
    let job = raw(job);

    let mut attributes = Attributes::new(6)?;
    attributes.add(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, inherited.as_slice())?;
    attributes.add(PROC_THREAD_ATTRIBUTE_JOB_LIST, &job)?;
    attributes.add(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, &MITIGATIONS)?;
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

/// An app container that no other process has, so page processes can't reach each other.
///
/// Windows notes every container in the registry and gives it a folder. Both go away with this.
struct Container {
    name: Vec<u16>,
    sid: PSID,
}

/// All our containers have a name of the form `Cadence.Page.<browser's process id>.<number>`.
const NAME: &str = "Cadence.Page";

impl Container {
    fn new() -> io::Result<Self> {
        static NUMBER: AtomicU32 = AtomicU32::new(0);
        static FIRST: Once = Once::new();
        FIRST.call_once(|| drop(thread::spawn(delete_leftovers)));

        let number = NUMBER.fetch_add(1, Ordering::Relaxed);
        let name = wide(format!("{NAME}.{}.{number}", process::id()).as_ref());
        // An earlier browser with the same process id can have left this one behind.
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

/// Deletes the containers of browsers that were killed.
fn delete_leftovers() {
    let Some(data) = env::var_os("LOCALAPPDATA") else { return };
    let Ok(folders) = fs::read_dir(PathBuf::from(data).join("Packages")) else { return };
    for name in folders.filter_map(|folder| folder.ok()?.file_name().into_string().ok()) {
        let start = name.get(..NAME.len()).unwrap_or_default();
        let browser = name.get(NAME.len() + 1..).and_then(|rest| rest.split('.').next());
        let Some(browser) = browser.and_then(|browser| browser.parse().ok()) else { continue };
        // SAFETY: this only returns a handle, which is closed right away if there is one.
        let is_running = unsafe {
            let browser = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, browser);
            !browser.is_null() && CloseHandle(browser) != 0
        };
        if start.eq_ignore_ascii_case(NAME) && !is_running {
            delete(&wide(name.as_ref()));
        }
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

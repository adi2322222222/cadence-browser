//! What both decoders have in common. Windows calls such a thing a "Media Foundation transform": packed
//! bytes go in, and what comes out lies in memory of ours.

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::OnceLock;

use windows::Win32::Foundation::{E_FAIL, E_NOINTERFACE, HMODULE};
use windows::Win32::Media::MediaFoundation::{
    IMFMediaBuffer, IMFMediaType, IMFSample, IMFTransform, MF_E_NOTACCEPTING,
    MF_E_TRANSFORM_NEED_MORE_INPUT, MF_E_TRANSFORM_STREAM_CHANGE, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MFT_MESSAGE_COMMAND_DRAIN, MFT_MESSAGE_NOTIFY_BEGIN_STREAMING,
    MFT_MESSAGE_NOTIFY_START_OF_STREAM, MFT_OUTPUT_DATA_BUFFER,
};
use windows::Win32::System::Com::IClassFactory;
use windows::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};
use windows::core::{Error, GUID, HRESULT, Interface, PCSTR, PCWSTR, Result, s, w};

/// A function that makes something and puts it into the place it is given.
type Make = unsafe extern "system" fn(*mut *mut c_void) -> HRESULT;
type MakeBuffer = unsafe extern "system" fn(u32, *mut *mut c_void) -> HRESULT;
type FindClass = unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;

/// The functions of `mfplat.dll` that we need.
struct Platform {
    sample: Make,
    buffer: MakeBuffer,
    media_type: Make,
}

/// Opens a library of Windows. It stays open until the process ends.
fn library(name: PCWSTR) -> Result<HMODULE> {
    // SAFETY: the name is a constant that ends with a zero. Only the folder of Windows is searched, so
    // the library is one of Microsoft's.
    unsafe { LoadLibraryExW(name, None, LOAD_LIBRARY_SEARCH_SYSTEM32) }
}

/// # Safety
///
/// `F` has to be the type of that function.
unsafe fn function<F: Copy>(library: HMODULE, name: PCSTR) -> Result<F> {
    const { assert!(size_of::<F>() == size_of::<*const c_void>()) };
    // SAFETY: the library stays open, and the name is a constant that ends with a zero.
    let found = unsafe { GetProcAddress(library, name) }.ok_or_else(Error::from_thread)?;
    // SAFETY: both are the address of a function, and the caller knows which kind it is.
    Ok(unsafe { std::mem::transmute_copy(&found) })
}

fn platform() -> Result<&'static Platform> {
    static PLATFORM: OnceLock<Result<Platform>> = OnceLock::new();
    let platform = PLATFORM.get_or_init(|| {
        let library = library(w!("mfplat.dll"))?;
        // SAFETY: these are the types from `mfapi.h`.
        unsafe {
            Ok(Platform {
                sample: function(library, s!("MFCreateSample"))?,
                buffer: function(library, s!("MFCreateMemoryBuffer"))?,
                media_type: function(library, s!("MFCreateMediaType"))?,
            })
        }
    });
    platform.as_ref().map_err(Clone::clone)
}

/// Calls a function that makes something new.
fn make<T: Interface>(call: impl FnOnce(*mut *mut c_void) -> HRESULT) -> Result<T> {
    let mut made = std::ptr::null_mut();
    call(&raw mut made).ok()?;
    if made.is_null() {
        return Err(E_FAIL.into());
    }
    // SAFETY: Windows made this for us, and each `call` in this file makes the kind that is asked for.
    Ok(unsafe { T::from_raw(made) })
}

pub(crate) fn media_type(major: &GUID, sub: &GUID) -> Result<IMFMediaType> {
    let platform = platform()?;
    // SAFETY: the address comes from `make` and is good for one pointer.
    let new: IMFMediaType = make(|place| unsafe { (platform.media_type)(place) })?;
    // SAFETY: these only copy the numbers.
    unsafe {
        new.SetGUID(&MF_MT_MAJOR_TYPE, major)?;
        new.SetGUID(&MF_MT_SUBTYPE, sub)?;
    }
    Ok(new)
}

fn buffer(size: u32) -> Result<IMFMediaBuffer> {
    let platform = platform()?;
    // SAFETY: as above.
    let new: IMFMediaBuffer = make(|place| unsafe { (platform.buffer)(size, place) })?;
    let (mut start, mut room) = (std::ptr::null_mut(), 0);
    // Windows doesn't promise that nothing old is in there.
    // SAFETY: both are good places for the answers, and so many bytes are there until `Unlock`.
    unsafe {
        new.Lock(&mut start, Some(&mut room), None)?;
        if !start.is_null() {
            start.write_bytes(0, room as usize);
        }
        new.Unlock()?;
    }
    Ok(new)
}

fn sample(buffer: &IMFMediaBuffer) -> Result<IMFSample> {
    let platform = platform()?;
    // SAFETY: as above.
    let new: IMFSample = make(|place| unsafe { (platform.sample)(place) })?;
    // SAFETY: the sample holds the buffer for as long as it needs it.
    unsafe { new.AddBuffer(buffer) }?;
    Ok(new)
}

/// Gives the bytes of a buffer to `work`: as much room as it has, and how much of that is in use.
fn with_bytes<T>(buffer: &IMFMediaBuffer, work: impl FnOnce(&mut [u8], usize) -> T) -> Result<T> {
    let (mut start, mut room, mut used) = (std::ptr::null_mut(), 0, 0);
    // SAFETY: all three are good places for the answers.
    unsafe { buffer.Lock(&mut start, Some(&mut room), Some(&mut used)) }?;
    let result = if start.is_null() {
        work(&mut [], 0)
    } else {
        // SAFETY: Windows says that so many bytes are there until `Unlock`. The buffer is one of ours, so
        // it was filled with zeros, and nobody else has it now: a decoder only touches it while it is called.
        let bytes = unsafe { std::slice::from_raw_parts_mut(start, room as usize) };
        work(bytes, used.min(room) as usize)
    };
    // SAFETY: it was locked above, and `bytes` is gone.
    unsafe { buffer.Unlock() }?;
    Ok(result)
}

/// One decoder.
pub(crate) struct Machine {
    transform: IMFTransform,
    /// What comes out must be of this kind.
    wanted: GUID,
    out: Option<(IMFSample, IMFMediaBuffer)>,
}

// SAFETY: the decoder and its buffers belong to this one alone, and `&mut` lets only one thread at them.
// Decoders of Media Foundation don't care which thread that is ("Media Foundation and COM" in Microsoft's
// documentation), and this one never lived in a COM apartment.
unsafe impl Send for Machine {}

/// Finds a decoder without asking COM, because a page can't read the registry.
pub(crate) fn find(name: PCWSTR, class: &GUID) -> Result<IMFTransform> {
    platform()?;
    let library = library(name)?;
    // SAFETY: every library with COM classes has this function.
    let find: FindClass = unsafe { function(library, s!("DllGetClassObject")) }?;
    // SAFETY: the first two are constants, and the last comes from `make`.
    let factory: IClassFactory = make(|place| unsafe { find(class, &IClassFactory::IID, place) })?;
    // SAFETY: nothing goes in that could be wrong.
    unsafe { factory.CreateInstance(None) }
}

impl Machine {
    pub fn new(transform: IMFTransform, input: &IMFMediaType, wanted: GUID) -> Result<Self> {
        // SAFETY: the type stays alive during the call, and the decoder says no if it doesn't like it.
        unsafe { transform.SetInputType(0, input, 0) }?;
        let mut new = Self { transform, wanted, out: None };
        new.choose()?;
        // SAFETY: these only tell it that it can start.
        unsafe {
            new.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            new.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
        }
        Ok(new)
    }

    /// Takes the first kind of output that fits.
    fn choose(&mut self) -> Result<()> {
        for index in 0.. {
            // SAFETY: the decoder says when there are no more.
            let offered = unsafe { self.transform.GetOutputAvailableType(0, index) }?;
            // SAFETY: this only reads a number.
            if unsafe { offered.GetGUID(&MF_MT_SUBTYPE) }? == self.wanted {
                self.out = None;
                // SAFETY: as with the input.
                return unsafe { self.transform.SetOutputType(0, &offered, 0) };
            }
        }
        Err(E_NOINTERFACE.into())
    }

    /// Puts packed bytes in. `at` counts in steps of 100 nanoseconds and comes out again with the result.
    pub fn push(&mut self, data: &[u8], at: i64) -> Result<()> {
        let size = u32::try_from(data.len()).map_err(|_| Error::from(MF_E_NOTACCEPTING))?;
        let packed = buffer(size)?;
        with_bytes(&packed, |room, _| {
            room.get_mut(..data.len()).map(|room| room.copy_from_slice(data))
        })?
        .ok_or(E_FAIL)?;
        // SAFETY: the buffer has so many bytes, and they were just written.
        unsafe { packed.SetCurrentLength(size) }?;
        let sample = sample(&packed)?;
        // SAFETY: both stay alive during the call, and the decoder keeps the sample if it needs it.
        unsafe {
            sample.SetSampleTime(at)?;
            self.transform.ProcessInput(0, &sample, 0)
        }
    }

    /// Nothing more comes, so what is still inside should come out.
    pub fn drain(&mut self) -> Result<()> {
        // SAFETY: this only tells it so.
        unsafe { self.transform.ProcessMessage(MFT_MESSAGE_COMMAND_DRAIN, 0) }
    }

    /// Gives the next result to `work`, with its time. `None` if the decoder wants more first.
    pub fn pull<T>(
        &mut self,
        mut work: impl FnMut(&IMFMediaType, &[u8], i64) -> Result<T>,
    ) -> Result<Option<T>> {
        // Each change of the size needs one more round. A decoder that wants more of them is broken.
        for _ in 0..8 {
            let (sample, buffer) = match &self.out {
                Some(out) => out,
                None => {
                    // SAFETY: nothing goes in that could be wrong.
                    let size = unsafe { self.transform.GetOutputStreamInfo(0) }?.cbSize;
                    let buffer = buffer(size)?;
                    self.out.insert((sample(&buffer)?, buffer))
                }
            };
            // SAFETY: the buffer is empty now.
            unsafe { buffer.SetCurrentLength(0) }?;
            let mut out = [MFT_OUTPUT_DATA_BUFFER {
                dwStreamID: 0,
                pSample: ManuallyDrop::new(Some(sample.clone())),
                dwStatus: 0,
                pEvents: ManuallyDrop::new(None),
            }];
            let mut status = 0;
            // SAFETY: the sample has as much room as the decoder asked for.
            let result = unsafe { self.transform.ProcessOutput(0, &mut out, &mut status) };
            let [out] = &mut out;
            // SAFETY: each is dropped once, and `out` isn't used after this.
            unsafe {
                ManuallyDrop::drop(&mut out.pSample);
                ManuallyDrop::drop(&mut out.pEvents);
            }
            match result {
                Ok(()) => {
                    // SAFETY: this only reads a number.
                    let at = unsafe { sample.GetSampleTime() }?;
                    // SAFETY: nothing goes in that could be wrong.
                    let kind = unsafe { self.transform.GetOutputCurrentType(0) }?;
                    return with_bytes(buffer, |bytes, used| work(&kind, &bytes[..used], at))?
                        .map(Some);
                }
                Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                Err(error) if error.code() == MF_E_TRANSFORM_STREAM_CHANGE => self.choose()?,
                Err(error) => return Err(error),
            }
        }
        Err(E_FAIL.into())
    }
}

//! The names behind a name, from the service that the computer uses for all its programs.
//!
//! The name of a website can stand for another one. Trackers use that to look like a part of the
//! website that they are on. The usual way to find an address keeps quiet about it.

/// The names that this one stands for, or nothing if it stands for itself. This can take as long as
/// the network does. The computer still remembers the answer if someone just asked for the address.
pub fn behind(name: &str) -> Vec<String> {
    let own = tidy(name);
    let mut names: Vec<_> = system::behind(&own).iter().map(|name| tidy(name)).collect();
    names.retain(|name| !name.is_empty() && *name != own);
    names
}

fn tidy(name: &str) -> String {
    name.trim_end_matches('.').to_ascii_lowercase()
}

#[cfg(windows)]
mod system {
    use std::iter;
    use std::ptr;
    use std::slice;

    use windows_sys::Win32::NetworkManagement::Dns::{
        DNS_QUERY_STANDARD, DNS_RECORDW, DNS_TYPE_A, DNS_TYPE_AAAA, DNS_TYPE_CNAME, DnsFree,
        DnsFreeRecordList, DnsQuery_W,
    };

    /// No answer has more parts than this.
    const MOST: usize = 256;
    /// No name is longer than this.
    const LONGEST: usize = 1024;

    pub fn behind(name: &str) -> Vec<String> {
        let names = ask(name, DNS_TYPE_A);
        if names.is_empty() { ask(name, DNS_TYPE_AAAA) } else { names }
    }

    fn ask(name: &str, kind: u16) -> Vec<String> {
        let name: Vec<u16> = name.encode_utf16().chain(iter::once(0)).collect();
        let mut first = ptr::null_mut();
        // SAFETY: the name ends with a zero, and `first` is a place for the answer. The other two
        // pointers may be null.
        let error = unsafe {
            let (options, extra, rest) = (DNS_QUERY_STANDARD, ptr::null_mut(), ptr::null_mut());
            DnsQuery_W(name.as_ptr(), kind, options, extra, &raw mut first, rest)
        };
        let mut names = Vec::new();
        if error == 0 {
            // The function for wide characters answers with wide records, whatever its type says.
            let mut next = first.cast::<DNS_RECORDW>();
            for _ in 0..MOST {
                // SAFETY: Windows made this list. It ends with a null, and nobody has freed it yet.
                let Some(record) = (unsafe { next.as_ref() }) else { break };
                if record.wType == DNS_TYPE_CNAME {
                    // SAFETY: a record of this type has a name, which ends with a zero.
                    names.extend(unsafe { read(record.Data.CNAME.pNameHost) });
                }
                next = record.pNext;
            }
        }
        if !first.is_null() {
            // SAFETY: the list came from `DnsQuery_W`, and nobody uses it any more.
            unsafe { DnsFree(first.cast(), DnsFreeRecordList) };
        }
        names
    }

    /// # Safety
    ///
    /// `text` has to be null, or lead to characters that end with a zero.
    unsafe fn read(text: *const u16) -> Option<String> {
        if text.is_null() {
            return None;
        }
        // SAFETY: this stops at the zero.
        let length = (0..LONGEST).find(|at| unsafe { *text.add(*at) } == 0)?;
        // SAFETY: all these characters come before the zero.
        String::from_utf16(unsafe { slice::from_raw_parts(text, length) }).ok()
    }
}

#[cfg(unix)]
mod system {
    use std::ffi::{CStr, CString};
    use std::mem;
    use std::ptr;

    /// Only the last one. The computer doesn't tell the ones in between.
    pub fn behind(name: &str) -> Vec<String> {
        let Ok(name) = CString::new(name) else { return Vec::new() };
        // SAFETY: zeros mean that there are no wishes.
        let mut wishes: libc::addrinfo = unsafe { mem::zeroed() };
        wishes.ai_flags = libc::AI_CANONNAME;
        wishes.ai_socktype = libc::SOCK_STREAM;
        let mut first = ptr::null_mut();
        // SAFETY: the name ends with a zero, and the other pointers lead to values that outlive this.
        let error = unsafe {
            libc::getaddrinfo(name.as_ptr(), ptr::null(), &raw const wishes, &raw mut first)
        };
        if error != 0 || first.is_null() {
            return Vec::new();
        }
        // SAFETY: the function succeeded, so there is a first answer.
        let text = unsafe { (*first).ai_canonname };
        // SAFETY: this name ends with a zero, if there is one.
        let real = (!text.is_null()).then(|| unsafe { CStr::from_ptr(text) });
        let names = real.and_then(|name| name.to_str().ok()).map(str::to_owned);
        // SAFETY: the list came from `getaddrinfo`, and nobody uses it any more.
        unsafe { libc::freeaddrinfo(first) };
        names.into_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_stands_for_itself_has_none_behind_it() {
        for name in ["127.0.0.1", "", "nobody.invalid", "a\0b"] {
            assert_eq!(behind(name), [""; 0], "{name:?}");
        }
    }

    /// Needs the internet, so it only counts where the computer finds the name at all.
    #[test]
    fn an_alias_of_a_real_website_is_found() {
        let name = "www.github.com";
        if std::net::ToSocketAddrs::to_socket_addrs(&(name, 443)).is_err() {
            eprintln!("no internet here");
            return;
        }
        assert_eq!(behind("WWW.GitHub.com."), ["github.com"]);
    }
}

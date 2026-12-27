//! Files that websites send: whether something is one, what to call it, and where it goes.
//!
//! A website chooses the name, so nothing in it can be trusted.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};

use percent_encoding::percent_decode_str;
use url::Url;

/// The longest name, in bytes. Windows and Linux allow about 250.
const LONGEST_NAME: usize = 180;
const LONGEST_ENDING: usize = 20;

/// Files that Windows reads as soon as their folder is open. Such a file can make it contact
/// another computer and hand over the person's sign-in, so it gets a harmless ending.
const READ_BY_WINDOWS: [&str; 14] = [
    "appref-ms",
    "desktop",
    "library-ms",
    "lnk",
    "local",
    "scf",
    "search-ms",
    "searchconnector-ms",
    "settingcontent-ms",
    "theme",
    "themepack",
    "url",
    "website",
    "xrm-ms",
];

/// Files that can do anything on this computer once they are open, and disk images, which lose
/// the mark that makes Windows check what is in them. This has the files from
/// [the list that Outlook refuses](https://support.microsoft.com/en-us/outlook/blocked-attachments-in-outlook)
/// that can run something, and a few more, such as add-ins for Excel and Word.
const PROGRAMS: [&str; 130] = [
    "accde",
    "ade",
    "adp",
    "app",
    "appcontent-ms",
    "appinstaller",
    "application",
    "appx",
    "appxbundle",
    "bat",
    "cab",
    "chm",
    "cmd",
    "com",
    "cpl",
    "csh",
    "diagcab",
    "dll",
    "docm",
    "dotm",
    "exe",
    "fxp",
    "gadget",
    "hlp",
    "hta",
    "img",
    "inf",
    "ins",
    "iqy",
    "iso",
    "isp",
    "its",
    "jar",
    "jnlp",
    "js",
    "jse",
    "ksh",
    "mad",
    "maf",
    "mag",
    "mam",
    "maq",
    "mar",
    "mas",
    "mat",
    "mau",
    "mav",
    "maw",
    "mda",
    "mdb",
    "mde",
    "mdt",
    "mdw",
    "mdz",
    "msc",
    "msh",
    "msh1",
    "msh1xml",
    "msh2",
    "msh2xml",
    "mshxml",
    "msi",
    "msix",
    "msixbundle",
    "msp",
    "mst",
    "msu",
    "ocx",
    "one",
    "ops",
    "osd",
    "pcd",
    "pif",
    "pl",
    "plg",
    "potm",
    "ppa",
    "ppam",
    "pptm",
    "prf",
    "prg",
    "printerexport",
    "ps1",
    "ps1xml",
    "ps2",
    "ps2xml",
    "psc1",
    "psc2",
    "psd1",
    "psdm1",
    "psm1",
    "pssc",
    "py",
    "pyc",
    "pyo",
    "pyw",
    "pyz",
    "pyzw",
    "rdp",
    "reg",
    "scr",
    "sct",
    "sh",
    "shb",
    "shs",
    "slk",
    "sys",
    "udl",
    "vb",
    "vbe",
    "vbp",
    "vbs",
    "vhd",
    "vhdx",
    "vsmacros",
    "vsw",
    "webpnp",
    "wll",
    "ws",
    "wsb",
    "wsc",
    "wsf",
    "wsh",
    "xbap",
    "xla",
    "xlam",
    "xll",
    "xlsm",
    "xltm",
    "xnk",
];

/// Names that Windows keeps for devices, whatever comes after the first dot.
const DEVICES: [&str; 8] = ["con", "prn", "aux", "nul", "conin$", "conout$", "clock$", "desktop"];

/// Whether a `Content-Disposition` header says that the answer is a file to save.
pub fn is_attachment(disposition: &str) -> bool {
    let kind = disposition.split(';').next().unwrap_or_default().trim();
    // Other words than these two count as "attachment", but something that isn't a word doesn't.
    let is_word = kind.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte));
    is_word && !kind.is_empty() && !kind.eq_ignore_ascii_case("inline")
}

/// Endings of addresses that say which program made the answer, and nothing about what it is.
const MADE_BY: [&str; 6] = ["asp", "aspx", "cgi", "jsp", "php", "phtml"];

/// A safe name for a file from `address`. `disposition` is its `Content-Disposition` header and
/// `kind` its type, such as `application/pdf`. `page_name` is what the page with the link calls it.
pub fn file_name(
    address: &Url,
    disposition: Option<&str>,
    page_name: Option<&str>,
    kind: Option<&str>,
) -> String {
    let last_part = || {
        // Other addresses, such as `blob:`, end in something that means nothing to people.
        let mut parts = address.path_segments().filter(|_| address.has_host())?;
        Some(percent_decode_str(parts.next_back()?).decode_utf8_lossy().into_owned())
    };
    let usable = |name: String| Some(safe(&name)).filter(|name| !name.is_empty());
    let mut name = disposition
        .and_then(name_in)
        .and_then(usable)
        .or_else(|| usable(page_name?.to_owned()))
        .or_else(|| usable(last_part()?))
        .unwrap_or_else(|| "download".to_owned());
    if let Some(usual) = kind.and_then(usual_ending) {
        if let Some(ending) = ending(&name)
            && MADE_BY.contains(&ending.to_ascii_lowercase().as_str())
        {
            name.truncate(name.len() - ending.len() - 1);
        }
        if ending(&name).is_none() {
            name = format!("{name}.{usual}");
        }
        // Without its last ending, it can have one that means something to Windows.
        name = safe(&name);
    }
    name
}

/// Whether the file can do anything on this computer once someone opens it.
pub fn is_program(name: &str) -> bool {
    ending(name).is_some_and(|ending| PROGRAMS.contains(&ending.to_ascii_lowercase().as_str()))
}

/// Moves a finished file to `folder` and returns where it is. If something there already has the
/// name, the file gets a number.
pub fn keep(file: &Path, folder: &Path, name: &str) -> io::Result<PathBuf> {
    // Marking a file that isn't there would make an empty one.
    fs::metadata(file)?;
    // The mark comes first, so that the file is never in the folder without it.
    mark_as_downloaded(file);
    fs::create_dir_all(folder)?;
    let place = free_place(folder, name)?;
    // Moving a file to another drive doesn't work, but copying it does.
    let moved = fs::rename(file, &place).or_else(|_| {
        fs::copy(file, &place)?;
        mark_as_downloaded(&place);
        fs::remove_file(file)
    });
    if moved.is_err() {
        let _ = fs::remove_file(&place);
    }
    moved.map(|()| place)
}

/// Moves a finished file to the place that the person chose, whatever is there now.
pub fn keep_as(file: &Path, place: &Path) -> io::Result<()> {
    fs::metadata(file)?;
    mark_as_downloaded(file);
    fs::rename(file, place).or_else(|_| {
        fs::copy(file, place)?;
        mark_as_downloaded(place);
        fs::remove_file(file)
    })
}

/// Makes an empty file with a name that was still free.
fn free_place(folder: &Path, name: &str) -> io::Result<PathBuf> {
    let (stem, ending) = match ending(name) {
        Some(ending) => (&name[..name.len() - ending.len() - 1], format!(".{ending}")),
        None => (name, String::new()),
    };
    let numbered = (1..1000).map(|number| format!("{stem} ({number}){ending}"));
    for name in std::iter::once(name.to_owned()).chain(numbered) {
        let place = folder.join(name);
        match File::create_new(&place) {
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            result => return result.map(|_| place),
        }
    }
    Err(io::ErrorKind::AlreadyExists.into())
}

/// Tells Windows that the file came from the internet, so that it checks the file before it
/// opens it. Other browsers also write down the address here; we don't.
fn mark_as_downloaded(file: &Path) {
    if cfg!(windows) {
        let mut mark = file.as_os_str().to_owned();
        mark.push(":Zone.Identifier");
        // Only a drive that can't hold such marks refuses this, for example a USB stick.
        let _ = fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n");
    }
}

/// The file name in a `Content-Disposition` header.
fn name_in(disposition: &str) -> Option<String> {
    let mut plain = None;
    let mut rest = disposition.split_once(';')?.1;
    while let Some((name, after)) = rest.split_once('=') {
        let (value, after) = value(after.trim_start());
        let name = name.trim_matches(|c: char| c.is_whitespace() || c == ';');
        if name.eq_ignore_ascii_case("filename*") {
            // The newer way to write the name, which can say which letters it uses.
            if let Some(name) = with_letters(&value) {
                return Some(name);
            }
        } else if name.eq_ignore_ascii_case("filename") {
            plain.get_or_insert(value);
        }
        rest = after;
    }
    plain.map(|name| percent_decode_str(&name).decode_utf8_lossy().into_owned())
}

/// Splits a header after a value, which can be in quotes.
fn value(text: &str) -> (String, &str) {
    let Some(quoted) = text.strip_prefix('"') else {
        let (value, rest) = text.split_once(';').unwrap_or((text, ""));
        return (value.trim().to_owned(), rest);
    };
    let mut value = String::new();
    let mut letters = quoted.chars();
    while let Some(letter) = letters.next() {
        match letter {
            '"' => break,
            '\\' => value.extend(letters.next()),
            letter => value.push(letter),
        }
    }
    (value, letters.as_str())
}

/// Reads a value such as `UTF-8''na%C3%AFve.txt`.
fn with_letters(value: &str) -> Option<String> {
    let mut parts = value.splitn(3, '\'');
    let (letters, _language, name) = (parts.next()?, parts.next()?, parts.next()?);
    let name = percent_decode_str(name);
    match letters.to_ascii_lowercase().as_str() {
        "utf-8" => Some(name.decode_utf8_lossy().into_owned()),
        "iso-8859-1" => Some(name.map(char::from).collect()),
        _ => None,
    }
}

/// Turns a name that a website chose into one that is only a name.
fn safe(name: &str) -> String {
    let name = name.rsplit(['/', '\\']).next().unwrap_or_default();
    let mut clean = String::new();
    for letter in name.chars().filter(|letter| !is_invisible(*letter)) {
        match letter {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => clean.push('_'),
            // Many spaces in a row could push the ending out of sight.
            letter if letter.is_whitespace() => {
                if !clean.ends_with(' ') {
                    clean.push(' ');
                }
            }
            letter => clean.push(letter),
        }
    }
    // Windows drops dots and spaces at the end, so the name would have another ending than it
    // seems to. A dot in front hides a file on other systems.
    let mut name = clean.trim_matches([' ', '.']).to_owned();

    let device = name.split('.').next().unwrap_or_default().trim_end().to_lowercase();
    let is_port = |name: &str| {
        let number = name.strip_prefix("com").or_else(|| name.strip_prefix("lpt"));
        number.is_some_and(|number| {
            number.chars().count() == 1 && number.contains(|c: char| c.is_numeric())
        })
    };
    if DEVICES.contains(&device.as_str()) || is_port(&device) {
        name.insert(0, '_');
    }
    // Before anything looks at the ending, because a shorter name can have another one.
    shorten(&mut name);
    let ending = ending(&name).map(str::to_owned);
    if let Some(ending) = &ending
        && READ_BY_WINDOWS.contains(&ending.to_ascii_lowercase().as_str())
    {
        name.push_str(".download");
        shorten(&mut name);
    }
    name
}

/// Cuts a name that is too long, but keeps its ending.
fn shorten(name: &mut String) {
    if name.len() <= LONGEST_NAME {
        return;
    }
    let end = ending(name).map(|ending| format!(".{ending}")).unwrap_or_default();
    name.truncate(name.floor_char_boundary(LONGEST_NAME - end.len()));
    if end.is_empty() {
        name.truncate(name.trim_end_matches([' ', '.']).len());
    }
    name.push_str(&end);
}

/// The part after the last dot, which decides what opens the file.
fn ending(name: &str) -> Option<&str> {
    let (stem, ending) = name.rsplit_once('.')?;
    let is_ending = !stem.is_empty() && !ending.is_empty() && ending.len() <= LONGEST_ENDING;
    is_ending.then_some(ending)
}

fn usual_ending(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "application/gzip" => "gz",
        "application/json" => "json",
        "application/pdf" => "pdf",
        "application/zip" => "zip",
        "audio/mpeg" => "mp3",
        "image/avif" => "avif",
        "image/bmp" => "bmp",
        "image/gif" => "gif",
        "image/jpeg" => "jpg",
        "image/png" => "png",
        "image/svg+xml" => "svg",
        "image/vnd.microsoft.icon" | "image/x-icon" => "ico",
        "image/webp" => "webp",
        "text/calendar" => "ics",
        "text/csv" => "csv",
        "text/html" | "application/xhtml+xml" => "html",
        "text/plain" => "txt",
        "text/vcard" => "vcf",
        "video/mp4" => "mp4",
        "video/webm" => "webm",
        _ => return None,
    })
}

/// Letters that nobody sees, or that turn the ones after them around: `exe.gpj` can look like
/// `jpg.exe` with them.
fn is_invisible(letter: char) -> bool {
    letter.is_control()
        || matches!(
            letter,
            '\u{AD}' | '\u{61C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{2028}'..='\u{202E}'
                | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF0}'..='\u{FFFB}'
                | '\u{E0000}'..='\u{E0FFF}'
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(disposition: &str) -> String {
        let address = Url::parse("https://a.example/from/address.zip?name=x").unwrap();
        file_name(&address, Some(disposition), None, None)
    }

    #[test]
    fn only_attachments_are_files() {
        for header in ["attachment", "Attachment; filename=a", " attachment ;x", "form-data"] {
            assert!(is_attachment(header), "{header}");
        }
        for header in ["", "inline", "INLINE; filename=a", "filename=a.exe", "; filename=a"] {
            assert!(!is_attachment(header), "{header}");
        }
    }

    #[test]
    fn the_name_comes_from_the_header() {
        let cases = [
            ("attachment; filename=report.pdf", "report.pdf"),
            ("attachment; filename=\"a; b=c.pdf\"; size=3", "a; b=c.pdf"),
            ("attachment; size=3; FileName = \"a \\\"b\\\".pdf\"", "a _b_.pdf"),
            ("attachment; filename=\"old.pdf\"; filename*=UTF-8''na%C3%AFve.pdf", "naïve.pdf"),
            ("attachment; filename*=iso-8859-1'en'na%EFve.pdf", "naïve.pdf"),
            ("attachment; filename*=other''x; filename=old.pdf", "old.pdf"),
            ("attachment; filename=my%20file.pdf", "my file.pdf"),
            ("attachment; filename=\"no end", "no end"),
            ("attachment; filename=", "address.zip"),
            ("attachment", "address.zip"),
        ];
        for (header, name) in cases {
            assert_eq!(named(header), name, "{header}");
        }
    }

    #[test]
    fn without_a_header_the_name_comes_from_the_address() {
        let name = |address: &str, kind| file_name(&Url::parse(address).unwrap(), None, None, kind);
        assert_eq!(name("https://a.example/a%20b/c%2Fd.pdf#x", None), "d.pdf");
        assert_eq!(name("https://a.example/get", Some("application/pdf")), "get.pdf");
        assert_eq!(name("https://a.example/", Some("application/pdf")), "download.pdf");
        assert_eq!(name("https://a.example/", None), "download");
        assert_eq!(name("https://a.example/a.bin", Some("application/pdf")), "a.bin");
        assert_eq!(name("blob:https://a.example/0a1b-2c3d", Some("text/csv")), "download.csv");
        assert_eq!(name("data:text/csv,a/b.exe", Some("text/csv")), "download.csv");
        // What made a picture says nothing about it.
        assert_eq!(name("https://a.example/show.php?id=3", Some("image/webp")), "show.webp");
        assert_eq!(name("https://a.example/show.php?id=3", Some("other/kind")), "show.php");
        assert_eq!(name("https://a.example/news", Some("text/html")), "news.html");
    }

    #[test]
    fn a_page_can_name_a_file_unless_the_website_does() {
        let address = Url::parse("https://a.example/from/address.zip").unwrap();
        let name = |disposition, page| file_name(&address, disposition, Some(page), None);
        assert_eq!(name(None, "mine.zip"), "mine.zip");
        assert_eq!(name(Some("inline"), "mine.zip"), "mine.zip");
        assert_eq!(name(Some("attachment; filename=its.zip"), "mine.zip"), "its.zip");
        assert_eq!(name(None, ""), "address.zip");
        assert_eq!(name(None, "../CON.lnk"), "_CON.lnk.download");
    }

    #[test]
    fn a_website_cant_choose_a_harmful_name() {
        let cases = [
            ("../../Start Menu/run.exe", "run.exe"),
            (r"C:\Windows\run.exe", "run.exe"),
            ("report.pdf:hidden.exe", "report.pdf_hidden.exe"),
            ("invoice\u{202E}fdp.exe", "invoicefdp.exe"),
            ("invoice.pdf              .exe", "invoice.pdf .exe"),
            ("run.exe. . .", "run.exe"),
            ("a\0b\r\nc.txt", "abc.txt"),
            (".bashrc", "bashrc"),
            ("CON", "_CON"),
            ("nul.tar.gz", "_nul.tar.gz"),
            ("com1 .txt", "_com1 .txt"),
            ("LPT².txt", "_LPT².txt"),
            ("company.txt", "company.txt"),
            ("desktop.ini", "_desktop.ini"),
            ("Bank.lnk", "Bank.lnk.download"),
            ("a.SCF", "a.SCF.download"),
        ];
        for (from, to) in cases {
            assert_eq!(safe(from), to, "{from:?}");
        }
        for nothing in ["", "..", "/", " . "] {
            assert_eq!(safe(nothing), "", "{nothing:?}");
        }
    }

    #[test]
    fn long_names_keep_their_ending() {
        let name = safe(&format!("{}.exe", "ü".repeat(500)));
        assert!(name.len() <= LONGEST_NAME && name.ends_with("ü.exe"), "{name}");
        let name = safe(&format!("{}.lnk", "ü".repeat(500)));
        assert!(name.len() <= LONGEST_NAME && name.ends_with("ü.download"), "{name}");
        assert!(safe(&format!("a.{}", "b".repeat(500))).len() <= LONGEST_NAME);
    }

    #[test]
    fn a_name_that_gets_shorter_hides_nothing() {
        // The first part ends exactly where a long name is cut.
        let cut = |ending: &str, rest: &str| {
            safe(&format!("{}{ending}{rest}{}", "a".repeat(LONGEST_NAME - 5), "b".repeat(50)))
        };
        assert!(cut(".lnk", "b").ends_with(".lnkb"));
        for rest in [" ", "."] {
            assert!(cut(".lnk", rest).ends_with(".download"), "{rest:?}");
            let program = cut(".exe", rest);
            assert!(program.ends_with(".exe") && is_program(&program), "{program}");
        }
        let address = Url::parse("https://example.com/a").unwrap();
        for (name, to) in [("a.lnk.php", "a.lnk.download"), ("a.exe .php", "a.exe")] {
            let name = file_name(&address, None, Some(name), Some("text/html"));
            assert_eq!(name, to);
        }
    }

    #[test]
    fn programs_are_recognised() {
        for name in [
            "a.exe",
            "a.pdf.EXE",
            "a.Msi",
            "disk.iso",
            "a.js",
            "sheet.xlsm",
            "sheet.xll",
            "a.wsb",
            "a.jnlp",
            "a.appinstaller",
            "update.msu",
        ] {
            assert!(is_program(name), "{name}");
        }
        for name in ["exe", "a.pdf", "a.exe.txt", "photo.jpg", "a.zip"] {
            assert!(!is_program(name), "{name}");
        }
    }

    #[test]
    fn keeping_a_file_never_replaces_another() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("Downloads");
        for (number, name) in ["a.tar.gz", "a.tar (1).gz", "a.tar (2).gz"].iter().enumerate() {
            let file = root.path().join("arriving");
            fs::write(&file, number.to_string()).unwrap();
            let place = keep(&file, &folder, "a.tar.gz").unwrap();
            assert_eq!(place, folder.join(name));
            assert_eq!(fs::read_to_string(&place).unwrap(), number.to_string());
            assert!(!file.exists());
        }
        assert!(keep(&root.path().join("missing"), &folder, "b").is_err());
        assert!(!folder.join("b").exists());
    }

    #[test]
    fn a_file_can_take_the_place_of_the_one_that_someone_chose() {
        let root = tempfile::tempdir().unwrap();
        let (file, place) = (root.path().join("arriving"), root.path().join("a.txt"));
        fs::write(&place, "old").unwrap();
        fs::write(&file, "new").unwrap();
        keep_as(&file, &place).unwrap();
        assert_eq!(fs::read_to_string(&place).unwrap(), "new");
        assert!(!file.exists());
        assert!(keep_as(&file, &place).is_err());
        assert_eq!(fs::read_to_string(&place).unwrap(), "new");
    }

    #[cfg(windows)]
    #[test]
    fn kept_files_carry_the_mark_of_the_internet() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("arriving");
        fs::write(&file, "hello").unwrap();
        let place = keep(&file, root.path(), "a.txt").unwrap();
        let mark = fs::read_to_string(format!("{}:Zone.Identifier", place.display())).unwrap();
        assert!(mark.contains("ZoneId=3"), "{mark}");
    }
}

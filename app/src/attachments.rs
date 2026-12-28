//! Attachments of a message read: opening one in the app that shows its type (a MeoOS hand-off of a read-only
//! descriptor), and saving it to Downloads. Names come from the sender, so they are cleaned before they become a
//! file name, and a save never overwrites a file and never leaves a half file under the finished name.

use std::fs::File;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// The longest file name a MeoOS folder listing gives (SDK: 63 bytes).
pub const NAME_MAX: usize = 63;
/// An extension longer than this is not kept apart from the name when the name is shortened.
const EXT_MAX: usize = 16;

/// A file name for `raw` (the sender's name of the attachment): only its last path part, no control or
/// direction characters, no leading dots or spaces, at most [`NAME_MAX`] bytes with the extension kept visible.
pub fn safe_name(raw: Option<&str>) -> String {
    let raw = raw.unwrap_or("");
    let last = raw.rsplit(['/', '\\']).next().unwrap_or("");
    let clean: String = last
        .chars()
        .map(|c| if c.is_control() || is_format(c) { ' ' } else { c })
        .filter(|&c| c != ':')
        .collect();
    let clean = clean.split_whitespace().collect::<Vec<_>>().join(" ");
    let clean = clean.trim_start_matches(['.', ' ']).trim_end_matches(['.', ' ']);
    let name = if clean.is_empty() { "attachment" } else { clean };
    fit(name, "")
}

/// Unicode format characters that change how a name reads without being seen (right-to-left override and
/// others): "photo\u{202E}gpj.exe" shows as "photoexe.jpg".
fn is_format(c: char) -> bool {
    matches!(c, '\u{00AD}' | '\u{061C}' | '\u{180E}' | '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}'
        | '\u{2060}'..='\u{206F}' | '\u{FEFF}' | '\u{FFF9}'..='\u{FFFB}')
}

/// The name and its extension ("report.final", "pdf"); no extension for "README" or a too long one.
fn split(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && name.len() - i - 1 <= EXT_MAX && i + 1 < name.len() => (&name[..i], &name[i + 1..]),
        _ => (name, ""),
    }
}

/// `name` with `suffix` (" (2)") before its extension, shortened at a character so the whole is at most
/// [`NAME_MAX`] bytes; the extension stays.
fn fit(name: &str, suffix: &str) -> String {
    let (stem, ext) = split(name);
    let tail = if ext.is_empty() { suffix.to_string() } else { format!("{suffix}.{ext}") };
    let room = NAME_MAX.saturating_sub(tail.len());
    let mut end = stem.len().min(room);
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    let stem = stem[..end].trim_end();
    let stem = if stem.is_empty() { "attachment" } else { stem };
    format!("{stem}{tail}")
}

/// The n-th name tried for `name` in a folder: "a.pdf", "a (2).pdf", "a (3).pdf", ...
pub fn candidate(name: &str, n: u32) -> String {
    if n <= 1 { fit(name, "") } else { fit(name, &format!(" ({n})")) }
}

/// Whether the attachment is a program or a package, which Mail does not open, only offers to save: by name,
/// by type, and by its first bytes.
pub fn is_program(name: &str, mime: Option<&str>, head: &[u8]) -> bool {
    const EXTS: &[&str] = &[
        "c3pkg", "elf", "bin", "run", "exe", "com", "scr", "msi", "bat", "cmd", "ps1", "vbs", "vbe", "wsf", "jar",
        "sh", "bash", "zsh", "csh", "ksh", "command", "py", "pl", "rb", "php", "appimage", "deb", "rpm", "apk",
        "dmg", "pkg", "app", "so", "dll", "dylib", "ko", "lnk", "desktop",
    ];
    const TYPES: &[&str] = &[
        "application/x-executable", "application/x-elf", "application/x-sharedlib", "application/x-pie-executable",
        "application/x-sh", "application/x-shellscript", "text/x-shellscript", "text/x-sh",
        "application/x-msdownload", "application/x-msdos-program", "application/x-dosexec",
        "application/vnd.microsoft.portable-executable", "application/java-archive", "application/x-java-archive",
        "application/x-c3pkg", "application/vnd.debian.binary-package", "application/x-rpm",
        "application/x-apple-diskimage", "application/vnd.android.package-archive", "application/x-python",
        "text/x-python", "application/x-perl", "text/x-perl", "application/x-ruby", "application/x-php",
    ];
    let ext = split(name).1.to_ascii_lowercase();
    let mime = mime.map(base_type).unwrap_or_default();
    EXTS.contains(&ext.as_str())
        || TYPES.contains(&mime.as_str())
        || head.starts_with(b"\x7fELF")
        || head.starts_with(b"#!")
        || head.starts_with(b"MZ")
        || head.starts_with(&0x47503343u32.to_le_bytes())
}

/// "Text/HTML; charset=utf-8" → "text/html".
pub fn base_type(mime: &str) -> String {
    mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase()
}

/// The first bytes of the file at `path`, for [`is_program`].
pub fn head_of(path: &Path) -> Vec<u8> {
    let mut head = vec![0; 8];
    let n = File::open(path).and_then(|mut f| f.read(&mut head)).unwrap_or(0);
    head.truncate(n);
    head
}

/// The user's Downloads folder.
pub fn downloads() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("HOME")?).join("Downloads"))
}

/// Copies `src` into `dir` under `name`, or the first free name after it ("a (2).pdf"). The copy is written under
/// a hidden temporary name and renamed when complete, without replacing a file, so a failed or full disk leaves no
/// half file under a finished name. The name chosen comes back.
pub fn save_into(dir: &Path, src: &Path, name: &str) -> io::Result<String> {
    std::fs::create_dir_all(dir)?;
    let temp = dir.join(format!(".meo-mail-{}-{:08x}.part", std::process::id(), rand::random::<u32>()));
    let copied = (|| {
        let mut from = File::open(src)?;
        let mut to = std::fs::OpenOptions::new().write(true).create_new(true).open(&temp)?;
        let mut buf = vec![0; 64 * 1024];
        loop {
            let n = from.read(&mut buf)?;
            if n == 0 {
                break;
            }
            to.write_all(&buf[..n])?;
        }
        to.sync_all()
    })();
    if let Err(e) = copied {
        let _ = std::fs::remove_file(&temp);
        return Err(e);
    }
    for n in 1..=999 {
        let pick = candidate(name, n);
        match rename_noreplace(&temp, &dir.join(&pick)) {
            Ok(()) => return Ok(pick),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => {
                let _ = std::fs::remove_file(&temp);
                return Err(e);
            }
        }
    }
    let _ = std::fs::remove_file(&temp);
    Err(io::Error::new(io::ErrorKind::AlreadyExists, "no free name left"))
}

/// rename() that fails with AlreadyExists instead of replacing `to` (renameat2 with RENAME_NOREPLACE).
#[cfg(feature = "meoos")]
fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    let from = CString::new(from.as_os_str().as_bytes())?;
    let to = CString::new(to.as_os_str().as_bytes())?;
    // SAFETY: Two NUL-terminated paths that live until the call returns.
    let r = unsafe {
        libc::syscall(libc::SYS_renameat2, libc::AT_FDCWD, from.as_ptr(), libc::AT_FDCWD, to.as_ptr(), 1 as libc::c_uint)
    };
    if r == 0 { Ok(()) } else { Err(io::Error::last_os_error()) }
}

/// Off MeoOS (tests, previews): the same answer, checked before the rename.
#[cfg(not(feature = "meoos"))]
fn rename_noreplace(from: &Path, to: &Path) -> io::Result<()> {
    if to.symlink_metadata().is_ok() {
        return Err(io::Error::new(io::ErrorKind::AlreadyExists, "exists"));
    }
    std::fs::rename(from, to)
}

/// Where the attachment chips go in the reader (design 28/12 01:19): they start at the first file and wrap, rows
/// 4 px apart; a chip is at most the pane's width, a long name is cut in the middle keeping its ending; "Save all"
/// sits at the right edge of the last row, only with two files or more. Small type, counted 8 px a character.
pub struct ChipLayout {
    /// For each file: x, y, width and the name as shown.
    pub chips: Vec<(i32, i32, i32, String)>,
    /// Where "Save all" goes (x, y), if shown.
    pub save: Option<(i32, i32)>,
    pub rows: i32,
}

pub const CHIP_H: i32 = 26;
pub const ROW_GAP: i32 = 4;
const GAP: i32 = 6;
// 12 px JetBrains Mono is a little over 7 px a character: counted as 8 so no name is cut by the text itself.
const CELL: i32 = 8;
/// Padding, the clip icon and the gaps of a chip around its name and size.
const CHIP_FRAME: i32 = 8 + 10 + 8 + 8 + 8;
/// "Save all": 8 characters of body type (8 px) and its padding.
pub const SAVE_W: i32 = 8 * 8 + 2 * 11;

pub fn lay_chips(files: &[(String, String)], width: i32) -> ChipLayout {
    let width = width.max(80);
    let (mut x, mut y, mut rows) = (0, 0, 0);
    let mut chips = Vec::new();
    for (name, size) in files {
        let fixed = CHIP_FRAME + CELL * size.chars().count() as i32;
        let room = ((width - fixed) / CELL).max(4) as usize;
        let shown = cut_middle(name, room);
        let w = (fixed + CELL * shown.chars().count() as i32).min(width);
        if rows == 0 {
            rows = 1;
        } else if x + GAP + w > width {
            (x, y, rows) = (0, y + CHIP_H + ROW_GAP, rows + 1);
        } else {
            x += GAP;
        }
        chips.push((x, y, w, shown));
        x += w;
    }
    let save = (files.len() > 1).then(|| {
        if x + GAP + SAVE_W > width {
            rows += 1;
            y += CHIP_H + ROW_GAP;
        }
        (width - SAVE_W, y + (CHIP_H - 20) / 2)
    });
    ChipLayout { chips, save, rows }
}

/// `name` in at most `room` characters: the start, "…" and the ending (the extension stays readable).
pub fn cut_middle(name: &str, room: usize) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= room {
        return name.to_string();
    }
    let tail = (room - 1) / 2;
    let head = room - 1 - tail;
    let mut out: String = chars[..head].iter().collect();
    out.push('…');
    out.extend(&chars[chars.len() - tail..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_the_sender_are_cleaned() {
        assert_eq!(safe_name(Some("../../etc/passwd")), "passwd");
        assert_eq!(safe_name(Some("C:\\Users\\x\\report.pdf")), "report.pdf");
        assert_eq!(safe_name(Some(".bashrc")), "bashrc");
        assert_eq!(safe_name(Some("...")), "attachment");
        assert_eq!(safe_name(None), "attachment");
        assert_eq!(safe_name(Some("a\u{0}b\r\nc.txt")), "a b c.txt");
        assert_eq!(safe_name(Some("photo\u{202E}gpj.exe")), "photo gpj.exe");
        assert_eq!(safe_name(Some("  trailing. ")), "trailing");
    }

    #[test]
    fn long_names_keep_their_extension() {
        let long = format!("{}.pdf", "x".repeat(200));
        let name = safe_name(Some(&long));
        assert!(name.len() <= NAME_MAX && name.ends_with(".pdf"), "{name}");
        // Cut at a character, not inside one.
        let wide = format!("{}.jpg", "ả".repeat(40));
        let name = safe_name(Some(&wide));
        assert!(name.len() <= NAME_MAX && name.ends_with(".jpg"), "{name}");
        let next = candidate(&name, 12);
        assert!(next.len() <= NAME_MAX && next.ends_with(" (12).jpg"), "{next}");
    }

    #[test]
    fn programs_are_found() {
        assert!(is_program("setup.c3pkg", None, b""));
        assert!(is_program("run.SH", None, b""));
        assert!(is_program("photo.jpg", None, b"\x7fELF\x02"));
        assert!(is_program("notes.txt", None, b"#!/bin/sh"));
        assert!(is_program("x", Some("application/x-executable; a=b"), b""));
        assert!(!is_program("lake-01.jpg", Some("image/jpeg"), b"\xff\xd8\xff"));
    }

    #[test]
    fn saves_never_overwrite() {
        let dir = std::env::temp_dir().join(format!("meo-mail-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let src = std::env::temp_dir().join(format!("meo-mail-src-{}", std::process::id()));
        std::fs::write(&src, b"new").unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.txt"), b"old").unwrap();
        assert_eq!(save_into(&dir, &src, "a.txt").unwrap(), "a (2).txt");
        assert_eq!(save_into(&dir, &src, "a.txt").unwrap(), "a (3).txt");
        assert_eq!(std::fs::read(dir.join("a.txt")).unwrap(), b"old");
        assert_eq!(std::fs::read(dir.join("a (2).txt")).unwrap(), b"new");
        // No temporary file is left.
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(|e| e.ok()).map(|e| e.file_name()).collect();
        assert_eq!(left.len(), 3, "{left:?}");
        // A source that cannot be read leaves nothing.
        assert!(save_into(&dir, &dir.join("missing"), "b.txt").is_err());
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 3);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_file(&src);
    }

    #[test]
    fn chips_wrap_and_names_are_cut_in_the_middle() {
        assert_eq!(cut_middle("A very long name for the plan.pdf", 13), "A very…an.pdf");
        assert_eq!(cut_middle("notes.txt", 20), "notes.txt");
        let f = |n: &str| (n.to_string(), "16B".to_string());
        // notes.txt 16B: 42 + 72 + 24 = 138 px.
        let l = lay_chips(&[f("notes.txt"), f("notes.txt"), f("A very long name for the travel plan of the whole team.pdf")], 300);
        assert_eq!(l.chips[0], (0, 0, 138, "notes.txt".into()));
        assert_eq!(l.chips[1].0, 144);
        assert_eq!((l.chips[2].0, l.chips[2].1, l.chips[2].2), (0, 30, 298));
        assert!(l.chips[2].3.ends_with(".pdf") && l.chips[2].3.contains('…'));
        // The last row is full: Save all goes on a row of its own, at the right.
        assert_eq!(l.save, Some((300 - SAVE_W, 60 + 3)));
        assert_eq!(l.rows, 3);
        // One file: no Save all.
        let one = lay_chips(&[f("a.txt")], 300);
        assert_eq!((one.save, one.rows), (None, 1));
    }
}

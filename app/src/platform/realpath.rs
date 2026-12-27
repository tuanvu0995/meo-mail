//! `realpath` for Mail on MeoOS. musl's version asks readlink about every folder on the way down from `/`, and the
//! MeoOS sandbox refuses that for folders outside the app's own (`/home`), so every `canonicalize` of a path in
//! Mail's data failed with EACCES. This one resolves the same way but takes a refused folder as not a link: the
//! sandbox still decides about the file itself, which is stat'ed at the end.
//!
//! Temporary, until MeoOS answers readlink on such folders with EINVAL (reported in from-mail.md).

use std::ffi::{CStr, OsStr, OsString, c_char};
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::{Component, Path, PathBuf};

const MAX_LINKS: usize = 40;

fn resolve(input: &Path) -> Result<PathBuf, i32> {
    let mut todo: Vec<OsString> = Vec::new();
    let start = if input.is_absolute() {
        PathBuf::from("/")
    } else {
        std::env::current_dir().map_err(|e| e.raw_os_error().unwrap_or(libc::ENOENT))?
    };
    push_parts(&mut todo, input);
    let mut out = start;
    let mut links = 0;
    while let Some(part) = todo.pop() {
        match part.as_bytes() {
            b"." | b"" => continue,
            b".." => {
                out.pop();
                continue;
            }
            _ => {}
        }
        let next = out.join(&part);
        match std::fs::read_link(&next) {
            Ok(target) => {
                links += 1;
                if links > MAX_LINKS {
                    return Err(libc::ELOOP);
                }
                if target.is_absolute() {
                    out = PathBuf::from("/");
                }
                push_parts(&mut todo, &target);
            }
            Err(e) => match e.raw_os_error() {
                // Not a link, or a folder the sandbox keeps out of sight: it stays as it is.
                Some(libc::EINVAL) | Some(libc::EACCES) | Some(libc::EPERM) => out = next,
                Some(code) => return Err(code),
                None => return Err(libc::EIO),
            },
        }
    }
    std::fs::metadata(&out).map_err(|e| e.raw_os_error().unwrap_or(libc::ENOENT))?;
    Ok(out)
}

/// Pushes the parts of `path` so that the first one is popped first.
fn push_parts(todo: &mut Vec<OsString>, path: &Path) {
    let parts: Vec<OsString> = path
        .components()
        .filter_map(|c| match c {
            Component::Normal(p) => Some(p.to_os_string()),
            Component::ParentDir => Some(OsString::from("..")),
            _ => None,
        })
        .collect();
    todo.extend(parts.into_iter().rev());
}

/// # Safety
/// As POSIX realpath: `path` is a C string; `resolved` is null or holds PATH_MAX bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn realpath(path: *const c_char, resolved: *mut c_char) -> *mut c_char {
    let set_errno = |code: i32| {
        // SAFETY: musl's thread-local errno.
        unsafe { *libc::__errno_location() = code };
    };
    if path.is_null() {
        set_errno(libc::EINVAL);
        return std::ptr::null_mut();
    }
    // SAFETY: Given by the caller.
    let input = unsafe { CStr::from_ptr(path) };
    if input.is_empty() {
        set_errno(libc::ENOENT);
        return std::ptr::null_mut();
    }
    let out = match resolve(Path::new(OsStr::from_bytes(input.to_bytes()))) {
        Ok(p) => p.into_os_string().into_vec(),
        Err(code) => {
            set_errno(code);
            return std::ptr::null_mut();
        }
    };
    let max = libc::PATH_MAX as usize;
    if out.len() >= max {
        set_errno(libc::ENAMETOOLONG);
        return std::ptr::null_mut();
    }
    let dest = if resolved.is_null() {
        // SAFETY: The caller frees it with free(), as with musl's realpath.
        let p = unsafe { libc::malloc(out.len() + 1) } as *mut c_char;
        if p.is_null() {
            set_errno(libc::ENOMEM);
            return p;
        }
        p
    } else {
        resolved
    };
    // SAFETY: dest holds at least out.len() + 1 bytes.
    unsafe {
        std::ptr::copy_nonoverlapping(out.as_ptr() as *const c_char, dest, out.len());
        *dest.add(out.len()) = 0;
    }
    dest
}

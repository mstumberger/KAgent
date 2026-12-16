//! `kagentd pdf-unlock <libpdfium.so> <in.pdf> <out.pdf>` (ocr.md section 12.10): KAgent's own helper that opens a PDF with its
//! password and saves a copy without it, so that `lit` (which takes a password only on its command line) never needs one. The password
//! is read from standard input; nothing is printed but a word on failure. Started with an empty environment by the daemon.
//!
//! Exit codes: 0 the copy is saved, 10 the password is wrong, 11 the document is damaged or cannot be saved, 12 the library cannot be
//! used, 13 the arguments, the input or the output file.

use std::ffi::{c_char, c_int, c_ulong, c_void, CString};
use std::io::{Read, Write};

pub const WRONG: i32 = 10;
pub const DAMAGED: i32 = 11;
pub const LIBRARY: i32 = 12;
pub const USAGE: i32 = 13;

const RTLD_NOW: c_int = 2;
/// `FPDF_ERR_PASSWORD` of `fpdfview.h`.
const ERR_PASSWORD: c_ulong = 4;
/// `FPDF_REMOVE_SECURITY` of `fpdf_save.h`.
const REMOVE_SECURITY: c_ulong = 3;
/// A document is at most this large (ocr.md section 12.1).
const MAX_PDF: u64 = 40 * 1024 * 1024;
/// The unlocked copy is at most this large: a document that grows past it is refused as damaged.
pub const MAX_COPY: usize = 2 * MAX_PDF as usize;
/// The helper's address space: the document, its copy and the library, with room; a document that needs more is refused.
const MAX_MEMORY: u64 = 2 * 1024 * 1024 * 1024;

const RLIMIT_CORE: c_int = 4;
const RLIMIT_AS: c_int = 9;
const PR_SET_DUMPABLE: c_int = 4;

#[repr(C)]
struct RLimit {
    cur: u64,
    max: u64,
}

extern "C" {
    fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn setrlimit(resource: c_int, rlim: *const RLimit) -> c_int;
    fn prctl(option: c_int, arg2: c_ulong, arg3: c_ulong, arg4: c_ulong, arg5: c_ulong) -> c_int;
}

/// Before the password is read: no core file and no other process of the owner may read this one's memory (`ptrace`, `/proc/<pid>/mem`),
/// and the address space is capped. `false` when one of them could not be set: the helper then stops without reading the password.
fn harden() -> bool {
    // SAFETY: plain system calls with valid arguments.
    unsafe {
        setrlimit(RLIMIT_CORE, &RLimit { cur: 0, max: 0 }) == 0
            && prctl(PR_SET_DUMPABLE, 0, 0, 0, 0) == 0
            && setrlimit(RLIMIT_AS, &RLimit { cur: MAX_MEMORY, max: MAX_MEMORY }) == 0
    }
}

/// `FPDF_FILEWRITE` of `fpdf_save.h`, followed by where this helper collects the bytes.
#[repr(C)]
struct Writer {
    version: c_int,
    write_block: unsafe extern "C" fn(*mut Writer, *const c_void, c_ulong) -> c_int,
    out: *mut Vec<u8>,
}

unsafe extern "C" fn write_block(this: *mut Writer, data: *const c_void, size: c_ulong) -> c_int {
    // SAFETY: pdfium hands back the writer it was given and a block of `size` readable bytes.
    let out = unsafe { &mut *(*this).out };
    // Past the cap the save fails (0), before the block is read.
    if out.len().saturating_add(size as usize) > MAX_COPY {
        return 0;
    }
    if size > 0 {
        out.extend_from_slice(unsafe { std::slice::from_raw_parts(data as *const u8, size as usize) });
    }
    1
}

type Init = unsafe extern "C" fn();
type LoadMem = unsafe extern "C" fn(*const c_void, c_int, *const c_char) -> *mut c_void;
type LastError = unsafe extern "C" fn() -> c_ulong;
type SaveAsCopy = unsafe extern "C" fn(*mut c_void, *mut Writer, c_ulong) -> c_int;
type Close = unsafe extern "C" fn(*mut c_void);

/// A symbol of the library, as a function of type `F`.
unsafe fn symbol<F: Copy>(lib: *mut c_void, name: &str) -> Option<F> {
    let name = CString::new(name).ok()?;
    let p = unsafe { dlsym(lib, name.as_ptr()) };
    // SAFETY: the caller names the C signature of the symbol; a function pointer has the size of a data pointer here.
    (!p.is_null()).then(|| unsafe { std::mem::transmute_copy::<*mut c_void, F>(&p) })
}

/// Overwrite a buffer that held the password.
fn wipe(buf: &mut [u8]) {
    for b in buf.iter_mut() {
        // SAFETY: a valid, aligned, exclusive pointer into the buffer.
        unsafe { std::ptr::write_volatile(b, 0) };
    }
}

/// The helper's whole run; `args` are what follows `pdf-unlock`.
pub fn main(args: &[String]) -> i32 {
    let [lib, input, output] = args else {
        eprintln!("usage");
        return USAGE;
    };
    if !harden() {
        eprintln!("usage");
        return USAGE;
    }
    let mut password = Vec::new();
    if std::io::stdin().take(4096).read_to_end(&mut password).is_err() {
        return USAGE;
    }
    if password.last() == Some(&b'\n') {
        password.pop();
    }
    let code = unlock(lib, input, output, &mut password);
    wipe(&mut password);
    if code != 0 {
        eprintln!("{}", match code {
            WRONG => "wrong password",
            DAMAGED => "damaged",
            LIBRARY => "library",
            _ => "usage",
        });
    }
    code
}

/// One unlock: `password` (wiped by the caller) opens `input` with the pdfium at `lib`, and the copy without it goes to `output`.
pub(crate) fn unlock(lib: &str, input: &str, output: &str, password: &mut Vec<u8>) -> i32 {
    if password.contains(&0) {
        return USAGE;
    }
    let data = match std::fs::File::open(input).and_then(|f| {
        let mut buf = Vec::new();
        f.take(MAX_PDF + 1).read_to_end(&mut buf).map(|_| buf)
    }) {
        Ok(d) if (d.len() as u64) <= MAX_PDF => d,
        _ => return USAGE,
    };
    password.push(0);
    let Ok(lib_c) = CString::new(lib) else { return USAGE };
    // SAFETY: a C string; the library is the `libpdfium.so` that ships beside `lit`, loaded into this short-lived helper only.
    let handle = unsafe { dlopen(lib_c.as_ptr(), RTLD_NOW) };
    if handle.is_null() {
        return LIBRARY;
    }
    // SAFETY: each symbol is named with its C signature from `fpdfview.h` and `fpdf_save.h`.
    let symbols = unsafe {
        (
            symbol::<Init>(handle, "FPDF_InitLibrary"),
            symbol::<LoadMem>(handle, "FPDF_LoadMemDocument"),
            symbol::<LastError>(handle, "FPDF_GetLastError"),
            symbol::<SaveAsCopy>(handle, "FPDF_SaveAsCopy"),
            symbol::<Close>(handle, "FPDF_CloseDocument"),
        )
    };
    let (Some(init), Some(load), Some(last_error), Some(save), Some(close)) = symbols else {
        return LIBRARY;
    };
    let mut copy: Vec<u8> = Vec::new();
    // SAFETY: the pdfium calls as `fpdfview.h` and `fpdf_save.h` declare them; `data` and `password` (NUL-terminated) outlive them.
    static INIT: std::sync::Once = std::sync::Once::new();
    // SAFETY: as above; the library is set up once in a process.
    INIT.call_once(|| unsafe { init() });
    let saved = unsafe {
        let doc = load(data.as_ptr() as *const c_void, data.len() as c_int, password.as_ptr() as *const c_char);
        if doc.is_null() {
            return if last_error() == ERR_PASSWORD { WRONG } else { DAMAGED };
        }
        let mut writer = Writer { version: 1, write_block, out: &mut copy };
        let ok = save(doc, &mut writer, REMOVE_SECURITY);
        close(doc);
        ok != 0
    };
    if !saved || copy.is_empty() {
        return DAMAGED;
    }
    use std::os::unix::fs::OpenOptionsExt;
    let written = std::fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(output).and_then(|mut f| f.write_all(&copy));
    if written.is_err() {
        let _ = std::fs::remove_file(output);
        return USAGE;
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_past_the_cap_fails_the_save_before_its_block_is_read() {
        let mut out: Vec<u8> = Vec::new();
        let mut w = Writer { version: 1, write_block, out: &mut out };
        let byte = [7u8];
        // SAFETY: the block is one byte; the call with the larger size must return before reading it.
        unsafe {
            assert_eq!(write_block(&mut w, byte.as_ptr() as *const c_void, 1), 1);
            assert_eq!(write_block(&mut w, byte.as_ptr() as *const c_void, MAX_COPY as c_ulong), 0);
        }
        assert_eq!(out, [7]);
    }
}

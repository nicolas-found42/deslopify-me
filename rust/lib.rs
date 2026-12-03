pub mod arguments;
pub mod battery;
pub mod bench;
pub mod calibration;
pub mod chains;
pub mod cli;
pub mod clipboard;
pub mod corpus_floors;
pub mod deslop;
pub mod engine;
pub mod json;
pub mod observe;
pub mod preservation;
pub mod providers;
pub mod runner;
pub mod spec;
pub mod ui;
pub mod units;

#[cfg(test)]
mod native_receipt_integration;

use std::path::{Path, PathBuf};

pub(crate) fn home_dir() -> Option<PathBuf> {
    match std::env::var_os("HOME") {
        Some(value) if value.is_empty() => Some(PathBuf::from("/")),
        Some(value) => Some(PathBuf::from(value)),
        None => std::env::home_dir(),
    }
}

pub(crate) fn expand_home(path: &Path) -> Result<PathBuf, String> {
    use std::{
        ffi::{CStr, CString, OsStr},
        mem::MaybeUninit,
        os::unix::ffi::OsStrExt,
        path::Component,
    };
    let mut parts = path
        .components()
        .skip_while(|part| *part == Component::CurDir);
    let Some(Component::Normal(first)) = parts.next() else {
        return Ok(path.to_owned());
    };
    let Some(user) = first.as_bytes().strip_prefix(b"~") else {
        return Ok(path.to_owned());
    };
    let missing = || "Could not determine home directory.".to_owned();
    let mut home = if user.is_empty() {
        home_dir().ok_or_else(missing)?
    } else {
        let name = CString::new(user).map_err(|_| missing())?;
        let mut scratch = vec![0u8; 4096];
        loop {
            let mut record = MaybeUninit::<libc::passwd>::uninit();
            let mut found = std::ptr::null_mut();
            // getpwnam_r fills record and stores its strings in scratch. Copy
            // the home directory before releasing either buffer.
            let error = unsafe {
                libc::getpwnam_r(
                    name.as_ptr(),
                    record.as_mut_ptr(),
                    scratch.as_mut_ptr().cast(),
                    scratch.len(),
                    &mut found,
                )
            };
            if error == libc::ERANGE {
                scratch.resize(scratch.len() * 2, 0);
                continue;
            }
            if error != 0 || found.is_null() {
                return Err(missing());
            }
            let directory = unsafe { CStr::from_ptr((*found).pw_dir) };
            break PathBuf::from(OsStr::from_bytes(directory.to_bytes()));
        }
    };
    home.extend(parts);
    Ok(home)
}

pub fn is_checkout() -> bool {
    std::env::args_os()
        .next()
        .is_some_and(|name| Path::new(&name).extension().is_some_and(|s| s == "py"))
}

pub fn workspace() -> PathBuf {
    if is_checkout() {
        std::env::args_os()
            .next()
            .and_then(|s| PathBuf::from(s).parent().map(Path::to_owned))
            .and_then(|p| p.canonicalize().ok())
            .unwrap_or_else(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")))
    } else {
        std::env::current_dir().expect("current working directory")
    }
}

pub fn battery_path() -> PathBuf {
    let root = if is_checkout() {
        workspace()
    } else {
        installation_root()
    };
    root.join("src/policy/resources/battery_deslop.json")
}

pub(crate) fn installation_root() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent()?.parent().map(Path::to_owned))
        .unwrap_or_default()
}

/// pathlib's spelling for display and file operations. A double leading slash
/// is significant on POSIX, and parent directory components can name symlinks.
pub fn path_string(raw: &str) -> String {
    let absolute = raw.starts_with('/');
    let prefix = if raw.starts_with("//") && !raw.starts_with("///") {
        "//"
    } else if absolute {
        "/"
    } else {
        ""
    };
    let parts = raw
        .split('/')
        .filter(|s| !s.is_empty() && *s != ".")
        .collect::<Vec<_>>()
        .join("/");
    if prefix.is_empty() && parts.is_empty() {
        ".".to_owned()
    } else {
        format!("{prefix}{parts}")
    }
}

pub fn main_for(name: &str) -> i32 {
    // The observer only needs the policy when it renders parameter labels.
    if name != "observe"
        && let Err(error) = battery::active_policy()
    {
        crate::arguments::print_stderr(format_args!("Invalid acceptance policy: {error}"));
        return 1;
    }
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arguments::from_os(&arg))
        .collect();
    let status = match name {
        "deslop" => deslop::run(&args),
        "observe" => observe::run(&args),
        "bench" => bench::run(&args),
        "calibration" => calibration::run(&args),
        "make_battery" => battery::make_main(&args, &workspace()),
        "corpus_floors" => corpus_floors::run(&args),
        _ => unreachable!("unknown compiled entry point"),
    };
    arguments::flush_command_output(status)
}

pub fn command_name() -> &'static str {
    if is_checkout() {
        "uv run deslop.py"
    } else {
        "deslop"
    }
}

pub fn os_reason(error: &std::io::Error) -> String {
    let text = error.to_string();
    text.rsplit_once(" (os error ")
        .map_or_else(|| text.clone(), |(s, _)| s.into())
}

/// The UTF-8 error format used by the original plain-text file reader.
pub(crate) fn decode_error(bytes: &[u8], error: std::str::Utf8Error) -> String {
    let start = error.valid_up_to();
    let first = bytes[start];
    let length = error.error_len().unwrap_or(bytes.len() - start);
    let reason = match (error.error_len(), first) {
        (None, _) => "unexpected end of data",
        (Some(_), 0xc2..=0xf4) => "invalid continuation byte",
        _ => "invalid start byte",
    };
    let where_ = if length == 1 {
        format!("byte 0x{first:02x} in position {start}")
    } else {
        format!("bytes in position {start}-{}", start + length - 1)
    };
    format!("'utf-8' codec can't decode {where_}: {reason}")
}

pub fn file_error(error: &std::io::Error, path: &str) -> String {
    if let Some(code) = error.raw_os_error() {
        format!(
            "[Errno {code}] {}: {}",
            os_reason(error),
            cli::repr_arg(path)
        )
    } else {
        os_reason(error)
    }
}

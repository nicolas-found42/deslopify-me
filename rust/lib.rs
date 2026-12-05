/// Compile each fixed pattern once, on first use.
macro_rules! regexes {
    ($($name:ident = $pattern:literal;)*) => { $(
        static $name: std::sync::LazyLock<regex::Regex> =
            std::sync::LazyLock::new(|| regex::Regex::new($pattern).expect("valid static regex"));
    )* };
}
pub(crate) use regexes;

/// Declare option fields alongside their defaults.
macro_rules! struct_defaults {
    (
        $(#[$attr:meta])* pub struct $name:ident $(<$lt:lifetime>)? {
            $($(#[$doc:meta])* $field:ident: $ty:ty = $value:expr;)*
        }
    ) => {
        $(#[$attr])*
        pub struct $name $(<$lt>)? {
            $($(#[$doc])* pub $field: $ty,)*
        }

        impl $(<$lt>)? Default for $name $(<$lt>)? {
            fn default() -> Self {
                Self { $($field: $value,)* }
            }
        }
    };
}
pub(crate) use struct_defaults;

pub mod api;
pub mod arguments;
pub mod battery;
pub mod bench;
pub mod calibration;
pub mod chains;
pub mod cli;
pub mod clipboard;
pub mod corpus_floors;
pub mod desktop;
pub mod deslop;
pub mod engine;
pub mod json;
mod math;
pub mod observe;
mod output;
mod payload;
pub mod preservation;
pub mod providers;
pub mod runner;
pub mod spec;
pub(crate) mod terminal;
pub mod units;

#[cfg(any(test, feature = "parity-fixtures"))]
#[doc(hidden)]
pub mod native_receipt_integration;

#[cfg(any(test, feature = "parity-fixtures"))]
#[path = "../tests/support/mod.rs"]
mod test_support;

use std::path::{Path, PathBuf};

/// Normalize universal newlines when importing text from files or the clipboard.
pub(crate) fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

pub(crate) fn home_dir() -> Option<PathBuf> {
    match std::env::var_os("HOME") {
        Some(value) if value.is_empty() => Some(PathBuf::from("/")),
        Some(value) => Some(PathBuf::from(value)),
        None => std::env::home_dir(),
    }
}

pub(crate) fn wall_time() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs_f64()
}

pub fn workspace() -> PathBuf {
    std::env::current_dir().expect("current working directory")
}

pub fn battery_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent()?.parent().map(Path::to_owned))
        .unwrap_or_default()
        .join("src/policy/resources/battery_deslop.json")
}

/// Normalize a POSIX path for display and file operations. A double leading slash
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

/// Define a binary entry point that exits with the selected command's status.
#[doc(hidden)]
#[macro_export]
macro_rules! command_main {
    ($name:literal) => {
        fn main() {
            ::std::process::exit($crate::main_for($name));
        }
    };
}

pub fn main_for(name: &str) -> i32 {
    // The observer and Studio validate the policy when their operation needs it.
    if !matches!(name, "observe" | "deslop")
        && let Err(error) = battery::active_policy()
    {
        output::print_stderr(format_args!("Invalid acceptance policy: {error}"));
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
    output::finish_command(status)
}

pub fn command_name() -> &'static str {
    "deslop"
}

pub fn os_reason(error: &std::io::Error) -> String {
    let text = error.to_string();
    text.rsplit_once(" (os error ")
        .map_or_else(|| text.clone(), |(s, _)| s.into())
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

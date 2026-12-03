//! Delivery rules for command-line text, diagnostics and reports.
use crate::arguments;
use std::{
    borrow::Cow,
    env,
    ffi::{CStr, CString},
    fmt::Arguments,
    io::{self, IsTerminal, Write},
    sync::LazyLock,
};

thread_local! {
    static COMMAND_OUTPUT: std::cell::RefCell<io::BufWriter<io::Stdout>> =
        std::cell::RefCell::new(io::BufWriter::with_capacity(128 * 1024, io::stdout()));
}

enum Delivery {
    Buffered,
    Immediate,
    Flush,
}

fn write_stdout(bytes: &[u8], delivery: Delivery) -> io::Result<()> {
    if matches!(delivery, Delivery::Buffered) && !io::stdout().is_terminal() {
        return COMMAND_OUTPUT.with_borrow_mut(|out| out.write_all(bytes));
    }
    let mut out = io::stdout().lock();
    out.write_all(bytes)?;
    if matches!(delivery, Delivery::Flush) {
        out.flush()?;
    }
    Ok(())
}

fn locale_bytes(text: &str) -> io::Result<Cow<'_, [u8]>> {
    STREAM_STYLE.stdout_bytes(text).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "Cannot write standard output with the locale encoding.",
        )
    })
}

/// Restore bytes in output carrying POSIX arguments or paths.
pub fn print_paths(args: Arguments<'_>) -> io::Result<()> {
    write_stdout(&arguments::encode(&args.to_string()), Delivery::Buffered)
}

pub(crate) fn print_line(args: Arguments<'_>) -> Result<(), String> {
    let mut line = args.to_string();
    line.push('\n');
    write_stdout(line.as_bytes(), Delivery::Buffered).map_err(|error| error.to_string())
}

pub(crate) fn write_report(text: &str) -> io::Result<()> {
    write_stdout(&arguments::encode(text), Delivery::Immediate)
}

pub(crate) fn write_edit(text: &str) -> io::Result<()> {
    write_stdout(&locale_bytes(text)?, Delivery::Immediate)
}

pub(crate) fn print_progress(args: Arguments<'_>) {
    println!("{args}");
    let _ = io::stdout().flush();
}

pub(crate) fn print_stderr(args: Arguments<'_>) {
    let _ = writeln!(io::stderr().lock(), "{args}");
}

pub(crate) fn print_argument_stderr(args: Arguments<'_>) {
    print_stderr(format_args!(
        "{}",
        arguments::backslash_replace(&args.to_string())
    ));
}

pub(crate) fn print_stdio_stderr(text: &str) {
    let line = format!("{}\n", arguments::backslash_replace(text));
    let bytes = STREAM_STYLE
        .stderr_bytes(&line)
        .unwrap_or(Cow::Borrowed(line.as_bytes()));
    let _ = io::stderr().lock().write_all(&bytes);
}

pub(crate) fn finish_help(text: &str) -> i32 {
    flush_status(write_stdout(text.as_bytes(), Delivery::Flush), 0)
}

pub(crate) fn finish_check(text: &str, status: i32) -> i32 {
    match locale_bytes(text) {
        Ok(bytes) => flush_status(write_stdout(&bytes, Delivery::Flush), status),
        Err(error) => {
            print_stdio_stderr(&error.to_string());
            1
        }
    }
}

pub(crate) fn finish_command(status: i32) -> i32 {
    flush_status(COMMAND_OUTPUT.with_borrow_mut(Write::flush), status)
}

pub(crate) fn finish_observer(result: io::Result<()>) -> i32 {
    match result {
        Ok(()) => 0,
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => 1,
        Err(error) => {
            print_stderr(format_args!("deslop-observe: {error}"));
            1
        }
    }
}

fn flush_status(result: io::Result<()>, status: i32) -> i32 {
    match result {
        Ok(()) => status,
        Err(error) => {
            print_stderr(format_args!(
                "Cannot flush standard output: {}",
                crate::os_reason(&error)
            ));
            120
        }
    }
}

pub(crate) struct InputText {
    pub(crate) value: String,
    pub(crate) invalid_utf8_at: Option<usize>,
}

pub(crate) fn decode_stdin(bytes: &[u8], offline: bool) -> Result<InputText, ()> {
    STREAM_STYLE.decode(bytes, offline)
}

static STREAM_STYLE: LazyLock<Stdio> = LazyLock::new(Stdio::current);

enum Codec {
    Utf8,
    Locale(CString),
}

struct Stdio {
    codec: Codec,
    preserve_input_bytes: bool,
}

impl Stdio {
    fn current() -> Self {
        let locale = ["LC_ALL", "LC_CTYPE", "LANG"]
            .iter()
            .find_map(|name| env::var(name).ok().filter(|value| !value.is_empty()))
            .unwrap_or_else(|| "C".into());
        let codeset = locale_codeset(&locale);
        let preserve_input_bytes = codeset.is_none()
            || matches!(
                locale.as_str(),
                "C" | "POSIX" | "C.UTF-8" | "C.utf8" | "UTF-8"
            );
        let codec = if preserve_input_bytes {
            Codec::Utf8
        } else {
            match codeset {
                Some(name) if name.eq_ignore_ascii_case("UTF-8") => Codec::Utf8,
                Some(name) => CString::new(name).map_or(Codec::Utf8, Codec::Locale),
                None => Codec::Utf8,
            }
        };
        Self {
            codec,
            preserve_input_bytes,
        }
    }

    fn decode(&self, bytes: &[u8], offline: bool) -> Result<InputText, ()> {
        let bytes = match &self.codec {
            Codec::Utf8 => Cow::Borrowed(bytes),
            Codec::Locale(codeset) => {
                Cow::Owned(convert(bytes, c"UTF-8", codeset, false).ok_or(())?)
            }
        };
        let text = std::str::from_utf8(&bytes);
        let invalid_utf8_at = text.err().map(|error| error.valid_up_to());
        let value = match text {
            Ok(text) if !offline => text.to_owned(),
            Ok(_) => arguments::decode(&bytes),
            Err(_) if self.preserve_input_bytes => arguments::decode(&bytes),
            Err(_) => return Err(()),
        };
        Ok(InputText {
            value,
            invalid_utf8_at,
        })
    }

    fn stdout_bytes<'a>(&self, text: &'a str) -> Option<Cow<'a, [u8]>> {
        self.encode(text, false)
    }

    fn stderr_bytes<'a>(&self, text: &'a str) -> Option<Cow<'a, [u8]>> {
        self.encode(text, true)
    }

    fn encode<'a>(&self, text: &'a str, escape_invalid: bool) -> Option<Cow<'a, [u8]>> {
        match &self.codec {
            Codec::Utf8 => Some(Cow::Borrowed(text.as_bytes())),
            Codec::Locale(codeset) => Some(Cow::Owned(convert(
                text.as_bytes(),
                codeset,
                c"UTF-8",
                escape_invalid,
            )?)),
        }
    }
}

fn convert(mut input: &[u8], to: &CStr, from: &CStr, escape_invalid: bool) -> Option<Vec<u8>> {
    let conversion = Conversion::new(to, from)?;
    let mut bytes = Vec::with_capacity(input.len());
    let mut buffer = [0; 4096];
    while !input.is_empty() {
        let step = conversion.step(input, &mut buffer);
        bytes.extend_from_slice(&buffer[..step.written]);
        input = &input[step.consumed..];
        match step.failure {
            None | Some(libc::E2BIG) => {}
            Some(libc::EILSEQ) if escape_invalid => {
                let ch = std::str::from_utf8(input).ok()?.chars().next()?;
                let code = ch as u32;
                let escaped = match code {
                    0..=0xff => format!(r"\x{code:02x}"),
                    0x100..=0xffff => format!(r"\u{code:04x}"),
                    _ => format!(r"\U{code:08x}"),
                };
                let step = conversion.step(escaped.as_bytes(), &mut buffer);
                if step.failure.is_some() {
                    return None;
                }
                bytes.extend_from_slice(&buffer[..step.written]);
                input = &input[ch.len_utf8()..];
            }
            _ => return None,
        }
    }
    bytes.extend(conversion.finish().ok()?);
    Some(bytes)
}

fn locale_codeset(name: &str) -> Option<String> {
    unsafe extern "C" {
        fn nl_langinfo_l(item: libc::nl_item, locale: libc::locale_t) -> *mut libc::c_char;
    }
    let name = CString::new(name).ok()?;
    // A temporary locale avoids changing process-wide settings or other threads.
    let locale =
        unsafe { libc::newlocale(libc::LC_CTYPE_MASK, name.as_ptr(), std::ptr::null_mut()) };
    if locale.is_null() {
        return None;
    }
    let codeset = unsafe { nl_langinfo_l(libc::CODESET, locale) };
    let value = if codeset.is_null() {
        None
    } else {
        unsafe { CStr::from_ptr(codeset) }
            .to_str()
            .ok()
            .map(str::to_owned)
    };
    unsafe {
        libc::freelocale(locale);
    }
    value
}

struct Conversion(libc::iconv_t);

struct Step {
    consumed: usize,
    written: usize,
    failure: Option<libc::c_int>,
}

// Darwin exposes these through libiconv; Linux exposes the same POSIX API
// through libc. The locale determines whether this conversion is needed.
#[allow(deprecated)]
impl Conversion {
    fn new(to: &CStr, from: &CStr) -> Option<Self> {
        let descriptor = unsafe { libc::iconv_open(to.as_ptr(), from.as_ptr()) };
        (descriptor as isize != -1).then(|| Self(descriptor))
    }

    fn step(&self, input: &[u8], output: &mut [u8]) -> Step {
        let mut input_left = input.len();
        let mut output_left = output.len();
        let mut source = input.as_ptr().cast_mut().cast();
        let mut destination = output.as_mut_ptr().cast();
        // iconv advances both pointers and their lengths within the supplied
        // slices; it never changes the bytes behind the input pointer.
        let result = unsafe {
            libc::iconv(
                self.0,
                &mut source,
                &mut input_left,
                &mut destination,
                &mut output_left,
            )
        };
        let failure = (result == usize::MAX).then(|| {
            io::Error::last_os_error()
                .raw_os_error()
                .unwrap_or(libc::EIO)
        });
        Step {
            consumed: input.len() - input_left,
            written: output.len() - output_left,
            failure,
        }
    }

    fn finish(&self) -> Result<Vec<u8>, ()> {
        let mut output = [0_u8; 32];
        let mut output_left = output.len();
        let mut destination = output.as_mut_ptr().cast();
        // A null source flushes any final shift sequence.
        let result = unsafe {
            libc::iconv(
                self.0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut destination,
                &mut output_left,
            )
        };
        if result == usize::MAX {
            return Err(());
        }
        Ok(output[..output.len() - output_left].to_vec())
    }
}

#[allow(deprecated)]
impl Drop for Conversion {
    fn drop(&mut self) {
        unsafe {
            libc::iconv_close(self.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invalid_input_bytes_remain_available_for_offline_comparison() {
        let stream = Stdio {
            codec: Codec::Utf8,
            preserve_input_bytes: true,
        };
        let bytes = b"caf\xc3\xa9\xff";
        let input = stream.decode(bytes, true).unwrap();
        assert_eq!(input.invalid_utf8_at, Some(5));
        assert_eq!(arguments::encode(&input.value).as_ref(), bytes);
    }

    #[test]
    fn locale_output_rejects_unrepresentable_text_but_diagnostics_escape_it() {
        let stream = Stdio {
            codec: Codec::Locale(c"ISO-8859-1".to_owned()),
            preserve_input_bytes: false,
        };
        let input = stream.decode(b"caf\xe9", false).unwrap();
        assert_eq!(input.value, "café");
        assert!(stream.stdout_bytes("café 😀").is_none());
        assert_eq!(
            stream.stderr_bytes("café 😀").unwrap().as_ref(),
            b"caf\xe9 \\U0001f600"
        );
    }
}

use super::InputText;
use crate::arguments::{self, Character};
use std::env;
use std::ffi::{CStr, CString};
use std::fmt::Write as _;
use std::io;

mod utf7;

const UTF8_BOM: &[u8] = b"\xef\xbb\xbf";
const WINDOWS_1252: [Option<char>; 32] = [
    Some('€'),
    None,
    Some('‚'),
    Some('ƒ'),
    Some('„'),
    Some('…'),
    Some('†'),
    Some('‡'),
    Some('ˆ'),
    Some('‰'),
    Some('Š'),
    Some('‹'),
    Some('Œ'),
    None,
    Some('Ž'),
    None,
    None,
    Some('‘'),
    Some('’'),
    Some('“'),
    Some('”'),
    Some('•'),
    Some('–'),
    Some('—'),
    Some('˜'),
    Some('™'),
    Some('š'),
    Some('›'),
    Some('œ'),
    None,
    Some('ž'),
    Some('Ÿ'),
];

#[derive(Clone, Copy, Eq, PartialEq)]
enum Errors {
    Strict,
    Replace,
    Ignore,
    Backslash,
    Surrogateescape,
}

#[derive(Clone, Copy)]
enum Endian {
    Little,
    Big,
}

impl Endian {
    const NATIVE: Self = if cfg!(target_endian = "little") {
        Self::Little
    } else {
        Self::Big
    };

    fn u16(self, bytes: [u8; 2]) -> u16 {
        match self {
            Self::Little => u16::from_le_bytes(bytes),
            Self::Big => u16::from_be_bytes(bytes),
        }
    }

    fn u32(self, bytes: [u8; 4]) -> u32 {
        match self {
            Self::Little => u32::from_le_bytes(bytes),
            Self::Big => u32::from_be_bytes(bytes),
        }
    }

    fn write_u16(self, value: u16) -> [u8; 2] {
        match self {
            Self::Little => value.to_le_bytes(),
            Self::Big => value.to_be_bytes(),
        }
    }

    fn write_u32(self, value: u32) -> [u8; 4] {
        match self {
            Self::Little => value.to_le_bytes(),
            Self::Big => value.to_be_bytes(),
        }
    }
}

enum Codec {
    Utf7,
    Utf8 { signature: bool },
    Utf16(Option<Endian>),
    Utf32(Option<Endian>),
    Ascii,
    Latin1,
    Windows1252,
    Posix(CString),
    Unknown,
}

pub(super) struct Stdio {
    codec: Codec,
    errors: Errors,
}

impl Stdio {
    pub(super) fn current() -> Self {
        let checkout = crate::is_checkout();
        let spec = checkout
            .then(|| env::var("PYTHONIOENCODING").ok())
            .flatten();
        Self::from_spec(
            spec.as_deref().unwrap_or_default(),
            locale_defaults(checkout),
        )
    }

    fn from_spec(spec: &str, defaults: Self) -> Self {
        let (name, handler) = spec.split_once(':').unwrap_or((spec, ""));
        let errors = match (name, handler) {
            ("", "") => defaults.errors,
            (_, "surrogateescape") => Errors::Surrogateescape,
            (_, "replace") => Errors::Replace,
            (_, "ignore") => Errors::Ignore,
            (_, "backslashreplace") => Errors::Backslash,
            _ => Errors::Strict,
        };
        let codec = if name.is_empty() {
            defaults.codec
        } else {
            Codec::from_name(name)
        };
        Self { codec, errors }
    }

    pub(super) fn decode(&self, bytes: &[u8], offline: bool) -> Result<InputText, ()> {
        let mut output = Decoder {
            value: String::with_capacity(bytes.len()),
            mode: self.errors,
            escape_literals: offline
                || self.errors == Errors::Surrogateescape
                || matches!(self.codec, Codec::Utf7),
            has_surrogates: false,
        };
        match &self.codec {
            Codec::Utf7 => utf7::decode(bytes, &mut output)?,
            Codec::Utf8 { signature } => {
                let bytes = if *signature {
                    if UTF8_BOM.starts_with(bytes) {
                        &[]
                    } else {
                        bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes)
                    }
                } else {
                    bytes
                };
                output.utf8(bytes)?;
            }
            Codec::Utf16(endian) => {
                let (endian, bytes) = input_endian(*endian, bytes, b"\xff\xfe", b"\xfe\xff")?;
                output.utf16(bytes, endian)?;
            }
            Codec::Utf32(endian) => {
                let (endian, bytes) =
                    input_endian(*endian, bytes, b"\xff\xfe\x00\x00", b"\x00\x00\xfe\xff")?;
                output.utf32(bytes, endian)?;
            }
            Codec::Ascii | Codec::Latin1 | Codec::Windows1252 => {
                for byte in bytes {
                    if let Some(ch) = self.codec.decode_byte(*byte) {
                        output.character(ch);
                    } else {
                        output.invalid(std::slice::from_ref(byte))?;
                    }
                }
            }
            Codec::Posix(name) => output.posix(bytes, name)?,
            Codec::Unknown => return Err(()),
        }
        if !offline
            && output.escape_literals
            && !output.has_surrogates
            && output.value.contains('\u{ffff}')
        {
            output.value = String::from_utf8(arguments::encode(&output.value).into_owned())
                .expect("UTF-8 text without surrogates");
        }
        Ok(InputText {
            value: output.value,
            has_surrogates: output.has_surrogates,
        })
    }

    pub(super) fn stdout_bytes(
        &self,
        text: &str,
        first: bool,
        argument_text: bool,
    ) -> Option<Vec<u8>> {
        if !argument_text || !text.contains('\u{ffff}') {
            return self.encode(text, libc::STDOUT_FILENO, self.errors, first);
        }
        if matches!(self.codec, Codec::Utf7) {
            return Some(utf7::encode_characters(arguments::characters(text)));
        }
        let mut first = first;
        let mut output = Vec::new();
        let mut valid = String::new();
        for ch in arguments::characters(text) {
            match ch {
                Character::Text(ch) => valid.push(ch),
                Character::Surrogate(unit) => match self.errors {
                    Errors::Strict => return None,
                    Errors::Ignore => {}
                    Errors::Replace => valid.push('?'),
                    Errors::Backslash => write!(valid, r"\u{unit:04x}").unwrap(),
                    Errors::Surrogateescape => {
                        if matches!(self.codec, Codec::Utf16(_) | Codec::Utf32(_)) {
                            return None;
                        }
                        let byte = arguments::surrogate_byte(unit)?;
                        output.extend(self.encode(
                            &valid,
                            libc::STDOUT_FILENO,
                            self.errors,
                            first,
                        )?);
                        output.push(byte);
                        valid.clear();
                        first = false;
                    }
                },
            }
        }
        output.extend(self.encode(&valid, libc::STDOUT_FILENO, self.errors, first)?);
        Some(output)
    }

    pub(super) fn stderr_bytes(
        &self,
        text: &str,
        first: bool,
        argument_text: bool,
    ) -> Option<Vec<u8>> {
        if argument_text {
            if matches!(self.codec, Codec::Utf7) {
                return Some(utf7::encode_characters(arguments::characters(text)));
            }
            let text = arguments::backslash_replace(text);
            return self.encode(&text, libc::STDERR_FILENO, Errors::Backslash, first);
        }
        self.encode(text, libc::STDERR_FILENO, Errors::Backslash, first)
    }

    pub(super) fn plain_utf8(&self) -> bool {
        matches!(self.codec, Codec::Utf8 { signature: false })
    }

    fn encode(&self, text: &str, fd: libc::c_int, errors: Errors, first: bool) -> Option<Vec<u8>> {
        let mut bytes = Vec::with_capacity(text.len());
        match &self.codec {
            Codec::Utf7 => return Some(utf7::encode(text)),
            Codec::Utf8 { signature } => {
                if *signature && first && stream_offset(fd).is_none_or(|position| position == 0) {
                    bytes.extend_from_slice(UTF8_BOM);
                }
                bytes.extend_from_slice(text.as_bytes());
            }
            Codec::Utf16(endian) => {
                let actual = endian.unwrap_or(Endian::NATIVE);
                if endian.is_none() && first && stream_offset(fd) == Some(0) {
                    bytes.extend_from_slice(&actual.write_u16(0xfeff));
                }
                for unit in text.encode_utf16() {
                    bytes.extend_from_slice(&actual.write_u16(unit));
                }
            }
            Codec::Utf32(endian) => {
                let actual = endian.unwrap_or(Endian::NATIVE);
                if endian.is_none() && first && stream_offset(fd) == Some(0) {
                    bytes.extend_from_slice(&actual.write_u32(0xfeff));
                }
                for ch in text.chars() {
                    bytes.extend_from_slice(&actual.write_u32(u32::from(ch)));
                }
            }
            Codec::Ascii | Codec::Latin1 | Codec::Windows1252 => {
                for ch in text.chars() {
                    if let Some(byte) = self.codec.encode_byte(ch) {
                        bytes.push(byte);
                    } else {
                        unencodable(&mut bytes, ch, errors)?;
                    }
                }
            }
            Codec::Posix(name) => {
                let conversion = Conversion::new(name, c"UTF-8")?;
                let mut rest = text.as_bytes();
                let mut buffer = [0; 4096];
                while !rest.is_empty() {
                    let step = conversion.step(rest, &mut buffer);
                    bytes.extend_from_slice(&buffer[..step.written]);
                    rest = &rest[step.consumed..];
                    match step.failure {
                        None | Some(libc::E2BIG) => {}
                        Some(libc::EILSEQ) => {
                            let ch = std::str::from_utf8(rest).ok()?.chars().next()?;
                            let mut replacement = Vec::new();
                            unencodable(&mut replacement, ch, errors)?;
                            if !replacement.is_empty() {
                                // Let iconv emit any shift back to ASCII before
                                // writing the replacement and resume in its new state.
                                let step = conversion.step(&replacement, &mut buffer);
                                if step.failure.is_some() {
                                    return None;
                                }
                                bytes.extend_from_slice(&buffer[..step.written]);
                            }
                            rest = &rest[ch.len_utf8()..];
                        }
                        _ => return None,
                    }
                }
                bytes.extend(conversion.finish().ok()?);
            }
            Codec::Unknown => bytes.extend_from_slice(text.as_bytes()),
        }
        Some(bytes)
    }
}

impl Codec {
    fn from_name(name: &str) -> Self {
        let name = name.trim();
        let compact: String = name
            .bytes()
            .filter(u8::is_ascii_alphanumeric)
            .map(|byte| char::from(byte.to_ascii_lowercase()))
            .collect();
        match compact.as_str() {
            "" if name.is_empty() => Self::Utf8 { signature: false },
            "utf7" | "u7" | "unicode11utf7" => Self::Utf7,
            "utf8" | "u8" | "utf" | "utf8ucs2" | "utf8ucs4" | "cp65001" => {
                Self::Utf8 { signature: false }
            }
            "utf8sig" => Self::Utf8 { signature: true },
            "utf16" | "u16" => Self::Utf16(None),
            "utf16le" | "unicodelittleunmarked" => Self::Utf16(Some(Endian::Little)),
            "utf16be" | "unicodebigunmarked" => Self::Utf16(Some(Endian::Big)),
            "utf32" | "u32" => Self::Utf32(None),
            "utf32le" => Self::Utf32(Some(Endian::Little)),
            "utf32be" => Self::Utf32(Some(Endian::Big)),
            "ascii" | "646" | "us" | "usascii" | "ansix341968" | "ansix341986" | "cp367"
            | "csascii" | "ibm367" | "iso646us" | "isoi646irv" | "isoir6" => Self::Ascii,
            "latin1" | "latin" | "l1" | "iso88591" | "iso8859" | "isoir100" | "cp819"
            | "ibm819" | "csisolatin1" => Self::Latin1,
            "cp1252" | "windows1252" => Self::Windows1252,
            _ if name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_. ".contains(&byte)) =>
            {
                let alias = match compact.as_str() {
                    "macroman" | "macintosh" => "MACINTOSH".into(),
                    "shiftjis" | "sjis" => "SHIFT_JIS".into(),
                    "eucjp" => "EUC-JP".into(),
                    "iso2022jp" => "ISO-2022-JP".into(),
                    "euckr" => "EUC-KR".into(),
                    "latin9" | "l9" => "ISO-8859-15".into(),
                    name if name.starts_with("iso8859") && name.len() > 7 => {
                        format!("ISO-8859-{}", &name[7..])
                    }
                    name if name.starts_with("windows") && name.len() > 7 => {
                        format!("CP{}", &name[7..])
                    }
                    _ => name.replace('_', "-"),
                };
                CString::new(alias).map_or(Self::Unknown, Self::Posix)
            }
            _ => Self::Unknown,
        }
    }

    fn decode_byte(&self, byte: u8) -> Option<char> {
        match self {
            Self::Ascii if !byte.is_ascii() => None,
            Self::Windows1252 if (0x80..0xa0).contains(&byte) => {
                WINDOWS_1252[(byte - 0x80) as usize]
            }
            _ => Some(char::from(byte)),
        }
    }

    fn encode_byte(&self, ch: char) -> Option<u8> {
        match self {
            Self::Ascii => u8::try_from(ch).ok().filter(u8::is_ascii),
            Self::Windows1252 if !ch.is_ascii() && !(0xa0..=0xff).contains(&u32::from(ch)) => {
                WINDOWS_1252
                    .iter()
                    .position(|value| *value == Some(ch))
                    .map(|index| 0x80 + index as u8)
            }
            _ => u8::try_from(ch).ok(),
        }
    }
}

fn stream_offset(fd: libc::c_int) -> Option<libc::off_t> {
    // Python's optimized UTF-16/32 writers emit a BOM only at offset zero on seekable streams.
    let offset = unsafe { libc::lseek(fd, 0, libc::SEEK_CUR) };
    (offset >= 0).then_some(offset)
}

fn locale_defaults(checkout: bool) -> Stdio {
    let selected = ["LC_ALL", "LC_CTYPE", "LANG"]
        .iter()
        .find_map(|name| env::var(name).ok().filter(|value| !value.is_empty()))
        .unwrap_or_else(|| "C".into());
    let codeset = locale_codeset(&selected);
    let c_locale = matches!(selected.as_str(), "C" | "POSIX") || codeset.is_none();
    let coercion_target = matches!(selected.as_str(), "C.UTF-8" | "C.utf8" | "UTF-8");
    let forced_utf8 = checkout.then(|| env::var("PYTHONUTF8").ok()).flatten();
    let can_coerce = || {
        env::var_os("LC_ALL").is_none_or(|value| value.is_empty())
            && env::var("PYTHONCOERCECLOCALE").as_deref() != Ok("0")
            && ["C.UTF-8", "C.utf8", "UTF-8"]
                .iter()
                .any(|locale| locale_codeset(locale).is_some())
    };
    let codec = if forced_utf8.as_deref() == Some("1") {
        Codec::Utf8 { signature: false }
    } else if c_locale {
        if forced_utf8.as_deref() != Some("0") || can_coerce() {
            Codec::Utf8 { signature: false }
        } else {
            Codec::Ascii
        }
    } else {
        Codec::from_name(codeset.as_deref().expect("available locale"))
    };
    let errors = if c_locale || coercion_target || forced_utf8.as_deref() == Some("1") {
        Errors::Surrogateescape
    } else {
        Errors::Strict
    };
    Stdio { codec, errors }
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

fn unencodable(output: &mut Vec<u8>, ch: char, mode: Errors) -> Option<()> {
    match mode {
        Errors::Ignore => {}
        Errors::Replace => output.push(b'?'),
        Errors::Backslash => {
            let code = u32::from(ch);
            let escaped = match code {
                0..=0xff => format!("\\x{code:02x}"),
                0x100..=0xffff => format!("\\u{code:04x}"),
                _ => format!("\\U{code:08x}"),
            };
            output.extend_from_slice(escaped.as_bytes());
        }
        Errors::Strict | Errors::Surrogateescape => return None,
    }
    Some(())
}

fn input_endian<'a>(
    order: Option<Endian>,
    bytes: &'a [u8],
    little_bom: &[u8],
    big_bom: &[u8],
) -> Result<(Endian, &'a [u8]), ()> {
    if let Some(endian) = order {
        return Ok((endian, bytes));
    }
    if let Some(rest) = bytes.strip_prefix(little_bom) {
        return Ok((Endian::Little, rest));
    }
    if let Some(rest) = bytes.strip_prefix(big_bom) {
        return Ok((Endian::Big, rest));
    }
    if bytes.len() < little_bom.len() {
        return Ok((Endian::NATIVE, bytes));
    }
    Err(())
}

struct Decoder {
    value: String,
    mode: Errors,
    escape_literals: bool,
    has_surrogates: bool,
}

impl Decoder {
    fn text(&mut self, text: &str) {
        if self.escape_literals {
            arguments::append_text(&mut self.value, text);
        } else {
            self.value.push_str(text);
        }
    }

    fn character(&mut self, ch: char) {
        self.text(ch.encode_utf8(&mut [0; 4]));
    }

    fn surrogate(&mut self, unit: u16) {
        arguments::append_surrogate(&mut self.value, unit);
        self.has_surrogates = true;
    }

    /// Return the number of undecodable input bytes handled by the policy.
    fn invalid(&mut self, bytes: &[u8]) -> Result<usize, ()> {
        match self.mode {
            Errors::Strict => return Err(()),
            Errors::Ignore => {}
            Errors::Replace => self.character('�'),
            Errors::Backslash => {
                for byte in bytes {
                    write!(self.value, "\\x{byte:02x}").expect("write to String");
                }
            }
            Errors::Surrogateescape => {
                let count = bytes.iter().take_while(|byte| !byte.is_ascii()).count();
                if count == 0 {
                    return Err(());
                }
                for byte in &bytes[..count] {
                    self.surrogate(0xdc00 + u16::from(*byte));
                }
                return Ok(count);
            }
        }
        Ok(bytes.len())
    }

    fn utf8(&mut self, mut bytes: &[u8]) -> Result<(), ()> {
        loop {
            match std::str::from_utf8(bytes) {
                Ok(text) => {
                    self.text(text);
                    return Ok(());
                }
                Err(error) => {
                    let (valid, invalid) = bytes.split_at(error.valid_up_to());
                    self.text(std::str::from_utf8(valid).expect("valid UTF-8 prefix"));
                    let size = error.error_len().unwrap_or(invalid.len());
                    bytes = &invalid[self.invalid(&invalid[..size])?..];
                }
            }
        }
    }

    fn utf16(&mut self, mut bytes: &[u8], endian: Endian) -> Result<(), ()> {
        while !bytes.is_empty() {
            let consumed = match bytes.first_chunk::<2>() {
                None => self.invalid(bytes)?,
                Some(first) => {
                    let unit = endian.u16(*first);
                    if (0xd800..=0xdbff).contains(&unit) {
                        if let Some(second) = bytes[2..].first_chunk::<2>() {
                            let low = endian.u16(*second);
                            if (0xdc00..=0xdfff).contains(&low) {
                                let scalar =
                                    0x10000 + ((u32::from(unit) - 0xd800) << 10) + u32::from(low)
                                        - 0xdc00;
                                self.character(
                                    char::from_u32(scalar).expect("paired UTF-16 surrogates"),
                                );
                                4
                            } else {
                                self.invalid(first)?
                            }
                        } else {
                            self.invalid(bytes)?
                        }
                    } else if let Some(ch) = char::from_u32(u32::from(unit)) {
                        self.character(ch);
                        2
                    } else {
                        self.invalid(first)?
                    }
                }
            };
            bytes = &bytes[consumed..];
        }
        Ok(())
    }

    fn utf32(&mut self, mut bytes: &[u8], endian: Endian) -> Result<(), ()> {
        while !bytes.is_empty() {
            let consumed = match bytes.first_chunk::<4>() {
                Some(unit) => {
                    if let Some(ch) = char::from_u32(endian.u32(*unit)) {
                        self.character(ch);
                        4
                    } else {
                        self.invalid(unit)?
                    }
                }
                None => self.invalid(bytes)?,
            };
            bytes = &bytes[consumed..];
        }
        Ok(())
    }

    fn posix(&mut self, mut bytes: &[u8], name: &CStr) -> Result<(), ()> {
        let conversion = Conversion::new(c"UTF-8", name).ok_or(())?;
        let mut output = [0; 4096];
        while !bytes.is_empty() {
            let step = conversion.step(bytes, &mut output);
            self.text(std::str::from_utf8(&output[..step.written]).map_err(|_| ())?);
            bytes = &bytes[step.consumed..];
            let size = match step.failure {
                None | Some(libc::E2BIG) => continue,
                Some(libc::EINVAL) => bytes.len(),
                Some(libc::EILSEQ) if !bytes.is_empty() => 1,
                _ => return Err(()),
            };
            bytes = &bytes[self.invalid(&bytes[..size])?..];
        }
        self.text(std::str::from_utf8(&conversion.finish()?).map_err(|_| ())?);
        Ok(())
    }
}

struct Conversion(libc::iconv_t);

struct Step {
    consumed: usize,
    written: usize,
    failure: Option<libc::c_int>,
}

// Darwin exposes these through libiconv; Linux exposes the same POSIX API
// through libc. This path is used only for explicitly requested legacy codecs.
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

    fn style(spec: &str) -> Stdio {
        Stdio::from_spec(
            spec,
            Stdio {
                codec: Codec::Utf8 { signature: false },
                errors: Errors::Surrogateescape,
            },
        )
    }

    #[test]
    fn configured_decoder_preserves_distinct_non_ascii_results() {
        for (spec, bytes, expected) in [
            ("latin-1", &b"caf\xe9"[..], "café"),
            ("windows-1252", &b"\x80"[..], "€"),
            ("ISO-8859-15", &b"\xa4"[..], "€"),
            ("ASCII:replace", &b"\xc3\xa9"[..], "��"),
            ("UTF-8:replace", &b"\xe2\x82!"[..], "�!"),
            ("UTF-8:ignore", &b"a\xffb"[..], "ab"),
            ("UTF-8:backslashreplace", &b"\xe2\x82!"[..], r"\xe2\x82!"),
            ("UTF-8-sig", &b"\xef\xbb\xbf\xc3\xa9"[..], "é"),
            ("UTF-8-sig", &b"\xef\xbb"[..], ""),
            ("UTF-16", &b"\xfe\xff\x00\xe9"[..], "é"),
            ("UTF-16LE:replace", &b"\x00\xd8A\x00"[..], "�A"),
            ("UTF-32", &b"\x00\x00\xfe\xff\x00\x01\xf3\x70"[..], "🍰"),
        ] {
            let input = style(spec).decode(bytes, true).unwrap();
            assert_eq!(input.value, expected, "{spec}");
            assert!(!input.has_surrogates, "{spec}");
        }
    }

    #[test]
    fn ascii_surrogateescape_does_not_consume_a_valid_utf8_sequence_as_text() {
        let bytes = b"cat\xc3\xa9";
        assert!(style("ANSI_X3.4-1968").decode(bytes, true).is_err());
        let escaped = style("ascii:surrogateescape").decode(bytes, true).unwrap();
        assert!(escaped.has_surrogates);
        assert_eq!(
            arguments::backslash_replace(&escaped.value),
            r"cat\udcc3\udca9"
        );
        assert_eq!(&*arguments::encode(&escaped.value), bytes);
    }

    #[test]
    fn undefined_cp1252_and_bomless_wide_input_fail_strict_decoding() {
        for (codec, bytes) in [
            ("cp1252", &b"\x81"[..]),
            ("utf-16", &b"A\x00"[..]),
            ("utf-32", &b"A\x00\x00\x00"[..]),
        ] {
            assert!(style(codec).decode(bytes, true).is_err(), "{codec}");
        }
    }

    #[test]
    fn unknown_posix_codec_reports_a_decode_failure() {
        assert!(
            style("unsupported-test-codec")
                .decode(b"sample", true)
                .is_err()
        );
    }

    #[test]
    fn check_output_has_native_wide_encoding_and_no_wide_bom_on_pipes() {
        for (codec, bytes) in [
            ("utf-8-sig", &b"\xef\xbb\xbfA\n"[..]),
            ("utf-16-be", &b"\x00A\x00\n"[..]),
            ("utf-32le", &b"A\x00\x00\x00\n\x00\x00\x00"[..]),
        ] {
            assert_eq!(
                style(codec)
                    .encode("A\n", -1, Errors::Strict, true)
                    .unwrap(),
                bytes
            );
        }
        let expected: Vec<_> = "A\n".encode_utf16().flat_map(u16::to_ne_bytes).collect();
        assert_eq!(
            style("utf-16")
                .encode("A\n", -1, Errors::Strict, true)
                .unwrap(),
            expected
        );
    }

    #[test]
    fn utf7_matches_python_shift_termination_and_bmp_pairs() {
        let codec = style("utf-7");
        for (text, expected) in [
            ("\\~\0\x1b\x7f", "+AFwAfgAAABsAfw-"),
            ("é!é-dé/a+🙂\n", "+AOk!+AOk--d+AOk-/a+-+2D3eQg\n"),
            ("かな🍰+?", "+MEswatg833AAKw?"),
        ] {
            assert_eq!(
                codec.stdout_bytes(text, true, false).unwrap(),
                expected.as_bytes()
            );
            assert_eq!(codec.decode(expected.as_bytes(), true).unwrap().value, text);
        }
        assert!(codec.decode(b"+A!", true).is_err());
        assert_eq!(
            style("utf-7:backslashreplace")
                .decode(b"+A!", true)
                .unwrap()
                .value,
            r"\x2b\x41\x21"
        );
    }

    #[test]
    fn utf7_keeps_isolated_units_and_round_trips_literal_markers() {
        let codec = style("utf-7");
        let literal = "\u{ffff}\u{e100}\u{ffff}\u{e500}\u{ffff}\u{e0ff}";
        let bytes = codec.stdout_bytes(literal, true, false).unwrap();
        let input = codec.decode(&bytes, false).unwrap();
        assert!(!input.has_surrogates);
        assert_eq!(input.value, literal);

        let input = codec.decode(b"+2AA-+3AA-+3P8-", false).unwrap();
        assert!(input.has_surrogates);
        assert_eq!(
            arguments::characters(&input.value).collect::<Vec<_>>(),
            [
                Character::Surrogate(0xd800),
                Character::Surrogate(0xdc00),
                Character::Surrogate(0xdcff)
            ]
        );
        assert!(
            style("utf-8")
                .stdout_bytes(&input.value, true, true)
                .is_none()
        );
        assert_eq!(
            codec.stdout_bytes(&input.value, true, true).unwrap(),
            b"+2ADcANz/-"
        );
    }
}

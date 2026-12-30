//! Terminal charset normalization, symmetric stateful output decoding and input
//! encoding, serial byte-oriented backspace expansion, and encoding preferences.
//!
//! 1:1 Rust port of:
//! - `electron/bridges/terminalEncoding.cjs` (`11b3-024`, `11b3-025`, `11b3-026`, `11b3-028`, `11b3-115`)
//! - `domain/terminalEncodingPreference.ts` (`04d4-030`, `04d4-031`, `04d4-032`, `04d4-033`)

use encoding_rs::{
    Decoder, Encoding, BIG5, EUC_JP, EUC_KR, GB18030, REPLACEMENT, SHIFT_JIS, UTF_8,
};

/// Supported first-class terminal encodings (`domain/terminalEncodingPreference.ts`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TerminalEncoding {
    #[default]
    Utf8,
    Gb18030,
}

impl TerminalEncoding {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Gb18030 => "gb18030",
        }
    }

    pub fn encoding_rs(self) -> &'static Encoding {
        match self {
            Self::Utf8 => UTF_8,
            Self::Gb18030 => GB18030,
        }
    }
}

/// Curated terminal character encoding presets (`11b4-081` / `04b-152`).
pub const COMMON_TERMINAL_ENCODINGS: &[(&str, &str)] = &[
    ("utf-8", "UTF-8"),
    ("gb18030", "GB18030"),
    ("Big5", "Big5"),
    ("Shift_JIS", "Shift_JIS"),
    ("EUC-JP", "EUC-JP"),
    ("EUC-KR", "EUC-KR"),
    ("windows-1252", "Windows-1252 / ISO-8859-1"),
    ("ISO-8859-2", "ISO-8859-2"),
    ("KOI8-R", "KOI8-R"),
    ("windows-1251", "Windows-1251"),
];

fn lookup_charset_label(candidate: &str) -> Option<(&'static str, &'static Encoding)> {
    let alnum: String = candidate
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if matches!(alnum.as_str(), "utf8" | "utf") {
        return Some(("utf-8", UTF_8));
    }
    if matches!(
        alnum.as_str(),
        "gb18030" | "gbk" | "gb2312" | "cp936" | "ms936"
    ) {
        return Some(("gb18030", GB18030));
    }
    match alnum.as_str() {
        "cp932" | "ms932" | "windows31j" | "shiftjis" | "sjis" => {
            return Some((SHIFT_JIS.name(), SHIFT_JIS));
        }
        "cp949" | "ms949" | "uhc" | "euckr" => {
            return Some((EUC_KR.name(), EUC_KR));
        }
        "cp950" | "ms950" | "big5" => {
            return Some((BIG5.name(), BIG5));
        }
        "eucjp" => {
            return Some((EUC_JP.name(), EUC_JP));
        }
        _ => {}
    }
    let fallback_label: Option<&[u8]> = match alnum.as_str() {
        "windows1250" | "cp1250" => Some(b"windows-1250"),
        "windows1251" | "cp1251" => Some(b"windows-1251"),
        "windows1252" | "cp1252" | "latin1" => Some(b"windows-1252"),
        "windows1253" | "cp1253" => Some(b"windows-1253"),
        "windows1254" | "cp1254" => Some(b"windows-1254"),
        "windows1255" | "cp1255" => Some(b"windows-1255"),
        "windows1256" | "cp1256" => Some(b"windows-1256"),
        "windows1257" | "cp1257" => Some(b"windows-1257"),
        "windows1258" | "cp1258" => Some(b"windows-1258"),
        "windows874" | "cp874" | "tis620" => Some(b"windows-874"),
        "iso88591" => Some(b"iso-8859-1"),
        "iso88592" => Some(b"iso-8859-2"),
        "iso88593" => Some(b"iso-8859-3"),
        "iso88594" => Some(b"iso-8859-4"),
        "iso88595" => Some(b"iso-8859-5"),
        "iso88596" => Some(b"iso-8859-6"),
        "iso88597" => Some(b"iso-8859-7"),
        "iso88598" => Some(b"iso-8859-8"),
        "iso88598i" => Some(b"iso-8859-8-i"),
        "iso885910" => Some(b"iso-8859-10"),
        "iso885913" => Some(b"iso-8859-13"),
        "iso885914" => Some(b"iso-8859-14"),
        "iso885915" => Some(b"iso-8859-15"),
        "iso885916" => Some(b"iso-8859-16"),
        "koi8r" => Some(b"koi8-r"),
        "koi8u" => Some(b"koi8-u"),
        "ibm866" | "cp866" => Some(b"ibm866"),
        "macintosh" => Some(b"macintosh"),
        "xmaccyrillic" | "maccyrillic" => Some(b"x-mac-cyrillic"),
        "utf16le" => Some(b"utf-16le"),
        "utf16be" => Some(b"utf-16be"),
        _ => None,
    };
    Encoding::for_label(candidate.as_bytes())
        .or_else(|| fallback_label.and_then(Encoding::for_label))
        .filter(|&enc| enc != REPLACEMENT)
        .map(|enc| {
            let name = if enc == UTF_8 {
                "utf-8"
            } else if enc == GB18030 {
                "gb18030"
            } else {
                enc.name()
            };
            (name, enc)
        })
}

fn resolve_encoding(charset: Option<&str>) -> (&'static str, &'static Encoding) {
    let Some(raw) = charset.map(str::trim).filter(|s| !s.is_empty()) else {
        return ("utf-8", UTF_8);
    };
    let lower = raw.to_ascii_lowercase();
    let locale_codeset = lower
        .split_once('.')
        .map(|(_, after_dot)| after_dot.split('@').next().unwrap_or(after_dot));

    for candidate in std::iter::once(lower.as_str()).chain(locale_codeset) {
        if let Some(resolved) = lookup_charset_label(candidate) {
            return resolved;
        }
    }
    ("utf-8", UTF_8)
}

/// Normalize user-facing charset names or locale strings (`zh_CN.GBK@euro`,
/// `CP936`, `GB2312`, `Shift_JIS`, `Big5`, `EUC-KR`, `EUC-JP`, `Windows-1252`,
/// `ISO-8859-1`, `KOI8-R`, `UTF-8`, etc.) into a canonical `encoding_rs`
/// identifier (`"utf-8"`, `"gb18030"`, or `Encoding::name()`)
/// (`electron/bridges/terminalEncoding.cjs:27-43`, `11b3-024`, `11b4-081`).
pub fn normalize_terminal_encoding(charset: Option<&str>) -> &'static str {
    resolve_encoding(charset).0
}

/// True when `charset` maps to a supported `encoding_rs` codec (`11b4-081`).
pub fn is_supported_terminal_encoding(charset: &str) -> bool {
    let raw = charset.trim();
    if raw.is_empty() {
        return false;
    }
    let lower = raw.to_ascii_lowercase();
    let locale_codeset = lower
        .split_once('.')
        .map(|(_, after_dot)| after_dot.split('@').next().unwrap_or(after_dot));
    std::iter::once(lower.as_str())
        .chain(locale_codeset)
        .any(|candidate| lookup_charset_label(candidate).is_some())
}

/// Detect canonical `TerminalEncoding` from a remote locale or codeset string (`04d4-030`).
pub fn detect_terminal_encoding_from_locale(locale: Option<&str>) -> TerminalEncoding {
    if normalize_terminal_encoding(locale) == "gb18030" {
        TerminalEncoding::Gb18030
    } else {
        TerminalEncoding::Utf8
    }
}

/// True when `encoding` is empty or UTF-8 (`electron/bridges/terminalEncoding.cjs:49-52`).
pub fn is_utf8_encoding(encoding: Option<&str>) -> bool {
    let Some(raw) = encoding.map(str::trim).filter(|s| !s.is_empty()) else {
        return true;
    };
    raw.eq_ignore_ascii_case("utf-8") || raw.eq_ignore_ascii_case("utf8")
}

/// Probe whether `encoding` preserves ASCII control bytes (`\r` -> `0x0d`, `\x1b` -> `0x1b`)
/// as single bytes (`electron/bridges/terminalEncoding.cjs:67-82`, `11b3-025`).
/// Rejects UTF-16/UCS-2/UTF-32 where widening control bytes would break remote line discipline.
pub fn is_ascii_compatible_encoding(encoding: &str) -> bool {
    let Some(enc) = Encoding::for_label(encoding.trim().as_bytes()).or_else(|| {
        let trimmed = encoding.trim().to_ascii_lowercase();
        lookup_charset_label(&trimmed).map(|(_, enc)| enc)
    }) else {
        return false;
    };
    if enc == encoding_rs::UTF_16LE
        || enc == encoding_rs::UTF_16BE
        || enc == encoding_rs::ISO_2022_JP
        || enc == REPLACEMENT
    {
        return false;
    }
    let (cr, _, cr_unmappable) = enc.encode("\r");
    let (esc, _, esc_unmappable) = enc.encode("\x1b");
    !cr_unmappable && !esc_unmappable && cr.as_ref() == [0x0d] && esc.as_ref() == [0x1b]
}

/// Encode a UTF-8 terminal input string for the wire using the session's charset
/// (`electron/bridges/terminalEncoding.cjs:99-105`, `11b3-025`, `11b3-115`, `11b4-081`).
///
/// Falls back to UTF-8 bytes unchanged for UTF-8, unknown charsets, or
/// ASCII-incompatible encodings (UTF-16LE/BE).
pub fn encode_terminal_input(data: &str, encoding: &str) -> Vec<u8> {
    if data.is_empty() || is_utf8_encoding(Some(encoding)) {
        return data.as_bytes().to_vec();
    }
    let (canonical, enc) = resolve_encoding(Some(encoding));
    if canonical == "utf-8" || !is_ascii_compatible_encoding(canonical) {
        return data.as_bytes().to_vec();
    }
    let (encoded, _, _) = enc.encode(data);
    encoded.into_owned()
}

/// Encode raw outgoing terminal bytes (assumed UTF-8 when valid text) using the
/// active session encoding (`11b3-025`, `11b3-115`). Pure ASCII fast-path avoids allocation.
pub fn encode_terminal_input_bytes(bytes: &[u8], encoding: &str) -> Vec<u8> {
    if bytes.is_empty() || is_utf8_encoding(Some(encoding)) || bytes.is_ascii() {
        return bytes.to_vec();
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => encode_terminal_input(text, encoding),
        Err(_) => bytes.to_vec(),
    }
}

/// Expand a single serial backspace (`\x7f` or `\b`) to the encoded byte length of
/// the erased character (`electron/bridges/terminalEncoding.cjs:109-113`, `11b3-028`).
pub fn expand_serial_backspace(data: &str, ch: &str, encoding: &str) -> String {
    if (data != "\x7f" && data != "\x08") || ch.is_empty() {
        return data.to_owned();
    }
    let encoded = encode_terminal_input(ch, encoding);
    data.repeat(encoded.len().max(1))
}

/// Stateful streaming output decoder preserving incomplete multi-byte UTF-8,
/// GB18030, Shift_JIS, Big5, EUC-JP, EUC-KR, or single-byte charset sequences
/// across arbitrary PTY chunk boundaries (`11b3-025`, `11b3-026`, `11b3-115`, `11b4-081`).
pub struct TerminalOutputDecoder {
    encoding_name: &'static str,
    decoder: Decoder,
}

impl std::fmt::Debug for TerminalOutputDecoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TerminalOutputDecoder")
            .field("encoding_name", &self.encoding_name)
            .finish()
    }
}

impl Default for TerminalOutputDecoder {
    fn default() -> Self {
        Self::new("utf-8")
    }
}

impl TerminalOutputDecoder {
    pub fn new(charset: &str) -> Self {
        let (encoding_name, enc) = resolve_encoding(Some(charset));
        Self {
            encoding_name,
            decoder: enc.new_decoder_without_bom_handling(),
        }
    }

    pub fn encoding(&self) -> &'static str {
        self.encoding_name
    }

    /// Switch decoding charset immediately at runtime (`11b3-026`, `11b3-115`, `11b4-081`).
    pub fn set_encoding(&mut self, charset: &str) {
        let (next, enc) = resolve_encoding(Some(charset));
        if next != self.encoding_name {
            self.encoding_name = next;
            self.decoder = enc.new_decoder_without_bom_handling();
        }
    }

    /// Decode an incoming PTY byte chunk into UTF-8 text, carrying any trailing
    /// partial multi-byte sequence into the next chunk.
    pub fn decode_chunk(&mut self, bytes: &[u8]) -> String {
        if bytes.is_empty() {
            return String::new();
        }
        let max_len = self
            .decoder
            .max_utf8_buffer_length(bytes.len())
            .unwrap_or(bytes.len().saturating_mul(4));
        let mut out = String::with_capacity(max_len);
        let (_, _, _) = self.decoder.decode_to_string(bytes, &mut out, false);
        out
    }

    /// Flush any incomplete trailing bytes on stream close.
    pub fn finish(&mut self) -> String {
        let max_len = self.decoder.max_utf8_buffer_length(0).unwrap_or(8);
        let mut out = String::with_capacity(max_len);
        let (_, _, _) = self.decoder.decode_to_string(&[], &mut out, true);
        out
    }
}

/// Resolve effective terminal encoding priority: remembered per-host user override >
/// host configured charset > default encoding (`domain/terminalEncodingPreference.ts:30-52`, `04d4-031`).
pub fn resolve_terminal_encoding_preference(
    host_charset: Option<&str>,
    remembered_encoding: Option<&str>,
    default_encoding: Option<&str>,
) -> &'static str {
    // Electron's remembered toggle is a two-encoding preference. Never
    // override an arbitrary configured charset (including Telnet and serial).
    let raw = host_charset.unwrap_or_default().trim();
    let preset = raw.is_empty()
        || raw.eq_ignore_ascii_case("utf")
        || (is_supported_terminal_encoding(raw)
            && matches!(normalize_terminal_encoding(Some(raw)), "utf-8" | "gb18030"));
    if preset {
        if let Some("utf-8" | "gb18030") = remembered_encoding {
            return normalize_terminal_encoding(remembered_encoding);
        }
    }
    if let Some(host) = host_charset.filter(|s| !s.trim().is_empty()) {
        return normalize_terminal_encoding(Some(host));
    }
    normalize_terminal_encoding(default_encoding)
}

/// Enable encoding synchronization on attach only for `ssh`, `telnet`, and `serial`
/// transports (`domain/terminalEncodingPreference.ts:54-68`, `04d4-032`).
pub fn should_sync_terminal_encoding_on_attach(protocol: Option<&str>) -> bool {
    matches!(
        protocol
            .map(str::trim)
            .map(str::to_ascii_lowercase)
            .as_deref(),
        None | Some("ssh") | Some("telnet") | Some("serial")
    )
}

/// Deterministic per-host persistence key for manual toolbar encoding switches
/// (`domain/terminalEncodingPreference.ts:70-84`, `04d4-033`).
pub fn create_terminal_encoding_storage_key(
    host_id: Option<&str>,
    protocol: Option<&str>,
    hostname: Option<&str>,
    port: Option<u16>,
    username: Option<&str>,
) -> String {
    use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
    // Match encodeURIComponent, including case-sensitive host names and
    // an empty final field when there is no explicit port.
    const SAFE: &percent_encoding::AsciiSet = &NON_ALPHANUMERIC
        .remove(b'-')
        .remove(b'_')
        .remove(b'.')
        .remove(b'!')
        .remove(b'~')
        .remove(b'*')
        .remove(b'\'')
        .remove(b'(')
        .remove(b')');
    let raw = host_id
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            format!(
                "{}|{}|{}|{}",
                protocol.filter(|p| !p.is_empty()).unwrap_or("ssh"),
                username.unwrap_or_default(),
                hostname.unwrap_or_default(),
                port.map(|p| p.to_string()).unwrap_or_default()
            )
        });
    format!("{ENCODING_KEY_PREFIX}{}", utf8_percent_encode(&raw, SAFE))
}

pub const ENCODING_KEY_PREFIX: &str = "netcatty_terminal_encoding_by_host_v1:";

#[cfg(test)]
mod tests;

//! A parser for the compound text encoding used by the X Input Method protocol.
//!
//! This is intended to be used as a building block for higher level libraries. See the [`xim`] crate for an example.
//!
//! [xim]: https://crates.io/crates/xim

#![no_std]
#![allow(clippy::uninlined_format_args)]
#![forbid(unsafe_code, future_incompatible)]

extern crate alloc;

#[cfg(feature = "std")]
extern crate std;

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

#[cfg(feature = "std")]
use std::io::{self, Write};

const UTF8_START: &[u8] = &[0x1B, 0x25, 0x47];
const UTF8_END: &[u8] = &[0x1B, 0x25, 0x40];

/// Wrapper for reduce allocation
#[derive(Clone, Copy)]
#[repr(transparent)]
pub struct CText<'s> {
    utf8: &'s str,
}

impl<'s> fmt::Debug for CText<'s> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.utf8)
    }
}

impl<'s> fmt::Display for CText<'s> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.utf8)
    }
}

impl<'s> CText<'s> {
    pub const fn new(utf8: &'s str) -> Self {
        Self { utf8 }
    }

    pub const fn len(self) -> usize {
        self.utf8.len() + UTF8_START.len() + UTF8_END.len()
    }

    pub const fn is_empty(self) -> bool {
        self.utf8.is_empty()
    }

    #[cfg(feature = "std")]
    pub fn write(self, mut out: impl Write) -> io::Result<usize> {
        let mut writed = 0;
        writed += out.write(UTF8_START)?;
        writed += out.write(self.utf8.as_bytes())?;
        writed += out.write(UTF8_END)?;
        Ok(writed)
    }
}

/// Encoding utf8 to COMPOUND_TEXT with utf8 escape
pub fn utf8_to_compound_text(text: &str) -> Vec<u8> {
    let mut ret = Vec::with_capacity(text.len() + 6);
    ret.extend_from_slice(UTF8_START);
    ret.extend_from_slice(text.as_bytes());
    ret.extend_from_slice(UTF8_END);
    ret
}

#[derive(Debug, Clone)]
pub enum DecodeError {
    InvalidEncoding,
    UnsupportedEncoding,
    Utf8Error(alloc::string::FromUtf8Error),
}

impl From<alloc::string::FromUtf8Error> for DecodeError {
    fn from(err: alloc::string::FromUtf8Error) -> Self {
        DecodeError::Utf8Error(err)
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidEncoding => write!(f, "Invalid compound text"),
            Self::UnsupportedEncoding => write!(f, "This encoding is not supported yet"),
            Self::Utf8Error(e) => write!(f, "Not a valid utf8 {}", e),
        }
    }
}

/// A 94 or 94^N character set. Its characters are addressed with the 7-bit codes
/// 0x21..=0x7e, whether it is designated to GL or to GR.
#[derive(Clone, Copy)]
enum Set94 {
    Ascii,
    JisRoman,
    JisKatakana,
    Gb2312,
    JisX0208,
    KsC5601,
    JisX0212,
}

impl Set94 {
    /// Final byte of `ESC ( F` and `ESC ) F`.
    fn single_byte(final_byte: u8) -> Option<Self> {
        match final_byte {
            b'B' => Some(Self::Ascii),
            b'J' => Some(Self::JisRoman),
            b'I' => Some(Self::JisKatakana),
            _ => None,
        }
    }

    /// Final byte of `ESC $ ( F` and `ESC $ ) F`.
    fn multibyte(final_byte: u8) -> Option<Self> {
        match final_byte {
            b'A' => Some(Self::Gb2312),
            b'B' => Some(Self::JisX0208),
            b'C' => Some(Self::KsC5601),
            b'D' => Some(Self::JisX0212),
            _ => None,
        }
    }

    /// Decodes a run of graphic bytes of this set. The high bit of each byte is ignored,
    /// so the run can come from GL or from GR.
    fn decode(self, bytes: &[u8], out: &mut String) {
        let codes = bytes.iter().map(|byte| byte & 0x7f);
        // The EUC encodings hold the multibyte sets with the high bit set.
        let euc = || bytes.iter().map(|byte| byte | 0x80).collect::<Vec<u8>>();

        match self {
            Self::Ascii => out.extend(codes.map(char::from)),
            Self::JisRoman => out.extend(codes.map(|code| match code {
                b'\\' => '¥',
                b'~' => '‾',
                _ => char::from(code),
            })),
            Self::JisKatakana => out.extend(codes.map(|code| {
                match code {
                    0x21..=0x5f => char::from_u32(0xff40 + u32::from(code)),
                    _ => None,
                }
                .unwrap_or(char::REPLACEMENT_CHARACTER)
            })),
            Self::Gb2312 => {
                out.push_str(&encoding_rs::GBK.decode_without_bom_handling(&euc()).0);
            }
            Self::KsC5601 => {
                out.push_str(&encoding_rs::EUC_KR.decode_without_bom_handling(&euc()).0);
            }
            Self::JisX0208 | Self::JisX0212 => {
                // EUC-JP marks each JIS X 0212 character with a 0x8f prefix.
                let prefix = matches!(self, Self::JisX0212).then_some(0x8f);
                let mut euc_jp = Vec::with_capacity(bytes.len() * 2);
                for pair in bytes.chunks(2) {
                    euc_jp.extend(prefix);
                    euc_jp.extend(pair.iter().map(|byte| byte | 0x80));
                }
                let decoded = encoding_rs::EUC_JP.decode_without_bom_handling(&euc_jp).0;

                // Each pair, and a trailing unpaired byte, decodes to exactly one character.
                for (pair, decoded) in bytes.chunks(2).zip(decoded.chars()) {
                    let code = pair
                        .iter()
                        .fold(0, |code, byte| code << 8 | u16::from(byte & 0x7f));
                    out.push(match (self, code) {
                        // encoding_rs maps these the way Windows does. X clients use the
                        // JIS mapping, so that is what the sender meant.
                        (Self::JisX0208, 0x2141) => '〜',
                        (Self::JisX0208, 0x2142) => '‖',
                        (Self::JisX0208, 0x215d) => '−',
                        (Self::JisX0208, 0x2171) => '¢',
                        (Self::JisX0208, 0x2172) => '£',
                        (Self::JisX0208, 0x224c) => '¬',
                        (Self::JisX0212, 0x2237) => '~',
                        _ => decoded,
                    });
                }
            }
        }
    }
}

/// The character set designated to GR.
#[derive(Clone, Copy)]
enum GrSet {
    /// The right half of a 96 character set. Only 0xa0..=0xff are decoded with it, and
    /// there the windows encodings that stand in for ISO 8859-1, -9 and -11 equal them.
    Set96(&'static encoding_rs::Encoding),
    Set94(Set94),
}

impl GrSet {
    /// Final byte of `ESC - F`.
    fn set96(final_byte: u8) -> Option<Self> {
        Some(Self::Set96(match final_byte {
            // ISO 8859-1
            b'A' => encoding_rs::WINDOWS_1252,
            b'B' => encoding_rs::ISO_8859_2,
            b'C' => encoding_rs::ISO_8859_3,
            b'D' => encoding_rs::ISO_8859_4,
            b'F' => encoding_rs::ISO_8859_7,
            b'G' => encoding_rs::ISO_8859_6,
            b'H' => encoding_rs::ISO_8859_8,
            b'L' => encoding_rs::ISO_8859_5,
            // ISO 8859-9
            b'M' => encoding_rs::WINDOWS_1254,
            // ISO 8859-11
            b'T' => encoding_rs::WINDOWS_874,
            b'V' => encoding_rs::ISO_8859_10,
            b'Y' => encoding_rs::ISO_8859_13,
            b'_' => encoding_rs::ISO_8859_14,
            b'b' => encoding_rs::ISO_8859_15,
            b'f' => encoding_rs::ISO_8859_16,
            _ => return None,
        }))
    }

    fn decode(self, bytes: &[u8], out: &mut String) {
        match self {
            Self::Set96(encoding) => out.push_str(&encoding.decode_without_bom_handling(bytes).0),
            Self::Set94(set) => {
                // 0xa0 and 0xff are not part of a 94 character set.
                for (index, part) in bytes
                    .split(|&byte| byte == 0xa0 || byte == 0xff)
                    .enumerate()
                {
                    if index > 0 {
                        out.push(char::REPLACEMENT_CHARACTER);
                    }
                    set.decode(part, out);
                }
            }
        }
    }
}

/// Which part of the code table a byte belongs to.
#[derive(PartialEq)]
enum Area {
    /// C0 and C1 controls, SPACE and DELETE. No character set covers these.
    Control,
    Gl,
    Gr,
}

impl Area {
    fn of(byte: u8) -> Self {
        match byte {
            0x21..=0x7e => Self::Gl,
            0xa0..=0xff => Self::Gr,
            _ => Self::Control,
        }
    }
}

struct Decoder {
    gl: Set94,
    gr: GrSet,
    /// Set between `ESC % G` and `ESC % @`. The text is UTF-8 there, whatever GL and GR are.
    utf8: bool,
}

impl Decoder {
    /// Applies an escape sequence, given as its intermediate bytes and its final byte.
    /// Returns `None` when the sequence is not known.
    fn escape(&mut self, intermediates: &[u8], final_byte: u8) -> Option<()> {
        match intermediates {
            b"(" => self.gl = Set94::single_byte(final_byte)?,
            b")" => self.gr = GrSet::Set94(Set94::single_byte(final_byte)?),
            b"-" => self.gr = GrSet::set96(final_byte)?,
            b"$(" => self.gl = Set94::multibyte(final_byte)?,
            b"$)" => self.gr = GrSet::Set94(Set94::multibyte(final_byte)?),
            b"%" if final_byte == b'G' => self.utf8 = true,
            b"%" if final_byte == b'@' => self.utf8 = false,
            _ => return None,
        }
        Some(())
    }

    fn decode(&self, text: &[u8], out: &mut String) -> Result<(), DecodeError> {
        if self.utf8 {
            match core::str::from_utf8(text) {
                Ok(text) => out.push_str(text),
                // `DecodeError::Utf8Error` holds the error of `String::from_utf8`.
                Err(_) => out.push_str(&String::from_utf8(text.to_vec())?),
            }
            return Ok(());
        }

        for run in text.chunk_by(|a, b| Area::of(*a) == Area::of(*b)) {
            match Area::of(run[0]) {
                Area::Control => out.extend(run.iter().map(|&byte| char::from(byte))),
                Area::Gl => self.gl.decode(run, out),
                Area::Gr => self.gr.decode(run, out),
            }
        }
        Ok(())
    }
}

/// Decodes COMPOUND_TEXT to UTF-8.
///
/// GL and GR are tracked separately, starting from ASCII and the right half of
/// ISO 8859-1. These character sets are supported:
///
/// - ASCII, JIS X 0201 Roman and JIS X 0201 Katakana
/// - the right halves of ISO 8859-1 to -11 and -13 to -16
/// - GB 2312, JIS X 0208, JIS X 0212 and KS C 5601, designated to GL or to GR
/// - UTF-8 between `ESC % G` and `ESC % @`
///
/// The multibyte sets are decoded with the tables of [`encoding_rs`], which also hold
/// common vendor extensions of them. Bytes those tables cannot decode become U+FFFD.
///
/// An escape sequence that is not known is not interpreted: it and the bytes up to the
/// next ESC are put in the output as ISO 8859-1 text, without the ESC.
///
/// # Errors
///
/// - [`DecodeError::Utf8Error`] if a UTF-8 segment is not valid UTF-8.
/// - [`DecodeError::InvalidEncoding`] if an unknown multibyte set is designated to GL.
pub fn compound_text_to_utf8(bytes: &[u8]) -> Result<String, DecodeError> {
    let mut result = String::new();
    let mut decoder = Decoder {
        gl: Set94::Ascii,
        gr: GrSet::Set96(encoding_rs::WINDOWS_1252),
        utf8: false,
    };

    for (chunk_index, chunk) in bytes.split(|&b| b == 0x1b).enumerate() {
        let mut text = chunk;

        // Every chunk but the first one follows an ESC, so it starts with the rest of an
        // escape sequence: intermediate bytes (0x20..=0x2f), then one final byte.
        if chunk_index > 0 {
            let final_at = chunk
                .iter()
                .take_while(|byte| (0x20..=0x2f).contains(*byte))
                .count();
            let known = chunk
                .get(final_at)
                .and_then(|&final_byte| decoder.escape(&chunk[..final_at], final_byte));

            if known.is_some() {
                text = &chunk[final_at + 1..];
            } else if chunk.starts_with(b"$(") {
                return Err(DecodeError::InvalidEncoding);
            } else {
                result.push_str(&encoding_rs::mem::decode_latin1(chunk));
                continue;
            }
        }

        decoder.decode(text, &mut result)?;
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    #[test]
    fn preserves_initial_latin1_and_only_decodes_escaped_utf8() -> Result<(), crate::DecodeError> {
        for (input, expected) in [
            (&[0xe9][..], "é"),
            (&[0xc3, 0xa9][..], "Ã©"),
            (b"prefix\xe9".as_slice(), "prefixé"),
            (b"prefix\xc3\xa9".as_slice(), "prefixÃ©"),
            (b"%Gtext".as_slice(), "%Gtext"),
            (b"%@tail".as_slice(), "%@tail"),
            (b"$(B literal".as_slice(), "$(B literal"),
            (b"-Atext".as_slice(), "-Atext"),
        ] {
            assert_eq!(crate::compound_text_to_utf8(input)?, expected);
        }
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b%G\xe6\x97\xa5\xe6\x9c\xac\x1b%@")?,
            "日本"
        );
        Ok(())
    }

    #[test]
    fn jis_roman_maps_yen_and_overline() -> Result<(), crate::DecodeError> {
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$(B\x46\x7c\x1b(J\\~")?,
            "日¥‾"
        );
        Ok(())
    }

    #[test]
    fn preserves_unescaped_ascii_charset_prefixes() -> Result<(), crate::DecodeError> {
        for input in ["(B)", "(J)", "(B", "(J"] {
            assert_eq!(crate::compound_text_to_utf8(input.as_bytes())?, input);
        }
        Ok(())
    }

    #[test]
    fn decodes_escaped_ascii_charset_designators() -> Result<(), crate::DecodeError> {
        assert_eq!(crate::compound_text_to_utf8(b"\x1b(B07")?, "07");
        assert_eq!(crate::compound_text_to_utf8(b"\x1b(JABC")?, "ABC");
        Ok(())
    }

    #[test]
    fn korean() {
        const UTF8: &str = "가나다";
        const COMP: &[u8] = &[
            27, 37, 71, 234, 176, 128, 235, 130, 152, 235, 139, 164, 27, 37, 64,
        ];
        assert_eq!(crate::utf8_to_compound_text(UTF8), COMP);
        assert_eq!(crate::compound_text_to_utf8(COMP).unwrap(), UTF8);
    }

    #[test]
    fn iso_2022_jp() {
        const UTF8: &str = "東京";
        const COMP: &[u8] = &[27, 36, 40, 66, 69, 108, 53, 126];
        assert_eq!(crate::compound_text_to_utf8(COMP).unwrap(), UTF8);
    }

    #[test]
    fn iso_2022_jp_long() {
        const UTF8: &str = "知ってるつもり";
        const COMP: &[u8] = &[
            27, 36, 40, 66, 67, 78, 36, 67, 36, 70, 36, 107, 36, 68, 36, 98, 36, 106, 27, 40, 66,
        ];
        assert_eq!(crate::compound_text_to_utf8(COMP).unwrap(), UTF8);
    }

    #[test]
    fn gb2312_cn_mixed_ascii_digits() {
        // "2026年07月16日" as COMPOUND_TEXT with ESC ( B between GB2312 and ASCII.
        const UTF8: &str = "2026年07月16日";
        #[rustfmt::skip]
        const COMP: &[u8] = &[
            b'2', b'0', b'2', b'6',
            0x1b, 0x24, 0x28, 0x41, 0x44, 0x6a, // 年
            0x1b, 0x28, 0x42, b'0', b'7',
            0x1b, 0x24, 0x28, 0x41, 0x54, 0x42, // 月
            0x1b, 0x28, 0x42, b'1', b'6',
            0x1b, 0x24, 0x28, 0x41, 0x48, 0x55, // 日
        ];
        assert_eq!(crate::compound_text_to_utf8(COMP).unwrap(), UTF8);
    }

    #[test]
    fn gb2312_cn() {
        const UTF8: &str = "很高兴认识你";
        const COMP: &[u8] = &[
            0x1b, 0x24, 0x28, 0x41, 0x3a, 0x5c, 0x38, 0x5f, 0x50, 0x4b, 0x48, 0x4f, 0x4a, 0x36,
            0x44, 0x63,
        ];
        assert_eq!(crate::compound_text_to_utf8(COMP).unwrap(), UTF8);
    }

    #[test]
    fn gb2312_cn_mixed() {
        const UTF8: &str = "炸哦你";
        const COMP: &[u8] = &[
            0x1b, 0x24, 0x28, 0x42, 0x5f, 0x5a, 0x53, 0x28, 0x1b, 0x24, 0x28, 0x41, 0x44, 0x63,
        ];
        assert_eq!(crate::compound_text_to_utf8(COMP).unwrap(), UTF8);
    }

    #[test]
    fn ks_c_5601() {
        const UTF8: &str = "넌최고야";
        const COMP: &[u8] = &[
            0x1b, 0x24, 0x28, 0x43, 0x33, 0x4d, 0x43, 0x56, 0x30, 0x6d, 0x3e, 0x5f,
        ];
        assert_eq!(crate::compound_text_to_utf8(COMP).unwrap(), UTF8);
    }

    #[test]
    fn iso_8859_1() {
        const UTF8: &str = "¡¸ÀÑâó";
        const COMP: &[u8] = &[0x1b, 0x2d, 0x41, 0xa1, 0xb8, 0xc0, 0xd1, 0xe2, 0xf3];
        assert_eq!(crate::compound_text_to_utf8(COMP).unwrap(), UTF8);
    }

    #[test]
    fn iso_8859_2() {
        const UTF8: &str = "ĄŁĽŚŠŤ";
        const COMP: &[u8] = &[0x1b, 0x2d, 0x42, 0xa1, 0xa3, 0xa5, 0xa6, 0xa9, 0xab];
        assert_eq!(crate::compound_text_to_utf8(COMP).unwrap(), UTF8);
    }

    #[test]
    fn utf8_return_restores_existing_gl_designations() -> Result<(), crate::DecodeError> {
        let cases: &[(&str, &[u8], &str)] = &[
            (
                "JIS X 0208",
                &b"\x1b$(B\x46\x7c\x1b%G\xf0\x9f\x99\x82\x1b%@\x4b\x5c"[..],
                "日🙂本",
            ),
            (
                "GB2312",
                &b"\x1b$(A\x56\x50\x1b%G\xf0\x9f\x99\x82\x1b%@\x4e\x44"[..],
                "中🙂文",
            ),
            (
                "KS C 5601",
                &b"\x1b$(C\x30\x21\x1b%G\xf0\x9f\x99\x82\x1b%@\x33\x2a"[..],
                "가🙂나",
            ),
            (
                "ASCII",
                &b"\x1b(BA\x1b%G\xf0\x9f\x99\x82\x1b%@Z"[..],
                "A🙂Z",
            ),
            (
                "JIS X 0201 Roman",
                &b"\x1b(JA\x1b%G\xf0\x9f\x99\x82\x1b%@\x5c\x7e"[..],
                "A🙂¥‾",
            ),
        ];

        for (name, input, expected) in cases {
            let actual = crate::compound_text_to_utf8(input)?;
            assert_eq!(actual.as_str(), *expected, "designation: {name}");
        }
        Ok(())
    }

    #[test]
    fn utf8_return_preserves_default_latin1_and_controls() -> Result<(), crate::DecodeError> {
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b%G\xf0\x9f\x99\x82\x1b%@\xc3\xa9")?,
            "🙂Ã©"
        );
        assert_eq!(
            crate::compound_text_to_utf8(
                b"\x1b$(B\x46\x7c\x1b%G\xf0\x9f\x99\x82\x1b%@ \t\x4b\x5c\n"
            )?,
            "日🙂 \t本\n"
        );
        Ok(())
    }

    #[test]
    fn utf8_return_restores_every_existing_iso8859_gr_mapping() -> Result<(), crate::DecodeError> {
        const CASES: &[(u8, u8, &str)] = &[
            (0x41, 0xa1, "¡"),
            (0x42, 0xa1, "Ą"),
            (0x43, 0xa1, "Ħ"),
            (0x44, 0xa1, "Ą"),
            (0x46, 0xa1, "‘"),
            (0x47, 0xc7, "ا"),
            (0x48, 0xe0, "א"),
            (0x4c, 0xa1, "Ё"),
            (0x4d, 0xd0, "Ğ"),
            (0x56, 0xa1, "Ą"),
            (0x59, 0xa1, "”"),
            (0x5f, 0xa1, "Ḃ"),
            (0x62, 0xa4, "€"),
            (0x66, 0xa1, "Ą"),
        ];

        for &(final_byte, gr_byte, expected_gr) in CASES {
            let mut input = alloc::vec::Vec::new();
            input.extend_from_slice(b"\x1b(BA\x1b-");
            input.push(final_byte);
            input.extend_from_slice(b"\x1b%G\xf0\x9f\x99\x82\x1b%@A");
            input.push(gr_byte);

            let mut expected = alloc::string::String::from("A🙂A");
            expected.push_str(expected_gr);
            let actual = crate::compound_text_to_utf8(&input)?;
            assert_eq!(actual, expected, "ISO-8859 final: {}", final_byte as char);
        }
        Ok(())
    }

    #[test]
    fn utf8_return_restores_changed_gr_and_independent_gl_gr_pair() -> Result<(), crate::DecodeError>
    {
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b-B\xa1\x1b-A\x1b%G\xf0\x9f\x99\x82\x1b%@\xa1")?,
            "Ą🙂¡"
        );
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$(B\x1b-B\x1b%G\xf0\x9f\x99\x82\x1b%@\x46\x7c\xa1")?,
            "🙂日Ą"
        );
        Ok(())
    }

    #[test]
    fn utf8_return_handles_multiple_segments_empty_tail_and_orphan_end()
    -> Result<(), crate::DecodeError> {
        assert_eq!(
            crate::compound_text_to_utf8(
                b"\x1b$(B\x46\x7c\x1b%G\xf0\x9f\x99\x82\x1b%@\x4b\x5c\x1b%G\xf0\x9f\x99\x82\x1b%@\x46\x7c"
            )?,
            "日🙂本🙂日"
        );
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$(B\x46\x7c\x1b%G\xf0\x9f\x99\x82\x1b%@")?,
            "日🙂"
        );
        // libX11 keeps the text after a return that was not preceded by `ESC % G`.
        assert_eq!(crate::compound_text_to_utf8(b"\x1b%@tail")?, "tail");
        assert_eq!(crate::compound_text_to_utf8(b"\x1b%Xtail")?, "%Xtail");
        assert!(matches!(
            crate::compound_text_to_utf8(b"\x1b%G\xff"),
            Err(crate::DecodeError::Utf8Error(_))
        ));
        Ok(())
    }

    // The inputs marked "libX11" below are the exact bytes libX11 1.8.14 produces with
    // `Xutf8TextListToTextProperty(.., XCompoundTextStyle, ..)` for the expected string.

    #[test]
    fn gr_bytes_inside_multibyte_gl_segment_use_gr_designation() -> Result<(), crate::DecodeError> {
        // libX11
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$(C\x30\x21\xb7\x33\x2a")?,
            "가·나"
        );
        // libX11
        assert_eq!(crate::compound_text_to_utf8(b"\x1b$(B\x43\x66\xe9")?, "中é");
        // libX11
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$(AGG\x1b$(B<#\xb7\x1b$(A;*\x1b$(B@9\x1b$(A6Y")?,
            "乔治·华盛顿"
        );
        Ok(())
    }

    #[test]
    fn space_and_controls_inside_multibyte_gl_segment_are_kept() -> Result<(), crate::DecodeError> {
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$(B\x46\x7c \x4b\x5c")?,
            "日 本"
        );
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$(A\x56\x50\t\x4e\x44")?,
            "中\t文"
        );
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$(C\x30\x21\n\x33\x2a")?,
            "가\n나"
        );
        Ok(())
    }

    #[test]
    fn gl_and_gr_designations_are_independent() -> Result<(), crate::DecodeError> {
        // A GR designation does not reset GL ...
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$(B\x46\x7c\x1b-B\x46\x7c\xa1")?,
            "日日Ą"
        );
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b(J\x5c\x1b-B\x7e\xa1")?,
            "¥‾Ą"
        );
        // ... and a GL designation does not reset GR.
        assert_eq!(crate::compound_text_to_utf8(b"\x1b-B\xa1\x1b(B\xa1")?, "ĄĄ");
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b-B\xa1\x1b(J\x5c\xa1")?,
            "Ą¥Ą"
        );
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b-B\xa1\x1b%Gx\x1b%@\x1b(B\xa1")?,
            "ĄxĄ"
        );
        Ok(())
    }

    #[test]
    fn jis_x0201_katakana() -> Result<(), crate::DecodeError> {
        // libX11
        assert_eq!(crate::compound_text_to_utf8(b"\x1b)I\xb1\xb2\xb3")?, "ｱｲｳ");
        // GL stays ASCII while katakana is in GR.
        assert_eq!(crate::compound_text_to_utf8(b"\x1b)I\xb1A\xdf")?, "ｱAﾟ");
        // The same set designated to GL.
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b(I\x31\x32\x33\x1b(B123")?,
            "ｱｲｳ123"
        );
        // Outside of the 63 defined characters.
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b)I\xa0\xe0\xff")?,
            "\u{fffd}\u{fffd}\u{fffd}"
        );
        Ok(())
    }

    #[test]
    fn ascii_and_jis_roman_designated_to_gr() -> Result<(), crate::DecodeError> {
        assert_eq!(crate::compound_text_to_utf8(b"\x1b)B\xc1\xdc")?, "A\\");
        assert_eq!(crate::compound_text_to_utf8(b"\x1b)J\xc1\xdc")?, "A¥");
        Ok(())
    }

    #[test]
    fn multibyte_sets_designated_to_gr() -> Result<(), crate::DecodeError> {
        // GL stays ASCII while the multibyte set is in GR.
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$)C\xb0\xa1A\xb0\xa1")?,
            "가A가"
        );
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$)B\xc6\xfc\xcb\xdc")?,
            "日本"
        );
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$)A\xd6\xd0\xce\xc4")?,
            "中文"
        );
        Ok(())
    }

    #[test]
    fn jis_x0212() -> Result<(), crate::DecodeError> {
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$(D\x30\x21\x30\x22")?,
            "丂丄"
        );
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$)D\xb0\xa1\xb0\xa2")?,
            "丂丄"
        );
        // TILDE is U+007E in the JIS mapping, which libX11 uses; encoding_rs has U+FF5E.
        assert_eq!(crate::compound_text_to_utf8(b"\x1b$(D\x22\x37")?, "~");
        assert_eq!(crate::compound_text_to_utf8(b"\x1b$)D\xa2\xb7")?, "~");
        Ok(())
    }

    #[test]
    fn every_jis_pair_decodes_to_one_character() -> Result<(), crate::DecodeError> {
        // The JIS mapping fix-ups pair each code with one decoded character, so a code
        // without a character must still give exactly one (U+FFFD).
        for set in [b'B', b'D'] {
            for first in 0x21..=0x7e {
                for second in 0x21..=0x7e {
                    let input = [0x1b, b'$', b'(', set, first, second, 0x30, 0x21];
                    let decoded = crate::compound_text_to_utf8(&input)?;
                    let expected_last = if set == b'B' { '亜' } else { '丂' };
                    assert_eq!(
                        (decoded.chars().count(), decoded.chars().last()),
                        (2, Some(expected_last)),
                        "set {} code {first:02x}{second:02x}",
                        set as char
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn bytes_outside_a_94_set_in_gr_become_replacement() -> Result<(), crate::DecodeError> {
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$)C\xa0\xb0\xa1\xff\xb0\xa1")?,
            "\u{fffd}가\u{fffd}가"
        );
        Ok(())
    }

    #[test]
    fn iso_8859_11() -> Result<(), crate::DecodeError> {
        assert_eq!(crate::compound_text_to_utf8(b"\x1b-T\xa1\xdf")?, "ก฿");
        Ok(())
    }

    #[test]
    fn jis_x0208_wave_dash_group_matches_libx11() -> Result<(), crate::DecodeError> {
        // libX11 encodes U+301C, U+2016 and U+2212 as these codes; U+FF5E, U+2225 and
        // U+FF0D go out in other character sets.
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$(B\x21\x41\x21\x42\x21\x5d")?,
            "〜‖−"
        );
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$)B\xa1\xc1\x1b$(B\x24\x2b\x21\x41")?,
            "〜か〜"
        );
        // libX11 never sends these three in this set, but it decodes them this way.
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$(B\x21\x71\x21\x72\x22\x4c")?,
            "¢£¬"
        );
        Ok(())
    }

    #[test]
    fn c1_controls_pass_through_whatever_gr_is() -> Result<(), crate::DecodeError> {
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b-M\x80\xd0\x9f")?,
            "\u{80}Ğ\u{9f}"
        );
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$(B\x46\x7c\x85\x4b\x5c")?,
            "日\u{85}本"
        );
        Ok(())
    }

    #[test]
    fn incomplete_multibyte_character_becomes_replacement() -> Result<(), crate::DecodeError> {
        assert_eq!(crate::compound_text_to_utf8(b"\x1b$(B\x46")?, "\u{fffd}");
        assert_eq!(crate::compound_text_to_utf8(b"\x1b$)C\xb0")?, "\u{fffd}");
        assert_eq!(crate::compound_text_to_utf8(b"\x1b$(D\x30")?, "\u{fffd}");
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b$(B\x46\x7c\x4b \x4b\x5c")?,
            "日\u{fffd} 本"
        );
        Ok(())
    }

    #[test]
    fn designation_inside_utf8_takes_effect_after_return() -> Result<(), crate::DecodeError> {
        // Both behave like libX11: the text stays UTF-8 until the return.
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b%Gx\x1b-B\x1b%@\xa1")?,
            "xĄ"
        );
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b%G\xe3\x81\x82\x1b$(BF|\x1b%@F|")?,
            "あF|日"
        );
        assert_eq!(
            crate::compound_text_to_utf8(b"\x1b%Gx\x1b$(B\xe3\x81\x82\x1b%@")?,
            "xあ"
        );
        // So bytes of the designated set are not valid there.
        assert!(matches!(
            crate::compound_text_to_utf8(b"\x1b%G\x1b(B\xe9"),
            Err(crate::DecodeError::Utf8Error(_))
        ));
        Ok(())
    }
}

//! Telnet local-echo formatter matching Electron `components/terminal/runtime/telnetLocalEcho.ts`.

/// Format user terminal input for local display when Telnet local echo is active.
///
/// Mirrors `formatTelnetLocalEcho`:
/// - `\r`, `\n`, `\r\n` -> `\r\n`
/// - `\x1b[` / `\x1bO` CSI/SS3 sequences -> stripped up through final byte `0x40..=0x7e`
/// - other `\x1b<c>` 2-char escape sequences -> stripped
/// - `\x7f` / `\x08` -> `\b \b`
/// - `\x03` -> `^C`
/// - printable scalars (`>= ' '`) -> kept verbatim; other C0 controls -> omitted.
pub fn format_telnet_local_echo(data: &str) -> String {
    let mut output = String::with_capacity(data.len());
    let mut chars = data.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '\r' => {
                output.push_str("\r\n");
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
            }
            '\n' => output.push_str("\r\n"),
            '\x1b' => match chars.peek() {
                Some('[' | 'O') => {
                    chars.next();
                    for next in chars.by_ref() {
                        if ('@'..='~').contains(&next) {
                            break;
                        }
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            },
            '\x7f' | '\x08' => output.push_str("\x08 \x08"),
            '\x03' => output.push_str("^C"),
            c if c >= ' ' => output.push(c),
            _ => {}
        }
    }
    output
}

#[cfg(test)]
mod tests {
    use super::format_telnet_local_echo;

    #[test]
    fn formats_line_endings_backspace_ctrl_c_and_printable_text() {
        assert_eq!(format_telnet_local_echo("hello"), "hello");
        assert_eq!(format_telnet_local_echo("a\rb\nc\r\nd"), "a\r\nb\r\nc\r\nd");
        assert_eq!(format_telnet_local_echo("\x7f\x08"), "\x08 \x08\x08 \x08");
        assert_eq!(format_telnet_local_echo("\x03"), "^C");
        assert_eq!(format_telnet_local_echo("中文 test"), "中文 test");
        assert_eq!(format_telnet_local_echo("\t\x00\x01ok"), "ok");
    }

    #[test]
    fn strips_ansi_csi_ss3_and_two_byte_escape_sequences() {
        assert_eq!(format_telnet_local_echo("\x1b[A\x1b[1;5C\x1bOA"), "");
        assert_eq!(format_telnet_local_echo("ls\x1b[D\r"), "ls\r\n");
        assert_eq!(format_telnet_local_echo("\x1bb\x1bfword"), "word");
        assert_eq!(format_telnet_local_echo("tail\x1b"), "tail");
    }
}

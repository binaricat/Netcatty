use xim_ctext::compound_text_to_utf8;

#[test]
fn libpinyin_preedit_and_commit() {
    // IBus on X11 switches character sets while composing `nihao`.
    for (text, expected) in [
        (b"\x1b$(BG/".as_slice(), "年"),
        (b"\x1b$(ADc", "你"),
        (b"\x1b$(ADc\x1b$(B9%", "你好"),
    ] {
        assert_eq!(compound_text_to_utf8(text).unwrap(), expected);
    }
}

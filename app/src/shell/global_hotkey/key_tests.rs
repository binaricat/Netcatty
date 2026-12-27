use super::*;

#[cfg(target_os = "macos")]
#[test]
fn recorded_navigation_and_extended_function_keys_have_carbon_codes() {
    for (token, expected) in [
        ("Insert", 0x72),
        ("Home", 0x73),
        ("End", 0x77),
        ("PageUp", 0x74),
        ("PageDown", 0x79),
        ("f13", 0x69),
        ("F14", 0x6B),
        ("F15", 0x71),
        ("F16", 0x6A),
        ("F17", 0x40),
        ("F18", 0x4F),
        ("F19", 0x50),
        ("F20", 0x5A),
    ] {
        let hotkey = parse_global_hotkey(&format!("⌃ + {token}")).unwrap();
        assert!(hotkey.modifiers.ctrl);
        assert_eq!(
            macos_carbon::macos_virtual_keycode(&hotkey.key),
            Some(expected),
            "{token}"
        );
    }
    assert_eq!(macos_carbon::macos_virtual_keycode("F21"), None);
}

#[cfg(target_os = "linux")]
#[test]
fn recorded_extended_keys_have_x11_keysyms() {
    let keysym = |s: &str| {
        let parsed = parse_global_hotkey(&format!("Ctrl + {s}")).unwrap();
        linux_x11::x11_keysym_and_modifiers(&parsed).map(|pair| pair.0)
    };
    assert_eq!(keysym("Insert"), Some(0xff63));
    assert_eq!(keysym("F"), Some(b'f' as u32));
    assert_eq!(keysym("F1"), Some(0xffbe));
    assert_eq!(keysym("f13"), Some(0xffca));
    assert_eq!(keysym("F24"), Some(0xffd5));
    assert_eq!(keysym("F25"), None);
}

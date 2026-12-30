use super::*;
#[test]
fn archive_formats_preserve_case_and_resolve_posix_names() {
    for (ext, cmd, flag) in [
        ("tar", "tar -xvf", "-C"),
        ("tgz", "tar -xvzf", "-C"),
        ("TAR.GZ", "tar -xvzf", "-C"),
        ("tbz2", "tar -xvjf", "-C"),
        ("tar.bz2", "tar -xvjf", "-C"),
        ("tar.xz", "tar -xvJf", "-C"),
        ("ZIP", "unzip", "-d"),
    ] {
        let token = find_archive_tokens(&format!("../sub/./包.{ext}"))
            .pop()
            .unwrap();
        assert_eq!(token.extract_command(None), None);
        assert_eq!(
            token.extract_command(Some("/work/test")),
            Some(format!("{cmd} '/work/sub/包.{ext}' {flag} '/work/sub'"))
        );
    }
    assert_eq!(
        find_archive_tokens("/a.tar")[0]
            .extract_command(None)
            .unwrap(),
        "tar -xvf '/a.tar' -C '/'"
    );
}
#[test]
fn archive_quotes_escape_and_reject_ambiguous_tokens() {
    let text = r#"包 “x y.zip” 'two files.tar' my\ file.tgz "it's $(x).tar.gz""#;
    let tokens = find_archive_tokens(text);
    assert_eq!(tokens.len(), 4);
    assert_eq!(&text[tokens[0].span.clone()], "“x y.zip”");
    assert_eq!(tokens[2].path, "my file.tgz");
    assert_eq!(
        tokens[3].extract_command(Some("/work")).unwrap(),
        r#"tar -xvzf '/work/it'\''s $(x).tar.gz' -C '/work'"#
    );
    for unsafe_text in [
        "x.rar",
        "a.gz",
        ".tar",
        ".tar.gz",
        "~/a.tar",
        "http://h/x.zip",
        "s:a.zip",
        "x!.tar",
        "fish\\name.zip",
        "a?.zip",
        "a[.zip",
        "a*.zip",
        "'open.zip",
        "a\x1b.tar",
    ] {
        assert!(find_archive_tokens(unsafe_text).is_empty(), "{unsafe_text}");
    }
    for cwd in ["/unsafe\rname", "/bad\x1b", "/a!", "/star*"] {
        assert!(tokens[0].extract_command(Some(cwd)).is_none());
    }
}

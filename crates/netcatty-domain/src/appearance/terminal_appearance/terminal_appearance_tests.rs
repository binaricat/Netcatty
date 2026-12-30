use super::*;

#[cfg(test)]
mod installed_font_tests{
    use super::*;
    #[test]
    fn installed_fonts_share_original_identifiers_and_filters(){
        let fonts=available_terminal_fonts(["MENLO","Iosevka Term","IOSEVKA TERM","Retro-Console","Monograph","San Francisco","Fixedsys Excelsior"]);
        let local:Vec<_>=fonts.iter().filter(|f|f.id.starts_with("local-")).map(|f|f.id.as_str()).collect();
        assert_eq!(local,["local-Iosevka Term","local-Retro-Console","local-Fixedsys Excelsior"]);
        assert_eq!(fonts.len(),TERMINAL_FONTS.len()+3);
    }
}

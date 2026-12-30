use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::io::{BufWriter, Write};
use std::path::Path;

const LOCALES: &[(&str, &str)] = &[
    ("AR", "ar"),
    ("EN", "en"),
    ("ES", "es"),
    ("KO", "ko"),
    ("RU", "ru"),
    ("ZH_CN", "zh-CN"),
    ("ZH_TW", "zh-TW"),
];

fn main() {
    let out_dir = env::var("OUT_DIR").expect("OUT_DIR");
    let out_path = Path::new(&out_dir).join("i18n_tables.rs");
    let file = fs::File::create(&out_path).expect("create i18n_tables.rs");
    let mut w = BufWriter::new(file);

    for &(const_name, id) in LOCALES {
        let rel_path = format!("assets/locales/{id}.json");
        println!("cargo:rerun-if-changed={rel_path}");
        let raw = fs::read_to_string(&rel_path)
            .unwrap_or_else(|e| panic!("failed to read {rel_path}: {e}"));
        let map: BTreeMap<String, String> = serde_json::from_str(&raw)
            .unwrap_or_else(|e| panic!("invalid JSON in {rel_path}: {e}"));
        writeln!(w, "static {const_name}: &[(&str, &str)] = &[").unwrap();
        for (k, v) in &map {
            writeln!(w, "    ({k:?}, {v:?}),").unwrap();
        }
        writeln!(w, "];").unwrap();
    }
    w.flush().unwrap();
}

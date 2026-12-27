//! Match Electron's compareDirectoryTraversalPaths when upgrading a journal
//! and when walking the source again. File list sorting preferences do not apply.
use super::traversal_key;
use icu_collator::{Collator, CollatorBorrowed};
use std::cmp::Ordering;

thread_local! {
    static NAMES: CollatorBorrowed<'static> = {
        let locale = sys_locale::get_locale().and_then(|name| name.parse::<icu_locale_core::Locale>().ok())
            .unwrap_or(icu_locale_core::locale!("en"));
        Collator::try_new(locale.into(), Default::default()).expect("bundled locale data")
    };
}

pub(super) fn compare(left: &str, right: &str) -> Ordering {
    NAMES.with(|names| compare_with(names, left, right))
}

fn compare_with(names: &CollatorBorrowed<'_>, left: &str, right: &str) -> Ordering {
    let mut left = traversal_key(left);
    let mut right = traversal_key(right);
    loop {
        match (left.next(), right.next()) {
            (Some((file_a, a)), Some((file_b, b))) => {
                let ord = file_a.cmp(&file_b).then_with(|| {
                    if a == b {
                        Ordering::Equal
                    } else {
                        names.compare(a, b)
                    }
                });
                if ord != Ordering::Equal {
                    return ord;
                }
            }
            (None, None) => return Ordering::Equal,
            (None, _) => return Ordering::Less,
            (_, None) => return Ordering::Greater,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::DirectoryCheckpoint;
    use super::*;

    #[test]
    fn electron_directory_first_lexical_order_for_mixed_names() {
        // Netcatty b7db0172e domain/sftpDirectoryCheckpoint.ts with en-US.
        let names = Collator::try_new(icu_locale_core::locale!("en-US").into(), Default::default())
            .unwrap();
        let mut files = [
            "Z.txt", "a.txt", "éclair", "f2", "f10", "z/b", "A/a", "a/z", "Résumé", "B", "r2/b",
            "r10/a", "k", "_start", "b", "a/t/z", "c", "abc", "C", "apple",
        ];
        files.sort_by(|a, b| compare_with(&names, a, b));
        assert_eq!(
            files,
            [
                "a/t/z", "a/z", "A/a", "r10/a", "r2/b", "z/b", "_start", "a.txt", "abc", "apple",
                "b", "B", "c", "C", "éclair", "f10", "f2", "k", "Résumé", "Z.txt"
            ]
        );
        assert_eq!(
            compare_with(&names, r"C:\a\\é", "C:/a/e\u{301}"),
            Ordering::Equal
        );
        let cp = DirectoryCheckpoint {
            version: 2,
            covered: 20,
            completed: 20,
            manifest: "07655dedd8729ce50adb761cbadbfbb7cb0e1426fe711a485fb03e4ece96f76a".into(),
        };
        assert!(cp.matches_sorted_prefix(&files.map(|name| (
            format!("/src/{name}"),
            format!("/dst/{name}"),
            10,
            101
        ))));
    }

    #[test]
    fn restores_electron_and_older_native_records_only_with_exact_metadata() {
        for (manifest, first) in [
            (
                "9a9418a17637a0f12216daa88b83f00d8149908f09549785927f9e4d45f539d6",
                "a.txt",
            ),
            (
                "2a2d9889718e6fb6bba104116e71665ba38c359bdd57f73ccd2deabbc6517b43",
                "Z.txt",
            ),
        ] {
            let cp = DirectoryCheckpoint {
                version: 2,
                covered: 2,
                completed: 2,
                manifest: manifest.into(),
            };
            let mut files = ["Z.txt", "a.txt"]
                .map(|name| (format!("/src/{name}"), format!("/dst/{name}"), 10, 101));
            assert!(cp.verify_prefix(&mut files));
            assert_eq!(files[0].0, format!("/src/{first}"));
            files[0].2 += 1;
            assert!(!cp.verify_prefix(&mut files));
        }
    }
}

//! Exercise the same descriptor query as zed-font-kit, including the case
//! where the array outlives the collection and the reverse destruction order.
use core_foundation::{array::CFArray, base::TCFType, dictionary::CFDictionary, string::CFString};
use core_text::{font_collection, font_descriptor};

fn lookup(family: &str, release_parent: bool) -> usize {
    let attrs = CFDictionary::from_CFType_pairs(&[(
        CFString::new("NSFontFamilyAttribute"),
        CFString::new(family).as_CFType(),
    )]);
    let desc = font_descriptor::new_from_attributes(&attrs);
    let collection = font_collection::new_from_descriptors(&CFArray::from_CFTypes(&[desc]));
    let first = collection.get_descriptors().expect("font lookup");
    let count = first.len();
    assert!(count > 0);
    if release_parent {
        drop(collection);
        assert!(!first.get(0).unwrap().family_name().is_empty());
    } else {
        drop(first);
        let second = collection.get_descriptors().expect("repeat font lookup");
        assert_eq!(second.len(), count);
        drop(collection);
        assert!(!second.get(0).unwrap().family_name().is_empty());
    }
    count as usize
}

fn main() {
    let family = std::env::args().nth(1).unwrap();
    let count = lookup(&family, true);
    for i in 1..100 {
        assert_eq!(lookup(&family, i % 2 == 0), count);
    }
    println!("verified {family}, {count} matching fonts, 100 rounds");
}

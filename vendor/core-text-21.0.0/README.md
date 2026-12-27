# core-text-rs

## Netcatty macOS patch

Based on the crates.io core-text 21.0.0 package (upstream b10f1efc48343fc5590127ec6d890ffbb8b5bd02,
archive SHA-256 a593227b66cbd4007b2a050dfdd9e1d1318311409c8d600dc82ba1b15ca9c130).
Keep upstream licensing and the generated manifest. Only the macOS path of
`CTFontCollection::get_descriptors` changes. The Create call already owns one
reference, like the retained result in objc2-core-text. Taking an additional
reference left an array alive per lookup on macOS 27.2.1.

[Apple ownership rules](https://developer.apple.com/library/archive/documentation/CoreFoundation/Conceptual/CFMemoryMgmt/Concepts/Ownership.html)
and [the collection API](https://developer.apple.com/documentation/coretext/ctfontcollectioncreatematchingfontdescriptors(_:)).

Check both descriptor lifetimes and the process leak report before dropping
this patch or changing the dependency version. See scripts/plugin-baseline/fonts.

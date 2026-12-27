# Netcatty local IronRDP PDU patch

Upstream package: ironrdp-pdu 0.11.0, from the official crates.io release,
published from Devolutions/IronRDP git revision
`b13befa0db86f48f523a0b2b007e399f9811e0ec` (crates/ironrdp-pdu).
Registry package SHA-256:
`52d2251374ed85a74ece0cbf582db91257d7b078aa377dd89feac649fb61769f`.
Upstream source package: https://crates.io/crates/ironrdp-pdu/0.11.0 .
The original MIT / Apache-2.0 license files and package metadata are retained.

This copy backports the compatibility fix from Netcatty Electron
[#4863](https://github.com/binaricat/Netcatty/pull/4863) for the
MS-RDPBCGR 2.2.10.1.1.2 LogonInfoVersion2 Size field.
Accept the documented fixed size (576) as well as the older 18-byte
header size. Reject all other values and retain all version, string-length,
and truncation checks. The encoder and other production code are unchanged.
There is an extra test-only dependency on the already locked ironrdp-bulk
0.2.0 for a real RDP5 compression round trip using the same share-data decode
entry point that IronRDP session uses after decompression.

Remove this local patch when the locked official crate contains the fix and
the parser and native RDP regression tests pass.

Standalone tests (including the upstream parser suite and Netcatty regressions):

```sh
cargo test --manifest-path vendor/ironrdp-pdu-0.11.0/Cargo.toml --locked --features std
```

The standalone test lock is separate from the application workspace lock.

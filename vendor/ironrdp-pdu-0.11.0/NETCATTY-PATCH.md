# Netcatty native IronRDP patches

Upstream package: ironrdp-pdu 0.11.0, from the official crates.io release,
published from Devolutions/IronRDP git revision
`b13befa0db86f48f523a0b2b007e399f9811e0ec` (crates/ironrdp-pdu).
Registry package SHA-256:
`52d2251374ed85a74ece0cbf582db91257d7b078aa377dd89feac649fb61769f`.
Upstream source package: https://crates.io/crates/ironrdp-pdu/0.11.0 .
The original MIT / Apache-2.0 license files and package metadata are retained.

The paired [ironrdp-connector 0.12.0](https://crates.io/crates/ironrdp-connector/0.12.0)
is from the same revision (registry SHA-256
`0c7dc2114dd834136536b8381219fd192ceeda66039b9c7f391a468e3d046271`).
Build the pair through the workspace `[patch.crates-io]` table.

Netcatty v1.2.4 `scripts/ironrdp-web-patches` 0004 and 0005 supply the
GCC length and certificate limits, Standard Security packet protection and
license public-key fallback. The native connector advertises those methods
only for Standard RDP, rejects a missing encryption method, and requires
Security Exchange before Client Info. The transport owns the cipher across
licensing, activation, normal I/O and reactivation. It decrypts once before
deferring interleaved frames. Standard Security does not authenticate the
server like TLS; it must be selected explicitly. Patch 0011 also allows
FreeRDP's version flag on ServerRedirect, without relaxing other PDU types.

This copy backports the compatibility fix from Netcatty Electron
[#4863](https://github.com/binaricat/Netcatty/pull/4863) for the
MS-RDPBCGR 2.2.10.1.1.2 LogonInfoVersion2 Size field.
Accept the documented fixed size (576) as well as the older 18-byte
header size. Reject all other values and retain all version, string-length,
and truncation checks. The LogonInfoVersion2 encoder is unchanged.
There is an extra test-only dependency on the already locked ironrdp-bulk
0.2.0 for a real RDP5 compression round trip using the same share-data decode
entry point that IronRDP session uses after decompression.

Remove local changes as upstream covers them and the parser and native RDP
regression tests pass, including `scripts/test-lab/rdp/echo-lab.sh`.

Standalone tests (including the upstream parser suite and Netcatty regressions):

```sh
cargo test --manifest-path vendor/ironrdp-pdu-0.11.0/Cargo.toml --locked --features std
```

The standalone test lock is separate from the application workspace lock.

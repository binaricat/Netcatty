# RDPSND Training Confirm

Source: [ironrdp-rdpsnd 0.11.0](https://crates.io/crates/ironrdp-rdpsnd/0.11.0),
SHA-256 `96e87a8b2a50e2be2203b7db13c6038b598f7b741080da5fc2854c111dbdc855`.
Only the upstream source changes from [IronRDP #2294](https://github.com/Devolutions/IronRDP/commit/f86e3c49f349127b7e7f3c737ca10de49cc20f8d)
are applied. The workspace tests the encoded reply in `native_rdp_audio.rs`.

[MS-RDPEA 2.2.3.2](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-rdpea/922a0b02-d8d7-4146-a79a-167de880ff36)
requires the client to echo the server's timestamp and packet size. Returning
only the decoded data length causes GNOME Remote Desktop to reject the reply.
Remove this patch when upgrading the IronRDP set together: rdpsnd 0.11.1
requires pdu 0.11.1, while this workspace patches pdu 0.11.0.

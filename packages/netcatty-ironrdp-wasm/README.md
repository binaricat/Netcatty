# @netcatty/ironrdp-wasm

Self-contained WebAssembly build of [Devolutions/IronRDP](https://github.com/Devolutions/IronRDP) `crates/ironrdp-web` for Netcatty's built-in RDP client.

- **Upstream commit:** `293cb4bee90baddfd7b8ea08d2f46e31947a3888`
- **License:** `MIT OR Apache-2.0` (see `LICENSE-MIT` and `LICENSE-APACHE`)
- **Patches applied** (under `scripts/ironrdp-web-patches/`):
  1. `0001-session-responsiveness.patch` — 16ms dirty-rectangle coalescing (`PaintTicker`) and cooperative event-loop yielding every 16 frames so rapid screen updates do not starve DOM keyboard/mouse input.
  2. `0002-load-balance-info-and-shell.patch` — Exposes `load_balance_info`, `alternate_shell`, and `work_dir` extensions on `SessionBuilder` for JumpServer Razor and RDS Connection Broker routing.
  3. `0003-rdpdr-drives-and-multimonitor.patch` — Adds `WasmDriveBackend` for MS-RDPEFS drive redirection (`rdpdr_drives`, `rdpdr_request_callback`, `rdpdr_response`, `rdpdr_add_drive`, `rdpdr_remove_drive`, composing cleanly with audio and printer redirection) and MS-RDPEDISP multi-monitor layout extensions (`set_monitor_layout`, `display_control_caps_callback`).
  4. `0004-standard-rdp-security.patch` — Fixes `ConferenceCreateRequest` GCC `connectPDU` PER length encoding, raises `ServerSecurityData` certificate size limits, and adds Standard RDP Security (MS-RDPBCGR 5.3) with 40/56/128-bit RC4 (standard & salted MAC, 4096-packet key update) and FIPS (3DES-EDE3-CBC + HMAC-SHA1) across Slow-Path, Fast-Path, and Deactivation-Reactivation, plus `security_info_callback`.
  5. `0005-license-request-fallback-public-key.patch` — Reuses the server public key from Standard RDP Server Security Data when the Server License Request omits its certificate, for both new and cached license responses.
  6. `0006-tolerate-late-font-map.patch` — Tolerates a Font Map PDU after connection finalization.
  7. `0007-queue-synchronize-lock-keys.patch` — Routes `Session::synchronize_lock_keys` through `input_events_tx` (`RdpInputEvent::FastPath`) so lock-key Synchronize PDUs preserve strict FIFO ordering with queued `apply_inputs` scancodes across cooperative yields and reactivation.
  8. `0008-preserve-connect-leftover-and-early-fastpath.patch` — Preserves buffered `LocalFuturesFramed` leftover bytes across the `connect()` to `Session::run()` handoff (preventing framing and stream-cipher desync when servers like xrdp pipeline initial frames behind Font Map) and decrypts/discards early Fast-Path frames during Standard RDP connection finalization.
  9. `0009-preserve-non-io-channel-pdus-during-activation.patch` — Buffers interleaved non-I/O-channel PDUs (negotiated static virtual channels such as `rdpdr`/`drdynvc` and message-channel PDUs such as `Heartbeat`) in FIFO order during initial activation and Deactivation-Reactivation instead of passing them to `ShareControlHeader::decode` (fixes JumpServer Razor / FreeRDP proxy `invalid pdu_type at offset 6`).
  10. `0010-accept-logon-info-v2-fixed-size.patch` — Accepts both the MS-RDPBCGR 2.2.10.1.1.2 `Size` value (`0x0240` / 576 bytes) and Windows's `0x0012` (18 bytes) when decoding `LogonInfoVersion2` (fixes JumpServer RDP post-login `invalid logon info size`).
  11. `0011-follow-server-redirection.patch` — Accepts FreeRDP / GNOME Remote Desktop `PROTOCOL_VERSION` (`0x0010`) on `ShareControlPduType::ServerRedirect` (`0x001A`) and exposes `server_redirection_callback`, `redirected_session_id`, and `redirection_password_cookie` on `SessionBuilder` so Netcatty can follow server-initiated session redirections and GNOME Remote Desktop handovers.
  12. `0012-preserve-early-graphics.patch` — Preserves Fast-Path updates during initial connection finalization and replays them in wire order with deferred channel frames after Font Map.

## Rebuilding

```bash
./scripts/build-ironrdp-wasm.sh
```

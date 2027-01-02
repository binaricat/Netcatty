# OpenVPN routes

Netcatty can open selected TCP connections through OpenVPN without installing a VPN client, a TUN driver or system routes. The desktop embeds OpenVPN 3 Core and runs an IPv4 stack in the app. Other applications keep their normal network connections.

## Connect a host or group

1. Open **Vaults → Proxies → Add Proxy**. Choose **OpenVPN** as the type and give it a name.
2. Browse to a trusted, self-contained `.ovpn` file. Keep the file in place. Include the CA, client certificate and key inline where required. For password authentication, enter the VPN credentials or choose a saved identity.
3. Save the profile. In the host or group proxy settings, select it under **Saved proxy**. Hosts inherit the group route unless they select their own route or **Direct**.
4. Connect to the private IPv4 address or a hostname served by the VPN's DNS servers. The VPN starts on demand. SSH authentication and host-key verification still happen separately.

The vault stores a device-local reference to the original file. Moving the file or syncing a profile to a new device requires selecting the file again. The file contents never go into the portable vault. Username and password follow the usual proxy credential and export settings. CSV exports keep the profile ID. A missing profile or unreadable file stops the dial.

## Routing and limitations

- SSH, SFTP, SSH forwarding, the SSH-backed host browser, Telnet and the native remote desktop dialer use the selected route. Concurrent sockets with the same profile and credentials share a tunnel on the same runtime. Closing one socket leaves the others connected. The tunnel stops when its last socket closes, including any parked SSH transport.
- The VPN occupies the proxy selection. For jump chains, the first TCP connection uses the VPN. Later hops run over SSH. Conflicting VPN selections are rejected.
- The VPN server's own hostname uses normal system resolution. Destination names use only IPv4 DNS servers supplied through the tunnel. If none are available, use an IPv4 address.
- This version requires a TUN profile and IPv4 destinations. Use inline keys without a passphrase. External PKI, interactive challenges, Mosh and EternalTerminal are unsupported. Netcatty does not run profile scripts.
- Choose **Direct** or remove the assignment only if connecting outside the VPN is intended. Deleting a profile unlinks the hosts and groups shown in the confirmation.

## Testing a Windows build with a disposable vault

Build from the repository root with the checked-in lockfile. The OpenVPN 0.1.0 bindings require OpenSSL 3. Updating `openssl-sys` to 0.9.119 pulls in OpenSSL 4, whose certificate APIs are incompatible with the bundled OpenVPN headers.

Use Rustup with the MSVC toolchain, Visual Studio C++ Build Tools, CMake, NASM and Strawberry Perl. If Git's Perl comes first on PATH, set `$env:OPENSSL_SRC_PERL` to the full path of Strawberry's `perl.exe`. Close Netcatty including the tray icon, then run in a fresh PowerShell window:

```powershell
rustup toolchain install 1.100.1 --profile minimal
$env:CMAKE_POLICY_VERSION_MINIMUM = "3.5"
$env:NETCATTY_UI_TEST_PROFILE = Join-Path $env:TEMP ("netcatty-vpn-" + [guid]::NewGuid())
cargo +1.100.1 run --locked -p netcatty-gpui --bin netcatty-gpui --features ui-tests
```

Keep both the profile variable and `--features ui-tests`. Together they open a separate vault and settings directory with credentials held in memory. An empty vault is expected. Use test credentials and leave sync off. The test directory remains on disk after exit. For restart tests with saved credentials, use a separate Windows account and a normal build.

## Verification

Run `cargo test --locked -p netcatty-transport --lib openvpn` for offline checks. On Linux, `scripts/test-openvpn-linux.sh` creates a disposable OpenVPN server and DNS and TCP fixtures in a private network namespace. It requires user namespaces, TUN support on the server side, OpenVPN 2.6 or newer, OpenSSL, Python 3 and iproute2.

For a desktop smoke test, assign a group profile to a private SSH host, open a terminal and SFTP together, then close one and transfer a file on the other. Restart the app and check the saved route. With all sessions closed, temporarily move the profile and confirm the next connection fails. Restore the file before reconnecting.

/**
 * Proxy Utilities - Shared proxy socket creation for SSH connections
 * Extracted from sshBridge.cjs and sftpBridge.cjs to eliminate code duplication
 */

const net = require("node:net");
const { spawn } = require("node:child_process");
const { Duplex } = require("node:stream");
const { enableTcpNoDelay } = require("./tcpNoDelay.cjs");

function quotePosixShellArg(value) {
    return "'" + String(value).replace(/'/g, "'\\''") + "'";
}

function quoteWindowsCmdArg(value) {
    const text = String(value);
    if (/[\0\r\n"%!]/.test(text)) {
        throw new Error("ProxyCommand target contains characters that cannot be safely substituted on Windows");
    }
    return `"${text}"`;
}

function quoteShellArg(value, platform = process.platform) {
    return platform === "win32" ? quoteWindowsCmdArg(value) : quotePosixShellArg(value);
}

function substituteProxyCommand(command, targetHost, targetPort, options = {}) {
    const platform = options.platform || process.platform;
    return String(command || "").replace(/%%|%h|%p/g, (token) => {
        if (token === "%%") return "%";
        if (token === "%h") return quoteShellArg(targetHost, platform);
        if (token === "%p") return quoteShellArg(targetPort, platform);
        return token;
    });
}

function createProcessSocket(child) {
    let proxyReady = false;
    const proxyReadyCallbacks = new Set();
    const markProxyReady = () => {
        if (proxyReady) return;
        proxyReady = true;
        for (const callback of proxyReadyCallbacks) callback();
        proxyReadyCallbacks.clear();
    };
    const socket = new Duplex({
        read() {
            child.stdout.resume();
        },
        write(chunk, encoding, callback) {
            if (!child.stdin.writable) {
                callback(new Error("ProxyCommand stdin is not writable"));
                return;
            }
            if (child.stdin.write(chunk, encoding)) {
                callback();
            } else {
                child.stdin.once("drain", callback);
            }
        },
        final(callback) {
            child.stdin.end(callback);
        },
        destroy(error, callback) {
            proxyReadyCallbacks.clear();
            try { child.stdin.destroy(); } catch { /* ignore */ }
            try { child.stdout.destroy(); } catch { /* ignore */ }
            if (!child.killed) {
                try { child.kill(); } catch { /* ignore */ }
            }
            callback(error);
        },
    });
    socket.setNoDelay = () => socket;
    socket.setKeepAlive = () => socket;
    socket.setTimeout = () => socket;
    socket.__netcattyOnProxyReady = (callback) => {
        if (proxyReady) queueMicrotask(callback);
        else proxyReadyCallbacks.add(callback);
    };

    child.stdout.on("data", (chunk) => {
        markProxyReady();
        if (!socket.push(chunk)) child.stdout.pause();
    });
    child.stdout.on("end", () => socket.push(null));
    child.stdout.on("error", (err) => socket.destroy(err));
    child.stdin.on("error", (err) => socket.destroy(err));

    return socket;
}

function runWhenProxyConnectionReady(socket, callback) {
    if (typeof socket?.__netcattyOnProxyReady === "function") {
        socket.__netcattyOnProxyReady(callback);
        return;
    }
    callback();
}

// Bytes after the proxy reply (often the SSH banner) can share the reply's
// TCP packet. Put them back for ssh2. Pause first so the tail stays queued
// until the SSH client resumes the socket.
function restoreTrailingSocketBytes(socket, trailing) {
    if (!trailing || trailing.length === 0) return;
    socket.pause();
    socket.unshift(Buffer.from(trailing));
}

// SOCKS5 connect reply: VER REP RSV ATYP BND.ADDR BND.PORT.
// Returns the reply size, null when the buffer is short, or -1 when ATYP is
// not a form we can bound.
function socks5ConnectReplyLength(buffer) {
    if (buffer.length < 4) return null;
    const addressType = buffer[3];
    let addressLength;
    if (addressType === 0x01) addressLength = 4;
    else if (addressType === 0x04) addressLength = 16;
    else if (addressType === 0x03) {
        if (buffer.length < 5) return null;
        addressLength = 1 + buffer[4];
    } else {
        return -1;
    }
    const total = 4 + addressLength + 2;
    return buffer.length < total ? null : total;
}

function ipv6ToBytes(address) {
    let text = address;
    const lastColon = text.lastIndexOf(":");
    const tail = text.slice(lastColon + 1);
    if (net.isIPv4(tail)) {
        // IPv4-suffixed form such as ::ffff:192.0.2.1.
        const [a, b, c, d] = tail.split(".").map(Number);
        text = `${text.slice(0, lastColon + 1)}${((a << 8) | b).toString(16)}:${((c << 8) | d).toString(16)}`;
    }
    const [head, rest] = text.split("::");
    const headGroups = head ? head.split(":") : [];
    const restGroups = rest === undefined ? [] : (rest ? rest.split(":") : []);
    const zeroGroups = rest === undefined ? 0 : 8 - headGroups.length - restGroups.length;
    const groups = [...headGroups, ...Array(zeroGroups).fill("0"), ...restGroups];
    const bytes = Buffer.alloc(16);
    groups.forEach((group, index) => bytes.writeUInt16BE(parseInt(group, 16), index * 2));
    return bytes;
}

// SOCKS5 DST.ADDR (ATYP + address). IP literals use the IPv4/IPv6 address
// types: some proxies treat an IP sent as a domain name (ATYP 0x03)
// differently, e.g. resolving or routing it as a host name.
function socks5TargetAddress(targetHost) {
    const host = String(targetHost);
    if (net.isIPv4(host)) {
        return Buffer.from([0x01, ...host.split(".").map(Number)]);
    }
    const unbracketed = host.startsWith("[") && host.endsWith("]") ? host.slice(1, -1) : host;
    // Keep zone ids (fe80::1%en0) on the name path: ATYP 0x04 cannot carry them.
    if (!unbracketed.includes("%") && net.isIPv6(unbracketed)) {
        return Buffer.concat([Buffer.from([0x04]), ipv6ToBytes(unbracketed)]);
    }
    const hostBuf = Buffer.from(host);
    return Buffer.concat([Buffer.from([0x03, hostBuf.length]), hostBuf]);
}

function createProxyCommandSocket(proxy, targetHost, targetPort, options = {}) {
    const command = substituteProxyCommand(proxy.command, targetHost, targetPort, { platform: process.platform }).trim();
    if (!command) return Promise.reject(new Error("ProxyCommand is required"));

    // Keep SSH ProxyCommand on the launch-time proxy env. App-level Direct/Custom
    // rewrites process.env for Node HTTP clients only and must not change SSH.
    const { buildTerminalProcessEnv } = require("./httpNetworkProxyBridge.cjs");
    const child = spawn(command, {
        shell: true,
        stdio: ["pipe", "pipe", "pipe"],
        windowsHide: true,
        env: buildTerminalProcessEnv(process.env),
    });
    const socket = createProcessSocket(child);
    const timeoutMs = Number.isFinite(options.timeoutMs) && options.timeoutMs > 0
        ? Number(options.timeoutMs)
        : 0;
    let settled = false;
    let stderr = "";
    let timeoutId = null;

    const clearConnectTimeout = () => {
        if (!timeoutId) return;
        clearTimeout(timeoutId);
        timeoutId = null;
    };

    child.stderr?.on("data", (chunk) => {
        stderr = (stderr + chunk.toString()).slice(-4096);
    });
    child.stdout.once("data", clearConnectTimeout);
    child.once("close", clearConnectTimeout);

    if (timeoutMs) {
        timeoutId = setTimeout(() => {
            const err = new Error(`ProxyCommand connection timeout to ${targetHost}:${targetPort}`);
            socket.destroy(err);
        }, timeoutMs);
        timeoutId.unref?.();
    }

    return new Promise((resolve, reject) => {
        child.once("error", (err) => {
            clearConnectTimeout();
            if (settled) {
                socket.destroy(err);
                return;
            }
            settled = true;
            reject(err);
        });
        child.once("spawn", () => {
            settled = true;
            try { options.onSocket?.(socket); } catch { /* ignore */ }
            resolve(socket);
        });
        child.once("close", (code, signal) => {
            if (code === 0 || socket.destroyed) return;
            const detail = stderr.trim() ? `: ${stderr.trim()}` : "";
            const err = new Error(`ProxyCommand exited ${signal ? `with signal ${signal}` : `with code ${code}`}${detail}`);
            if (!settled) {
                settled = true;
                reject(err);
            } else {
                socket.destroy(err);
            }
        });
    }).catch((err) => {
        clearConnectTimeout();
        try { child.kill(); } catch { /* ignore */ }
        throw err;
    });
}

function createVpnSocket(vpnConfig, targetHost, targetPort, options = {}) {
    const { defaultVpnTunnelPool } = require("./vpnBridge/vpnTunnelPool.cjs");
    const { onSocket, timeoutMs } = options;
    return defaultVpnTunnelPool.dialTcp(vpnConfig, targetHost, targetPort, { timeoutMs }).then((socket) => {
        try { onSocket?.(socket); } catch { /* ignore */ }
        return socket;
    });
}

function connectBaseSocket(host, port, options = {}) {
    if (options.vpnConfig) {
        return createVpnSocket(options.vpnConfig, host, port, {
            timeoutMs: options.timeoutMs,
            onSocket: options.onSocket,
        });
    }
    return new Promise((resolve, reject) => {
        const sock = net.connect(port, host, () => {
            enableTcpNoDelay(sock);
            sock.removeListener("error", onError);
            resolve(sock);
        });
        enableTcpNoDelay(sock);
        try { options.onSocket?.(sock); } catch { /* ignore */ }
        const onError = (err) => reject(err);
        sock.once("error", onError);
    });
}

function createRoutedSocket({ vpnConfig, proxyConfig, targetHost, targetPort, timeoutMs, onSocket }) {
    if (proxyConfig) {
        return createProxySocket(proxyConfig, targetHost, targetPort, {
            timeoutMs,
            onSocket,
            vpnConfig,
        });
    }
    if (vpnConfig) {
        return createVpnSocket(vpnConfig, targetHost, targetPort, {
            timeoutMs,
            onSocket,
        });
    }
    return null;
}

/**
 * Create a socket through a proxy (HTTP CONNECT or SOCKS5), optionally over a VPN tunnel.
 * @param {Object} proxy - Proxy configuration
 * @param {string} proxy.type - 'http' or 'socks5'
 * @param {string} proxy.host - Proxy host
 * @param {number} proxy.port - Proxy port
 * @param {string} [proxy.username] - Optional username for auth
 * @param {string} [proxy.password] - Optional password for auth
 * @param {string} targetHost - Target host to connect through proxy
 * @param {number} targetPort - Target port to connect through proxy
 * @param {Object} [options]
 * @param {(socket: net.Socket) => void} [options.onSocket] - Called immediately with the underlying socket
 * @param {Object} [options.vpnConfig] - Optional VPN tunnel config to dial the proxy server through
 * @returns {Promise<net.Socket>} Connected socket through proxy
 */
function createProxySocket(proxy, targetHost, targetPort, options = {}) {
    const { onSocket, vpnConfig } = options;
    if (proxy.type === 'command') {
        if (vpnConfig) {
            return Promise.reject(
                new Error('ProxyCommand cannot be combined with a Netcatty VPN profile because external proxy commands bypass the in-app VPN tunnel.'),
            );
        }
        return createProxyCommandSocket(proxy, targetHost, targetPort, options);
    }
    return new Promise((resolve, reject) => {
        const timeoutMs = Number.isFinite(options.timeoutMs) && options.timeoutMs > 0
            ? Number(options.timeoutMs)
            : 0;
        let settled = false;
        let timeoutId = null;
        let socket = null;

        const clearHandshakeTimeout = () => {
            if (timeoutId) {
                clearTimeout(timeoutId);
                timeoutId = null;
            }
        };
        const settleResolve = () => {
            if (settled) return;
            settled = true;
            clearHandshakeTimeout();
            resolve(socket);
        };
        const settleReject = (err) => {
            if (settled) return;
            settled = true;
            clearHandshakeTimeout();
            try { socket?.destroy?.(); } catch { /* ignore */ }
            reject(err);
        };
        const armHandshakeTimeout = () => {
            if (!timeoutMs) return;
            timeoutId = setTimeout(() => {
                settleReject(new Error(`Proxy connection timeout to ${targetHost}:${targetPort}`));
            }, timeoutMs);
            timeoutId.unref?.();
        };

        const runHttpHandshake = (sock) => {
            socket = sock;
            socket.on('error', settleReject);
            enableTcpNoDelay(socket);
            let authHeader = '';
            if (proxy.username && proxy.password) {
                const auth = Buffer.from(`${proxy.username}:${proxy.password}`).toString('base64');
                authHeader = `Proxy-Authorization: Basic ${auth}\r\n`;
            }
            const connectRequest = `CONNECT ${targetHost}:${targetPort} HTTP/1.1\r\nHost: ${targetHost}:${targetPort}\r\n${authHeader}\r\n`;
            socket.write(connectRequest);

            let pending = Buffer.alloc(0);
            const onData = (data) => {
                pending = pending.length === 0 ? data : Buffer.concat([pending, data]);
                const headerEnd = pending.indexOf('\r\n\r\n');
                if (headerEnd === -1) return;
                socket.removeListener('data', onData);
                const header = pending.toString('latin1', 0, headerEnd);
                if (header.startsWith('HTTP/1.1 200') || header.startsWith('HTTP/1.0 200')) {
                    restoreTrailingSocketBytes(socket, pending.subarray(headerEnd + 4));
                    settleResolve();
                } else {
                    settleReject(new Error(`HTTP proxy error: ${header.split('\r\n')[0]}`));
                }
            };
            socket.on('data', onData);
        };

        const runSocks5Handshake = (sock) => {
            socket = sock;
            socket.on('error', settleReject);
            enableTcpNoDelay(socket);
            const authMethods = proxy.username && proxy.password ? [0x00, 0x02] : [0x00];
            socket.write(Buffer.from([0x05, authMethods.length, ...authMethods]));

            let step = 'greeting';
            let connectReply = Buffer.alloc(0);
            const sendConnectRequest = () => {
                // SOCKS5 connect request
                const request = Buffer.concat([
                    Buffer.from([0x05, 0x01, 0x00]),
                    socks5TargetAddress(targetHost),
                    Buffer.from([(targetPort >> 8) & 0xff, targetPort & 0xff])
                ]);
                socket.write(request);
            };
            const onData = (data) => {
                if (step === 'greeting') {
                    if (data[0] !== 0x05) {
                        settleReject(new Error('Invalid SOCKS5 response'));
                        return;
                    }
                    const method = data[1];
                    if (method === 0x02 && proxy.username && proxy.password) {
                        step = 'auth';
                        const userBuf = Buffer.from(proxy.username);
                        const passBuf = Buffer.from(proxy.password);
                        socket.write(Buffer.concat([
                            Buffer.from([0x01, userBuf.length]),
                            userBuf,
                            Buffer.from([passBuf.length]),
                            passBuf,
                        ]));
                    } else if (method === 0x00) {
                        step = 'connect';
                        sendConnectRequest();
                    } else {
                        settleReject(new Error('SOCKS5 authentication method not supported'));
                    }
                } else if (step === 'auth') {
                    if (data[1] !== 0x00) {
                        settleReject(new Error('SOCKS5 authentication failed'));
                        return;
                    }
                    step = 'connect';
                    sendConnectRequest();
                } else if (step === 'connect') {
                    connectReply = connectReply.length === 0
                        ? data
                        : Buffer.concat([connectReply, data]);
                    const replyLength = socks5ConnectReplyLength(connectReply);
                    if (replyLength === null) return;
                    socket.removeListener('data', onData);
                    if (replyLength < 0) {
                        settleReject(new Error('Invalid SOCKS5 connect reply'));
                        return;
                    }
                    if (connectReply[1] === 0x00) {
                        restoreTrailingSocketBytes(socket, connectReply.subarray(replyLength));
                        settleResolve();
                    } else {
                        const errors = {
                            0x01: 'General failure',
                            0x02: 'Connection not allowed',
                            0x03: 'Network unreachable',
                            0x04: 'Host unreachable',
                            0x05: 'Connection refused',
                            0x06: 'TTL expired',
                            0x07: 'Command not supported',
                            0x08: 'Address type not supported',
                        };
                        settleReject(new Error(`SOCKS5 error: ${errors[connectReply[1]] || 'Unknown'}`));
                    }
                }
            };
            socket.on('data', onData);
        };

        const trackSocket = (s) => {
            if (settled) {
                try { s?.destroy?.(); } catch { /* ignore */ }
                return;
            }
            socket = s;
            try { onSocket?.(s); } catch { /* ignore */ }
        };

        if (proxy.type === 'http') {
            armHandshakeTimeout();
            connectBaseSocket(proxy.host, proxy.port, { vpnConfig, timeoutMs, onSocket: trackSocket })
                .then((sock) => {
                    if (settled) {
                        try { sock.destroy(); } catch { /* ignore */ }
                        return;
                    }
                    runHttpHandshake(sock);
                })
                .catch(settleReject);
        } else if (proxy.type === 'socks5') {
            armHandshakeTimeout();
            connectBaseSocket(proxy.host, proxy.port, { vpnConfig, timeoutMs, onSocket: trackSocket })
                .then((sock) => {
                    if (settled) {
                        try { sock.destroy(); } catch { /* ignore */ }
                        return;
                    }
                    runSocks5Handshake(sock);
                })
                .catch(settleReject);
        } else {
            reject(new Error(`Unknown proxy type: ${proxy.type}`));
        }
    });
}

/**
 * Validate per-hop VPN assignments for an SSH jump chain.
 * Only the first jump hop is dialed from the local network; subsequent jump hops
 * are tunneled over the previous hop's SSH forwardOut stream and cannot enter a
 * separate local VPN tunnel. Fail closed rather than silently ignoring them.
 *
 * @param {Array<Object>} jumpHosts
 * @param {Object|null} [targetVpnConfig]
 */
function validateJumpChainVpnConfig(jumpHosts, targetVpnConfig = null) {
    if (!Array.isArray(jumpHosts) || jumpHosts.length === 0) return;
    for (let i = 1; i < jumpHosts.length; i += 1) {
        const hop = jumpHosts[i];
        if (hop?.vpnConfig) {
            const label = hop.label || hop.hostname || `hop ${i + 1}`;
            throw new Error(
                `VPN assignment on jump host ${i + 1} (${label}) is not supported because subsequent jump hops are tunneled over the previous SSH hop. Assign the VPN to the first jump host instead.`,
            );
        }
    }
    const firstVpn = jumpHosts[0]?.vpnConfig;
    if (firstVpn && targetVpnConfig) {
        const { fingerprintVpnConfig } = require("./vpnBridge/vpnTunnelPool.cjs");
        if (fingerprintVpnConfig(firstVpn) !== fingerprintVpnConfig(targetVpnConfig)) {
            throw new Error(
                "Target host VPN conflicts with the first jump host VPN. Only the first jump host can enter a local VPN tunnel.",
            );
        }
    }
}

module.exports = {
    createProxySocket,
    createVpnSocket,
    createRoutedSocket,
    runWhenProxyConnectionReady,
    substituteProxyCommand,
    validateJumpChainVpnConfig,
};

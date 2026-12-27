#!/usr/bin/env python3
"""Minimal Telnet test server (RFC 854 IAC negotiation + echo/command responder)."""
import socket
import threading

IAC = 255
WILL = 251
WONT = 252
DO = 253
DONT = 254
SB = 250
SE = 240


def strip_iac(data: bytes) -> bytes:
    out = bytearray()
    i = 0
    n = len(data)
    while i < n:
        if data[i] == IAC and i + 1 < n:
            cmd = data[i + 1]
            if cmd in (WILL, WONT, DO, DONT) and i + 2 < n:
                i += 3
                continue
            if cmd == SB:
                j = i + 2
                while j + 1 < n and not (data[j] == IAC and data[j + 1] == SE):
                    j += 1
                i = j + 2
                continue
            i += 2
            continue
        out.append(data[i])
        i += 1
    return bytes(out)


def handle_client(conn: socket.socket):
    try:
        conn.sendall(b"Netcatty GPUI Telnet Test Host\r\nType 'help', 'uname', or 'quit'.\r\ntelnet> ")
        buf = b""
        while True:
            chunk = conn.recv(1024)
            if not chunk:
                break
            clean = strip_iac(chunk)
            buf += clean
            while b"\n" in buf or b"\r" in buf:
                sep = b"\r\n" if b"\r\n" in buf else (b"\n" if b"\n" in buf else b"\r")
                line, buf = buf.split(sep, 1)
                cmd = line.decode("utf-8", errors="replace").strip()
                if cmd in ("quit", "exit"):
                    conn.sendall(b"bye\r\n")
                    return
                elif cmd == "help":
                    conn.sendall(b"commands: help, uname, echo <msg>, quit\r\n")
                elif cmd == "uname":
                    conn.sendall(b"netcatty-gpui-test-host telnet-stub 1.0\r\n")
                elif cmd.startswith("echo "):
                    conn.sendall((cmd[5:] + "\r\n").encode("utf-8"))
                elif cmd:
                    conn.sendall(f"echo: {cmd}\r\n".encode("utf-8"))
                conn.sendall(b"telnet> ")
    except OSError:
        pass
    finally:
        conn.close()


def main():
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
    srv.bind(("0.0.0.0", 2323))
    srv.listen(16)
    while True:
        conn, _ = srv.accept()
        threading.Thread(target=handle_client, args=(conn,), daemon=True).start()


if __name__ == "__main__":
    main()

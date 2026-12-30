"""Single-destination CONNECT fixture for a loopback-only xrdp test namespace."""
import asyncio
import socket


async def copy(reader, writer):
    while data := await reader.read(65536):
        writer.write(data)
        await writer.drain()


async def connect(client, reply):
    server = None
    try:
        headers = await asyncio.wait_for(client.readuntil(b"\r\n\r\n"), 5)
        if headers.split(b"\r\n", 1)[0] != b"CONNECT 127.0.0.1:3389 HTTP/1.1":
            reply.write(b"HTTP/1.1 403 Forbidden\r\n\r\n")
            await reply.drain()
            return
        desktop, server = await asyncio.open_connection("127.0.0.1", 3389)
        print("CONNECT 127.0.0.1:3389", flush=True)
        reply.write(b"HTTP/1.1 200 Connection Established\r\n\r\n")
        await reply.drain()
        pipes = [asyncio.create_task(copy(client, server)), asyncio.create_task(copy(desktop, reply))]
        _, pending = await asyncio.wait(pipes, return_when=asyncio.FIRST_COMPLETED)
        for task in pending:
            task.cancel()
        await asyncio.gather(*pipes, return_exceptions=True)
    finally:
        reply.close()
        if server:
            server.close()
            print("Disconnected", flush=True)


async def main():
    if {name for _, name in socket.if_nameindex()} != {"lo"}:
        raise SystemExit("Run inside the isolated --network none xrdp namespace")
    async with await asyncio.start_server(connect, "127.0.0.1", 23389) as proxy:
        await proxy.serve_forever()


if __name__ == "__main__":
    asyncio.run(main())

import { PluginError } from "@netcatty/plugin-sdk";
import { PLUGIN_BYTE_STREAM_FEATURE } from "@netcatty/plugin-contract";

export async function connectByteStream({ client, streams, subscriptions, enabledFeatures }, request, cancellationToken, viaHost = false) {
  if (!enabledFeatures.includes(PLUGIN_BYTE_STREAM_FEATURE)) throw new PluginError("unsupported", "Byte stream feature is unavailable");
  if (viaHost && !enabledFeatures.includes("network.host-byte-streams")) throw new PluginError("unsupported", "Host byte stream feature is unavailable");
  const descriptor = await client.request(
    viaHost ? "network.stream.connectViaHost" : "network.stream.connect",
    request,
    { cancellationToken, deadlineMs: 120_000 },
  );
  if (descriptor.cancelled) throw new PluginError("cancelled", "Host connection cancelled");
  let readable;
  let writable;
  let readablePromise;
  let closing;
  let cancellation;
  let connection;
  const detachLocal = () => {
    cancellation?.dispose();
    cancellation = undefined;
    if (connection) subscriptions.delete(connection);
  };
  const close = () => {
    closing ??= client.request("network.stream.close", { handleId: descriptor.handleId })
      .finally(() => {
        detachLocal();
        try { readable?.cancel(); } catch {}
        try { writable?.cancel(); } catch {}
        streams.rejectReadable(descriptor.outputStreamId);
      });
    return closing;
  };
  const cancel = () => { void close().catch(() => {}); };
  const checkCancelled = async () => {
    if (!cancellationToken?.isCancellationRequested) return;
    await close().catch(() => {});
    throw new PluginError("cancelled", "Byte stream connection cancelled");
  };
  const upgradeTls = (options = {}) => client.request("network.stream.upgradeTls", {
    handleId: descriptor.handleId,
    ...(options?.servername === undefined ? {} : { servername: options.servername }),
    ...(options?.allowSelfSigned === undefined ? {} : { allowSelfSigned: options.allowSelfSigned }),
    ...(options?.caPem === undefined ? {} : { caPem: options.caPem }),
  }, { cancellationToken, deadlineMs: 60_000 });
  try {
    await checkCancelled();
    readablePromise = streams.acceptReadable(descriptor.outputStreamId);
    void readablePromise.catch(() => {});
    writable = await streams.openWritable(descriptor.inputStreamId, descriptor.windowBytes);
    const attaching = client.request("network.stream.attach", { handleId: descriptor.handleId }, { cancellationToken });
    [readable] = await Promise.all([readablePromise, attaching]);
    await checkCancelled();
    connection = Object.freeze({
      endpoint: descriptor.endpoint,
      ...(descriptor.hostBindingToken ? { hostBindingToken: descriptor.hostBindingToken } : {}),
      readable: Object.freeze({
        id: readable.id,
        read: () => readable.read().then(
          (chunk) => {
            if (chunk === null) detachLocal();
            return chunk;
          },
          (error) => {
            detachLocal();
            throw error;
          },
        ),
        cancel,
        dispose: cancel,
      }),
      writable: Object.freeze({
        id: writable.id, write: (bytes) => writable.write(bytes), end: () => writable.end(),
        fail: cancel, cancel, dispose: cancel,
      }),
      upgradeTls,
      close, dispose: cancel,
    });
    cancellation = cancellationToken?.onCancellationRequested(cancel);
    subscriptions.add(connection);
    return connection;
  } catch (error) {
    await close().catch(() => {});
    throw error;
  }
}

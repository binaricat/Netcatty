//! JS facade helpers for ByteStream connections (`ctx.network.connect` / `connectViaHost`),
//! AI sidebar tools (`ctx.ai.registerTools` / `clearContext`), and binary-capable `ctx.ui.*File*`.
//! Keeps the QuickJS-facing API 1:1 with Electron's `runtimePeer.mjs` and `byteStreamClient.mjs`.

use super::rpc::Bridge;
use super::*;

const FACADE_SCRIPT: &str = r#"(function(api, raw) {
  function toBytes(data, encoding) {
    if (data instanceof Uint8Array) return data;
    if (data instanceof ArrayBuffer) return new Uint8Array(data);
    if (ArrayBuffer.isView(data)) return new Uint8Array(data.buffer, data.byteOffset, data.byteLength);
    if (typeof data === "string") {
      if (encoding === "base64") {
        const bin = atob(data);
        const out = new Uint8Array(bin.length);
        for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
        return out;
      }
      return new TextEncoder().encode(data);
    }
    throw new TypeError("Expected Uint8Array, ArrayBuffer, or string");
  }

  const addSubscription = api.subscriptions.add;
  const releaseSubscription = api.__releaseByteSubscription;
  delete api.__releaseByteSubscription;

  function wrapByteConnection(descriptor, cancellationToken) {
    const handleId = descriptor.handleId;
    let closing = null;
    let cancelSub = null;
    let subscription = null;

    const close = () => {
      if (!closing) {
        if (subscription) {
          releaseSubscription(subscription);
          subscription = null;
        }
        closing = raw.streamClose(handleId).catch(() => {}).finally(() => {
          try { cancelSub?.dispose?.(); } catch {}
          cancelSub = null;
        });
      }
      return closing;
    };
    const cancel = () => { void close(); };

    const upgradeTls = (options = {}) => {
      const req = { handleId };
      if (options && typeof options === "object") {
        if (options.servername !== undefined) req.servername = options.servername;
        if (options.allowSelfSigned !== undefined) req.allowSelfSigned = options.allowSelfSigned;
        if (options.caPem !== undefined) req.caPem = options.caPem;
      }
      return raw.streamUpgradeTls(req);
    };

    const conn = Object.freeze({
      endpoint: descriptor.endpoint,
      ...(descriptor.hostBindingToken ? { hostBindingToken: descriptor.hostBindingToken } : {}),
      readable: Object.freeze({
        id: "byte-out-" + handleId,
        read: () => raw.streamRead(handleId),
        cancel,
        dispose: cancel,
      }),
      writable: Object.freeze({
        id: "byte-in-" + handleId,
        write: async (data) => {
          const bytes = toBytes(data);
          if (bytes.byteLength === 0) {
            throw new RangeError("Byte stream chunk size is invalid");
          }
          const CHUNK = 65536;
          if (bytes.byteLength <= CHUNK) {
            return raw.streamWrite(handleId, bytes);
          }
          for (let offset = 0; offset < bytes.byteLength; offset += CHUNK) {
            const end = Math.min(offset + CHUNK, bytes.byteLength);
            await raw.streamWrite(handleId, bytes.subarray(offset, end));
          }
        },
        end: () => raw.streamEndWrite(handleId),
        fail: cancel,
        cancel,
        dispose: cancel,
      }),
      upgradeTls,
      close,
      dispose: cancel,
    });

    try {
      // Register before listening: a token can call cancel synchronously.
      subscription = addSubscription(Object.freeze({ dispose: cancel }));
      if (cancellationToken && typeof cancellationToken.onCancellationRequested === "function") {
        if (cancellationToken.isCancellationRequested) {
          cancel();
        } else {
          cancelSub = cancellationToken.onCancellationRequested(cancel);
        }
      }
    } catch (error) {
      // The handle already exists even if registration fails (e.g. at the limit).
      cancel();
      throw error;
    }
    return conn;
  }

  api.network = Object.assign(api.network || {}, {
    async connect(request, cancellationToken) {
      if (cancellationToken?.isCancellationRequested) {
        throw new Error("Byte stream connection cancelled");
      }
      const descriptor = await raw.streamConnect(request);
      if (descriptor && descriptor.cancelled) {
        throw new Error("Byte stream connection cancelled");
      }
      if (cancellationToken?.isCancellationRequested) {
        await raw.streamClose(descriptor.handleId).catch(() => {});
        throw new Error("Byte stream connection cancelled");
      }
      return wrapByteConnection(descriptor, cancellationToken);
    },
    async connectViaHost(request, cancellationToken) {
      if (cancellationToken?.isCancellationRequested) {
        throw new Error("Host connection cancelled");
      }
      const descriptor = await raw.streamConnectViaHost(request);
      if (descriptor && descriptor.cancelled) {
        throw new Error("Host connection cancelled");
      }
      if (cancellationToken?.isCancellationRequested) {
        await raw.streamClose(descriptor.handleId).catch(() => {});
        throw new Error("Host connection cancelled");
      }
      return wrapByteConnection(descriptor, cancellationToken);
    },
    request: (request) => raw.httpRequest(request),
  });

  // AI sidebar tool registration + clearContext wrappers
  const toolExecutors = new Map();
  api.ai = Object.assign(api.ai || {}, {
    async registerTools(tools, executor, options = {}) {
      if (!Array.isArray(tools)) throw new TypeError("Plugin AI tools must be an array");
      if (typeof executor !== "function") throw new TypeError("Plugin AI tool executor must be a function");
      const viewId = options && typeof options === "object" ? options.viewId : undefined;
      const payload = viewId ? { viewId, tools } : { tools };
      const names = tools.map((t) => t && t.name).filter((n) => typeof n === "string");
      await raw.aiRegisterTools(payload);
      const scope = viewId || "*";
      const registration = { names, executor };
      if (names.length) toolExecutors.set(scope, registration);
      else toolExecutors.delete(scope);
      return Object.freeze({
        dispose() {
          if (toolExecutors.get(scope) !== registration) return;
          toolExecutors.delete(scope);
          void raw.aiRegisterTools(viewId ? { viewId, tools: [] } : { tools: [] }).catch(() => {});
        },
      });
    },
    clearContext(viewId) {
      return api.ai.setContext({ viewId }).then(() => undefined);
    },
  });
  api.__invokeAiTool = async (toolName, args, meta, done) => {
    try {
      const local = toolExecutors.get(meta.viewId);
      const item = local?.names.includes(toolName) ? local : toolExecutors.get("*");
      if (!item?.names.includes(toolName)) return done(false, "");
      const result = await item.executor(toolName, args, meta);
      const text = JSON.stringify(result);
      if (!text || text.length > 524288) return done(false, "");
      done(true, text);
    } catch (_) {
      done(false, "");
    }
  };

  // One permission decision per operation. Only the private chunk bridge
  // sees the one-use grant. The public API keeps Electron's Uint8Array shape.
  const file = {...api.ui};
  const chunkSize = 2 << 20;
  const maxSize = 64 << 20;
  function fileBytes(data, encoding) {
    const bytes = toBytes(data, encoding);
    if (bytes.byteLength > maxSize) throw new RangeError("File exceeds size limit");
    return bytes;
  }
  async function transfer(start, data, owned) {
    const {handleId, transfer, size} = start;
    try {
      const bytes = data ?? new Uint8Array(size);
      for (let offset = 0; ; offset += chunkSize) {
        const end = Math.min(offset + chunkSize, size);
        const chunk = await raw.fileChunk(handleId, transfer, data ? bytes.subarray(offset, end) : null);
        if (!data) bytes.set(chunk, offset);
        if (end >= size) return bytes;
      }
    } catch (error) {
      raw.abortFileTransfer(handleId, transfer);
      if (owned) await file.closeFileHandle(handleId).catch(() => {});
      throw error;
    }
  }
  async function read(start, opts, owned) {
    const bytes = await transfer(start, null, owned);
    return opts?.readAs === "utf8" ? new TextDecoder().decode(bytes) : bytes;
  }
  api.ui.openFile = async (options = {}) => {
    const result = await file.openFile(options || {});
    if (!result || result.cancelled) return {cancelled:true};
    const {name, size, handleId} = result;
    return {cancelled:false, name, size, handleId, data:await read(result, options, true)};
  };
  api.ui.saveFile = async (options = {}) => {
    const opts = options || {};
    const bytes = fileBytes(opts.data ?? new Uint8Array(0), opts.encoding);
    const result = await file.saveFile({
      title: opts.title, defaultName: opts.defaultName, filters: opts.filters, size: bytes.byteLength,
    });
    if (!result || result.cancelled) return {cancelled:true};
    await transfer(result, bytes, true);
    const {name, size, handleId} = result;
    return {cancelled:false, name, size, handleId};
  };
  api.ui.readFileHandle = async (handleId, options = {}) =>
    read(await file.readFileHandle({handleId}), options, false);
  api.ui.writeFileHandle = async (handleId, data, options = {}) => {
    const bytes = fileBytes(data, options?.encoding);
    const size = bytes.byteLength;
    await transfer(await file.writeFileHandle({handleId, size}), bytes, false);
    return {bytesWritten:size, totalSize:size};
  };
  api.ui.reopenFileHandle = async (bindingToken, options = {}) => {
    const result = await file.reopenFileHandle({bindingToken, maxBytes:options?.maxBytes});
    if (!result?.found) return {found:false};
    const {name, size, handleId} = result;
    return {found:true, name, size, handleId, data:await read(result, options, true)};
  };
  api.ui.revokeFileBinding = token => file.revokeFileBinding(token).then(() => undefined);
})"#;

pub(super) fn install<'js>(bridge: &Rc<Bridge<'js>>, ctx: &Ctx<'js>, api: &Object<'js>) -> Result<()> {
    let raw = Object::new(ctx.clone())?;

    let b = Rc::downgrade(bridge);
    raw.set(
        "streamConnect",
        Function::new(ctx.clone(), move |cx: Ctx<'js>, req: Value<'js>| {
            let bridge = b.upgrade().ok_or(Error::Unknown)?;
            let body = cx
                .json_stringify(req)?
                .ok_or(Error::Unknown)?
                .to_string()?;
            bridge.start(
                &cx,
                "network.stream.connect",
                "network.stream",
                "network.byte-streams",
                format!("[{body}]"),
            )
        })?,
    )?;

    let b = Rc::downgrade(bridge);
    raw.set(
        "streamConnectViaHost",
        Function::new(ctx.clone(), move |cx: Ctx<'js>, req: Value<'js>| {
            let bridge = b.upgrade().ok_or(Error::Unknown)?;
            let body = cx
                .json_stringify(req)?
                .ok_or(Error::Unknown)?
                .to_string()?;
            bridge.start(
                &cx,
                "network.stream.connectViaHost",
                "network.hostStream",
                "network.host-byte-streams",
                format!("[{body}]"),
            )
        })?,
    )?;

    let b = Rc::downgrade(bridge);
    raw.set(
        "streamRead",
        Function::new(ctx.clone(), move |cx: Ctx<'js>, handle_id: String| {
            let bridge = b.upgrade().ok_or(Error::Unknown)?;
            bridge.start_stream_read(&cx, handle_id)
        })?,
    )?;

    let b = Rc::downgrade(bridge);
    raw.set(
        "streamWrite",
        Function::new(
            ctx.clone(),
            move |cx: Ctx<'js>, handle_id: String, data: rquickjs::TypedArray<'js, u8>| {
                let bridge = b.upgrade().ok_or(Error::Unknown)?;
                // SAFETY: bytes are copied out synchronously before any JS callback runs.
                let bytes = unsafe { data.as_bytes() }
                    .ok_or(Error::Unknown)?
                    .to_vec();
                bridge.start_stream_write(&cx, handle_id, bytes)
            },
        )?,
    )?;

    let b = Rc::downgrade(bridge);
    raw.set(
        "streamEndWrite",
        Function::new(ctx.clone(), move |cx: Ctx<'js>, handle_id: String| {
            let bridge = b.upgrade().ok_or(Error::Unknown)?;
            bridge.start_stream_end_write(&cx, handle_id)
        })?,
    )?;

    let b = Rc::downgrade(bridge);
    raw.set(
        "streamUpgradeTls",
        Function::new(ctx.clone(), move |cx: Ctx<'js>, req: Value<'js>| {
            let bridge = b.upgrade().ok_or(Error::Unknown)?;
            let body = cx
                .json_stringify(req)?
                .ok_or(Error::Unknown)?
                .to_string()?;
            bridge.start_stream_upgrade_tls(&cx, body)
        })?,
    )?;

    let b = Rc::downgrade(bridge);
    raw.set(
        "streamClose",
        Function::new(ctx.clone(), move |cx: Ctx<'js>, handle_id: String| {
            let bridge = b.upgrade().ok_or(Error::Unknown)?;
            bridge.start_stream_close(&cx, handle_id)
        })?,
    )?;

    let b = Rc::downgrade(bridge);
    raw.set(
        "httpRequest",
        Function::new(ctx.clone(), move |cx: Ctx<'js>, req: Value<'js>| {
            let bridge = b.upgrade().ok_or(Error::Unknown)?;
            let body = cx
                .json_stringify(req)?
                .ok_or(Error::Unknown)?
                .to_string()?;
            bridge.start(
                &cx,
                "network.request",
                "network",
                "",
                format!("[{body}]"),
            )
        })?,
    )?;

    let b = Rc::downgrade(bridge);
    raw.set(
        "aiRegisterTools",
        Function::new(ctx.clone(), move |cx: Ctx<'js>, req: Value<'js>| {
            let bridge = b.upgrade().ok_or(Error::Unknown)?;
            let body = cx
                .json_stringify(req)?
                .ok_or(Error::Unknown)?
                .to_string()?;
            bridge.start(
                &cx,
                "ai.registerTools",
                "ai.invoke",
                "ai.sidebar-tools",
                format!("[{body}]"),
            )
        })?,
    )?;

    let b = Rc::downgrade(bridge);
    raw.set(
        "fileChunk",
        Function::new(
            ctx.clone(),
            move |cx: Ctx<'js>,
                  handle_id: String,
                  transfer: String,
                  data: Option<rquickjs::TypedArray<'js, u8>>| {
                let bridge = b.upgrade().ok_or(Error::Unknown)?;
                let bytes = if let Some(data) = data {
                    // SAFETY: copy synchronously before any JS callback runs.
                    let slice = unsafe { data.as_bytes() }.ok_or(Error::Unknown)?;
                    if slice.len() > super::super::file_handles::CHUNK {
                        return Err(Exception::throw_type(&cx, "File chunk exceeds size limit"));
                    }
                    Some(slice.to_vec())
                } else {
                    None
                };
                bridge.start_file_chunk(&cx, handle_id, transfer, bytes)
            },
        )?,
    )?;
    let b = Rc::downgrade(bridge);
    raw.set(
        "abortFileTransfer",
        Function::new(ctx.clone(), move |handle_id: String, transfer: String| {
            if let Some(bridge) = b.upgrade() {
                if let Ok(file) = bridge.files.access(&handle_id) {
                    file.abort_transfer(&transfer);
                }
            }
        })?,
    )?;

    let init: Function = ctx.eval(FACADE_SCRIPT)?;
    init.call::<_, ()>((api.clone(), raw))
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;

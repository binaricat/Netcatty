// Isolated test store. The storage API simulates a remote persistent object
// that survives worker shutdown, without a network or a real vault.
export default {
  activate(api) {
    let account, config;
    async function read(payload) {
      if (!account || payload.key !== "netcatty-vault.json") throw Error();
      return api.storage.get(payload.key);
    }
    api.subscriptions.add(api.providers.register(api.pluginId + ".store", "sync", {
      connect({ payload }) {
        config = payload.configuration ?? {};
        account = { id: config.user || "one", name: "Demo" };
        return { account };
      },
      disconnect() { account = null; return null; },
      getAccount() { return { account: config.switched ? { id: "two" } : account }; },
      getCapabilities() {
        return {
          revisions: !config.plain,
          conditionalWrites: !config.plain,
          atomicReplacement: true,
          ...(config.small ? { maxObjectBytes: 10 } : {}),
        };
      },
      async readObject({ payload, output }) {
        const object = await read(payload);
        if (!object) return { found: false };
        if (!object.chunks) return object;
        for (const chunk of object.chunks) {
          await output.write(Uint8Array.from(chunk, c => c.charCodeAt(0)));
        }
        await output.end();
        return { found: true, streamed: true, byteLength: object.byteLength, revision: object.revision };
      },
      async writeObject({ payload, input }) {
        const previous = await read(payload);
        if (config.plain) {
          if ("expectedRevision" in payload) throw Error();
        } else if (payload.expectedRevision !== (previous?.revision ?? null)) {
          throw Object.assign(Error("must-not-reach-ui"), { code: "failed_precondition" });
        }
        const revision = config.plain ? undefined : String(Number(previous?.revision || 0) + 1);
        const { byteLength, key } = payload;
        if (input) {
          const stream = await input, chunks = [];
          for (let chunk; (chunk = await stream.read());) {
            for (let i = 0; i < chunk.length; i += 4096) {
              chunks.push(String.fromCharCode(...chunk.subarray(i, i + 4096)));
            }
          }
          await api.storage.set(key, { chunks, byteLength, revision });
        } else {
          let data = payload.data;
          if (config.corrupt) data = "AAAA" + data.slice(4);
          await api.storage.set(key, { found: true, encoding: "base64", data, byteLength, revision });
        }
        return { created: !previous, revision };
      },
      async deleteObject({ payload }) {
        const previous = await read(payload);
        if (previous?.revision !== payload.expectedRevision) throw Error();
        await api.storage.delete(payload.key);
        return { deleted: !!previous };
      },
    }));
  },
};

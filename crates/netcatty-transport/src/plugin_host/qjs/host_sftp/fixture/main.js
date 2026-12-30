export default {
  activate(api) {
    const getToken = async (params) => {
      if (params && params.hostBindingToken) return params.hostBindingToken;
      return (await api.storage.get("lastToken")) || "";
    };
    const forward = (name, call) =>
      api.subscriptions.add(
        api.commands.registerCommand(api.pluginId + "." + name, (params) => call(params)),
      );
    forward("listDir", async (params) => api.vault.sftp.listDir(params || { hostBindingToken: await getToken(params), path: "/srv" }));
    forward("stat", async (params) => api.vault.sftp.stat(params || { hostBindingToken: await getToken(params), path: "/srv/app.conf" }));
    forward("readFile", async (params) => api.vault.sftp.readFile(params || { hostBindingToken: await getToken(params), path: "/srv/app.conf" }));
    forward("writeFile", async (params) => api.vault.sftp.writeFile(params || { hostBindingToken: await getToken(params), path: "/srv/app.conf", data: "ok" }));
    forward("mkdir", async (params) => api.vault.sftp.mkdir(params || { hostBindingToken: await getToken(params), path: "/srv/sub" }));
    forward("delete", async (params) => api.vault.sftp.delete(params || { hostBindingToken: await getToken(params), path: "/srv/app.conf" }));
    forward("listGroups", (params) => api.vault.listGroups(params));
    forward("shortConnect", async () => {
      const choose = async () => (await api.vault.selectHosts({title: "Choose"})).hosts[0];
      const first = (await choose()).target;
      const { target, hostBindingToken } = await choose();
      if (hostBindingToken) throw Error("unexpected durable binding");
      const connect = (ref, expectedRevision = ref.revision) =>
        api.vault.requestConnect({target: ref, expectedRevision});
      for (const invalid of [
        () => connect(first),
        () => connect(target, "changed"),
        () => connect({...target, expiresAt: target.expiresAt + 1}),
        () => connect({...target, scope: "other"}),
      ]) {
        let denied = false;
        try { await invalid(); } catch { denied = true; }
        if (!denied) throw Error("invalid reference accepted");
      }
      return connect(target);
    });
    forward("requestConnect", async () => api.vault.requestConnect({
      hostBindingToken: await getToken(), mode: "terminal",
    }));
    forward("selectHosts", async (params) => {
      const res = await api.vault.selectHosts(params || { title: "Bind host", durable: true });
      if (res && !res.cancelled && res.hosts && res.hosts[0] && res.hosts[0].hostBindingToken) {
        await api.storage.set("lastToken", res.hosts[0].hostBindingToken);
      }
      return res;
    });
    forward("revokeHostBinding", async (params) =>
      api.vault.revokeHostBinding(await getToken(params)),
    );
    forward("updateHostNotes", async (params) =>
      api.vault.updateHostNotes(params || { hostBindingToken: await getToken(params), notes: "primary-db-node" }),
    );
    forward("updateHostTags", async (params) =>
      api.vault.updateHostTags(params || { hostBindingToken: await getToken(params), tags: ["prod", "db"] }),
    );
    forward("readCancelled", (params) => {
      const token = { isCancellationRequested: true, onCancellationRequested() { return { dispose() {} }; } };
      return api.vault.sftp.readFile(params, token);
    });
    forward("readMidFlightCancel", async (params) => {
      let listener = null;
      let disposed = false;
      const token = {
        isCancellationRequested: false,
        onCancellationRequested(fn) {
          listener = fn;
          return { dispose() { disposed = true; } };
        },
      };
      const pending = api.vault.sftp.readFile(params, token);
      token.isCancellationRequested = true;
      if (listener) listener();
      try {
        await pending;
        return { cancelled: false, disposed };
      } catch (err) {
        return { cancelled: true, error: String(err), disposed };
      }
    });
  },
};

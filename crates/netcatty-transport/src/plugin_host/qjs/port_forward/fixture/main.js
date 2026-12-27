export default {
  activate(api) {
    const forward = (name, call) =>
      api.subscriptions.add(
        api.commands.registerCommand(api.pluginId + "." + name, (params) => call(params)),
      );
    forward("list", (params) => api.portForward.list(params));
    forward("create", async (params) => {
      const res = await api.portForward.create(params);
      if (res && res.rule && res.rule.id) {
        await api.storage.set("lastRuleId", res.rule.id);
      }
      return res;
    });
    forward("start", (params) => api.portForward.start(params));
    forward("stop", (params) => api.portForward.stop(params));
    forward("delete", (params) => api.portForward.delete(params));
    forward("selectHosts", async (params) => {
      const res = await api.vault.selectHosts(params || { title: "Bind host", durable: true });
      if (res && !res.cancelled && res.hosts && res.hosts[0] && res.hosts[0].hostBindingToken) {
        await api.storage.set("lastToken", res.hosts[0].hostBindingToken);
      }
      return res;
    });
    forward("createForBound", async () => {
      const lastToken = (await api.storage.get("lastToken")) || "";
      const res = await api.portForward.create({
        hostBindingToken: lastToken,
        label: "PG Tunnel",
        type: "local",
        localPort: 15432,
        remoteHost: "127.0.0.1",
        remotePort: 5432,
      });
      if (res && res.rule && res.rule.id) {
        await api.storage.set("lastRuleId", res.rule.id);
      }
      return res;
    });
    forward("startLast", async () => api.portForward.start({ ruleId: (await api.storage.get("lastRuleId")) || "" }));
    forward("stopLast", async () => api.portForward.stop({ ruleId: (await api.storage.get("lastRuleId")) || "" }));
    forward("deleteLast", async () => api.portForward.delete({ ruleId: (await api.storage.get("lastRuleId")) || "" }));
  },
};

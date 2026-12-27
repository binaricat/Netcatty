export default {
  activate(api) {
    for (const op of ["list", "get", "save", "delete"]) {
      api.subscriptions.add(api.commands.registerCommand(api.pluginId + "." + op,
        (params) => api.snippets[op](params)));
    }
  },
};

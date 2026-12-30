// Private closure scoped to one QuickJS runtime. The plugin sees only
// registerCommand and executeCommand, never the dispatch or completion hook.
((api, plugin, authorize, begin, finish, maxBytes) => {
    const handlers = new Map();
    const prefix = plugin + ".";
    function check(id) {
        if (typeof id !== "string" || !id.startsWith(prefix) || id.length > 256)
            throw new TypeError("Invalid plugin command ID");
    }
    const race = Promise.race.bind(Promise);
    async function invoke(id, args, invocation, remaining = 180000) {
        const handler = handlers.get(id)?.handler;
        if (!handler) throw new Error("Plugin command has no registered handler");
        const {ticket, expired} = begin(id, remaining);
        let success = false;
        try {
            const result = await race([handler(args, invocation), expired]);
            success = true;
            return result;
        } finally { finish(ticket, success); }
    }
    api.commands = Object.freeze({
        registerCommand(id, handler) {
            check(id);
            if (typeof handler !== "function") throw new TypeError("Invalid command handler");
            if (handlers.has(id)) throw new Error("Plugin command is already registered");
            if (handlers.size >= 512) throw new Error("Too many registered commands");
            const token = Symbol();
            handlers.set(id, { token, handler });
            return Object.freeze({dispose() {
                if (handlers.get(id)?.token === token) handlers.delete(id);
            }});
        },
        async executeCommand(id, args) {
            check(id);
            const text = JSON.stringify(args === undefined ? {} : {args});
            await authorize(id, text);
            const result = await invoke(id, JSON.parse(text).args, {source: "plugin", context: {}});
            if (result === undefined) return;
            const data = JSON.stringify(result);
            if (data.length > maxBytes) throw new Error("Command response exceeds limit");
            return JSON.parse(data);
        },
    });
    return async ({command, args, invocation}, remaining, done) => {
        try {
            const result = await invoke(command, args, invocation, remaining);
            done(true, JSON.stringify(result === undefined ? null : result));
        } catch {
            done(false, "");
        }
    };
})

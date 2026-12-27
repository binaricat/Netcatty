// Private to the worker. Handlers receive the V1 public invocation, never
// the permission promise, host reply callback or a filesystem path.
((api, declarations) => {
    const declared = new Map(declarations);
    const registered = new Map();
    const freeze = Object.freeze, values = Object.values;
    const race = Promise.race.bind(Promise);
    const pause = setTimeout;
    function immutable(x) {
        if (x && typeof x === "object") {
            for (const v of values(x)) immutable(v);
            freeze(x);
        }
        return x;
    }
    const TERMINAL_PROVIDER_OPS = {
        "terminal.completion": ["provideCompletions"],
        "terminal.decoration": ["provideDecorations"],
        "terminal.link": ["provideLinks"],
        "terminal.hover": ["provideHovers"],
        "terminal.matcher": ["provideMatches"],
        "terminal.semantic": ["provideSemantics"],
        "terminal.prompt": ["provideAnnotations"],
        "terminal.background": ["provideBackgrounds"],
        "terminal.theme": ["provideTheme"],
    };
    api.providers = freeze({
        register(id, kind, handler) {
            const terminalOps = Object.prototype.hasOwnProperty.call(TERMINAL_PROVIDER_OPS, kind)
                ? TERMINAL_PROVIDER_OPS[kind]
                : null;
            if (declared.get(id) !== kind || (!terminalOps && !["importer","connection","authentication","sync"].includes(kind)))
                throw new TypeError("Unsupported or undeclared provider");
            if (registered.has(id)) throw new Error("Provider already registered");
            if (kind === "authentication" ? typeof handler !== "function" :
                !handler || typeof handler !== "object" || Array.isArray(handler))
                throw new TypeError("Provider requires an operation map");
            const ops = Object.create(null);
            const required = terminalOps ? terminalOps :
                kind === "connection" ?
                ["validateConfiguration","probe","open","resize","signal","reconnect","close","getStatus"] :
                kind === "sync" ?
                ["connect","disconnect","getAccount","getCapabilities","readObject","writeObject","deleteObject"] :
                kind === "authentication" ? ["begin","respond","cancel"] : ["detect","parse"];
            for (const name of required) {
                if (kind === "authentication") { ops[name] = handler; continue; }
                if (typeof handler[name] !== "function") throw new TypeError("Missing provider operation: " + name);
                ops[name] = handler[name].bind(handler);
            }
            registered.set(id, ops);
            return freeze({dispose() {
                if (registered.get(id) === ops) registered.delete(id);
            }});
        }
    });
    return async (grant, lease, request, io, done) => {
        const sync = request.kind === "sync";
        const duplex = request.kind === "connection" && request.operation === "open";
        const subscriptions = new Set();
        let cancelled = false, closed = false, ended = false;
        const cancel = () => {
            if (closed || cancelled) return;
            cancelled = true;
            if (duplex) io.cancel();
            for (const fn of [...subscriptions]) { try { fn(); } catch {} }
            subscriptions.clear();
        };
        const check = () => {
            if (cancelled || closed) throw new Error("Provider operation ended");
        };
        const token = freeze({
            get isCancellationRequested() {return cancelled},
            onCancellationRequested(fn) {
                if (cancelled) fn();
                else if (!closed) subscriptions.add(fn);
                return freeze({dispose(){ subscriptions.delete(fn); }});
            }
        });
        let bytes = 0;
        async function yieldForIO(n) {
            bytes += n;
            if (bytes >= 262144) {
                bytes = 0;
                await new Promise(resolve => pause(resolve, 0));
                check();
            }
        }
        async function run() {
            await grant;
            check();
            const handler = registered.get(request.providerId)?.[request.operation];
            if (!handler) throw new Error("Provider unavailable");
            io.authorized?.();
            const args = {...request, payload: immutable(request.payload), cancellationToken:token};
            if (io.read && (!sync || request.payload.inputStreamId)) {
                args.input = Promise.resolve(freeze({
                    id: request.payload.inputStreamId,
                    async read() {
                        check();
                        if (duplex) return io.read();
                        const chunk = io.read() ?? null;
                        if (chunk) await yieldForIO(chunk.byteLength);
                        return chunk;
                    },
                    cancel, dispose:cancel
                }));
            }
            if (io.write && (!sync || request.payload.outputStreamId)) {
                args.output = freeze({
                    id: request.payload.outputStreamId,
                    async write(data) {
                        check();
                        if (data instanceof ArrayBuffer) data = new Uint8Array(data);
                        if (ended || !(data instanceof Uint8Array) || !data.byteLength)
                            throw new TypeError("Invalid provider output");
                        if (duplex) {
                            for (let offset = 0; offset < data.byteLength; offset += 65536) {
                                await io.write(data.subarray(offset, offset + 65536));
                            }
                            return;
                        }
                        io.write(data);
                        await yieldForIO(data.byteLength);
                    },
                    async end() { check(); if (!ended) io.end(); ended = true; },
                    fail: cancel, cancel, dispose:cancel
                });
            }
            const result = await handler(freeze(args));
            check();
            if (args.output && !duplex && !ended && (!sync || result?.streamed === true)) throw new Error("Incomplete output");
            return JSON.stringify(result ?? null);
        }
        try {
            const text = await race([run(),lease.expired]);
            done(true,text);
        } catch (error) {
            cancel();
            // Match Electron's conflict detection. Never send guest messages or
            // serialized errors, which can contain private configuration.
            let conflict = false;
            if (sync) {
                try {
                    conflict = error?.code === "conditional_write_conflict" || error?.code === -32009 ||
                        error?.code === "failed_precondition" || error?.data?.pluginCode === "failed_precondition" ||
                        error?.name === "ConditionalWriteConflictError" ||
                        /failed[_ ]precondition|expectedRevision|revision mismatch|conditional write/i.test(error?.message);
                } catch {}
            }
            done(false,conflict ? "conditionalWriteConflict" : "");
        } finally {
            closed = !duplex || cancelled;
            subscriptions.clear();
        }
    };
})

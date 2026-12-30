use super::*;
use rquickjs::Promise;

#[test]
fn closed_streams_release_subscription_slots_and_shutdown_closes_only_live_streams() {
    let runtime = Runtime::new().unwrap();
    let context = Context::full(&runtime).unwrap();
    context.with(|ctx| {
        let state = Rc::new(views::State::new(Rc::default()));
        let api = state.install(&ctx, &json!({"id": "test.streams", "permissions": {"required": ["views"]}}), None).unwrap();
        api.set("ui", Object::new(ctx.clone()).unwrap()).unwrap();

        // Run the real JS wrapper and subscription registry without opening network sockets.
        let raw: Object = ctx.eval(r#"
            let opened = 0, closed = 0, duplicates = 0, disposed = 0, listeners = 0;
            const active = new Set();
            async function connect() {
                const handleId = String(++opened);
                active.add(handleId);
                return { handleId };
            }
            ({
                streamConnect: connect,
                streamConnectViaHost: connect,
                async streamClose(id) {
                    if (active.delete(id)) ++closed;
                    else ++duplicates;
                }
            })
        "#).unwrap();
        let init: Function = ctx.eval(FACADE_SCRIPT).unwrap();
        init.call::<_, ()>((api.clone(), raw)).unwrap();
        assert!(!api.contains_key("__releaseByteSubscription").unwrap());
        ctx.globals().set("api", api).unwrap();
        let exercise: Promise = ctx.eval(r#"
            (async () => {
                const { connect, connectViaHost } = api.network;
                for (let i = 0; i < 1024; i++) {
                    let cancel;
                    const conn = await (i % 2 ? connect : connectViaHost)({}, {
                        onCancellationRequested(fn) {
                            ++listeners;
                            cancel = fn;
                            if (i % 5 === 0) cancel();
                            return { dispose() { --listeners; } };
                        }
                    });
                    switch (i % 4) {
                        case 0: cancel(); break;
                        case 1: conn.dispose(); break;
                        case 2: conn.writable.cancel(); break;
                        case 3: conn.readable.dispose(); break;
                    }
                    await conn.close();
                    if (active.size !== 0 || listeners !== 0) return -1;
                }
                await connect({}, {
                    onCancellationRequested() {
                        ++listeners;
                        return { dispose() { --listeners; } };
                    }
                });
                await connectViaHost({});
                let remaining = 0;
                for (; remaining <= 512; ++remaining) {
                    try { api.subscriptions.add({ dispose() { ++disposed; } }); }
                    catch (error) {
                        if (error.message !== "subscription limit") throw error;
                        break;
                    }
                }
                return remaining;
            })()
        "#).unwrap();
        assert_eq!(exercise.finish::<i32>().unwrap(), 510);
        assert!(ctx.eval::<bool, _>("closed === 1024 && active.size === 2").unwrap());
        let full: Promise = ctx.eval(r#"
            api.network.connect({}).then(
                () => false,
                error => error.message === "subscription limit"
                    && closed === 1025 && active.size === 2
                    && listeners === 1 && disposed === 0
            )
        "#).unwrap();
        assert!(full.finish::<bool>().unwrap());
        state.dispose();
        state.dispose();
        drain(&ctx, Some(Instant::now() + SLICE), &CancellationToken::new()).unwrap();
        assert!(ctx.eval::<bool, _>(
            "active.size === 0 && closed === 1027 && listeners === 0 && duplicates === 0 && disposed === 510"
        ).unwrap());
    });
}

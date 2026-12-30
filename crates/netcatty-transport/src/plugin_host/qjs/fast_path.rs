//! Direct async broker dispatch for `Bridge` (ByteStreams + AI Broker fast paths)
//! so streaming reads/writes and LLM chunks never block the GPUI UI thread.

use super::rpc::{Bridge, DENIED, OVERLOAD, Pending, ReplyValue, UNAVAILABLE};
use super::*;
use rquickjs::Promise;

impl<'js> Bridge<'js> {
    pub(super) fn try_broker_fast_path(
        &self,
        cx: &Ctx<'js>,
        method: &'static str,
        permission: &'static str,
        args: Json,
        pending: Pending<'js>,
        local_approved: bool,
    ) -> Result<Option<()>> {
        let Some(rt) = self.link.tokio.as_ref() else {
            self.enqueue_host_request(
                method,
                permission,
                false,
                args,
                None,
                pending,
            );
            return Ok(Some(()));
        };

        let plugin_id = self.link.plugin.clone();
        let plugin_name = self.link.plugin_name.clone();
        let runtime_id = self.link.runtime_id;
        let reply_tx = self.link.reply.clone();
        let stop = self.link.stop.clone();

        match method {
            "network.stream.connect" => {
                let params = args[0].clone();
                self.audit_decision("network.stream", method, true);
                let id = self.next_id();
                self.pending.borrow_mut().insert(id, pending);
                let broker = Arc::clone(&self.link.byte_streams);
                rt.spawn(async move {
                    let res = broker
                        .connect_direct(&plugin_id, runtime_id, &params, local_approved, stop)
                        .await
                        .map(|o| {
                            Some(json!({
                                "handleId": o.handle_id,
                                "endpoint": o.endpoint,
                                "windowBytes": o.window_bytes,
                            }))
                        });
                    let _ = reply_tx.try_send(Command::Reply(id, res.map(ReplyValue::Json)));
                });
                Ok(Some(()))
            }
            "network.request" => {
                let leases=self.link.leases.clone();
                let params = args[0].clone();
                self.audit_decision("network", method, true);
                let id = self.next_id();
                self.pending.borrow_mut().insert(id, pending);
                rt.spawn(async move {
                    let res = super::super::byte_streams::http::execute_http_request_with_leases(
                        &params,
                        local_approved,
                        stop, Some(&leases),
                    )
                    .await
                    .map(Some);
                    let _ = reply_tx.try_send(Command::Reply(id, res.map(ReplyValue::Json)));
                });
                Ok(Some(()))
            }
            "ai.startTurn" => {
                self.audit_decision("ai.invoke", method, true);
                let id = self.next_id();
                self.pending.borrow_mut().insert(id, pending);
                let ai = Arc::clone(&self.link.ai_broker);
                let params = args[0].clone();
                rt.spawn(async move {
                    let res = ai
                        .start_turn(&plugin_id, runtime_id, &params, stop)
                        .await
                        .map(Some);
                    let _ = reply_tx.try_send(Command::Reply(id, res.map(ReplyValue::Json)));
                });
                Ok(Some(()))
            }
            "ai.readTurn" => {
                let id = self.next_id();
                self.pending.borrow_mut().insert(id, pending);
                let ai = Arc::clone(&self.link.ai_broker);
                let params = args[0].clone();
                rt.spawn(async move {
                    let res = ai
                        .read_turn(&plugin_id, runtime_id, &params)
                        .await
                        .map(Some);
                    let _ = reply_tx.try_send(Command::Reply(id, res.map(ReplyValue::Json)));
                });
                Ok(Some(()))
            }
            "ai.stopTurn" => {
                let res = self
                    .link
                    .ai_broker
                    .stop_turn(&plugin_id, runtime_id, &args[0])
                    .map(Some);
                Self::finish(cx, pending, res.map(ReplyValue::Json))?;
                Ok(Some(()))
            }
            "ai.closeChat" => {
                let res = self
                    .link
                    .ai_broker
                    .close_chat(&plugin_id, runtime_id, &args[0])
                    .map(Some);
                Self::finish(cx, pending, res.map(ReplyValue::Json))?;
                Ok(Some(()))
            }
            "ai.registerTools" => {
                let res = self
                    .link
                    .ai_broker
                    .register_sidebar_tools(&plugin_id, &plugin_name, runtime_id, &args[0])
                    .map(Some);
                Self::finish(cx, pending, res.map(ReplyValue::Json))?;
                Ok(Some(()))
            }
            "ai.setContext" => {
                let res = self
                    .link
                    .ai_broker
                    .set_sidebar_context(&plugin_id, &plugin_name, runtime_id, &args[0])
                    .map(|()| None);
                Self::finish(cx, pending, res.map(ReplyValue::Json))?;
                Ok(Some(()))
            }
            "agent.selectTargets" => {
                let res = self
                    .link
                    .ai_broker
                    .agent_select_targets(&plugin_id, runtime_id)
                    .map(Some);
                Self::finish(cx, pending, res.map(ReplyValue::Json))?;
                Ok(Some(()))
            }
            "agent.listChats" => {
                let res = self.link.ai_broker.agent_list_chats(&plugin_id).map(Some);
                Self::finish(cx, pending, res.map(ReplyValue::Json))?;
                Ok(Some(()))
            }
            "agent.openChat" => {
                let res = self
                    .link
                    .ai_broker
                    .agent_open_chat(&plugin_id, runtime_id, &args[0])
                    .map(Some);
                Self::finish(cx, pending, res.map(ReplyValue::Json))?;
                Ok(Some(()))
            }
            "agent.send" => {
                self.audit_decision("ai.agent.use", method, true);
                let id = self.next_id();
                self.pending.borrow_mut().insert(id, pending);
                let ai = Arc::clone(&self.link.ai_broker);
                let params = args[0].clone();
                rt.spawn(async move {
                    let res = ai
                        .agent_send(&plugin_id, runtime_id, &params, stop)
                        .await
                        .map(Some);
                    let _ = reply_tx.try_send(Command::Reply(id, res.map(ReplyValue::Json)));
                });
                Ok(Some(()))
            }
            "agent.read" => {
                let id = self.next_id();
                self.pending.borrow_mut().insert(id, pending);
                let ai = Arc::clone(&self.link.ai_broker);
                let params = args[0].clone();
                rt.spawn(async move {
                    let res = ai
                        .agent_read(&plugin_id, runtime_id, &params)
                        .await
                        .map(Some);
                    let _ = reply_tx.try_send(Command::Reply(id, res.map(ReplyValue::Json)));
                });
                Ok(Some(()))
            }
            "agent.history" => {
                let res = self
                    .link
                    .ai_broker
                    .agent_history(&plugin_id, runtime_id, &args[0])
                    .map(Some);
                Self::finish(cx, pending, res.map(ReplyValue::Json))?;
                Ok(Some(()))
            }
            "agent.stop" => {
                let res = self
                    .link
                    .ai_broker
                    .agent_stop(&plugin_id, runtime_id, &args[0])
                    .map(Some);
                Self::finish(cx, pending, res.map(ReplyValue::Json))?;
                Ok(Some(()))
            }
            "agent.closeChat" => {
                let res = self
                    .link
                    .ai_broker
                    .agent_close_chat(&plugin_id, runtime_id, &args[0])
                    .map(Some);
                Self::finish(cx, pending, res.map(ReplyValue::Json))?;
                Ok(Some(()))
            }
            _ => {
                self.enqueue_host_request(
                    method,
                    permission,
                    false,
                    args,
                    None,
                    pending,
                );
                Ok(Some(()))
            }
        }
    }

    pub(super) fn start_stream_read(
        &self,
        cx: &Ctx<'js>,
        handle_id: String,
    ) -> Result<Promise<'js>> {
        let (promise, resolve, reject) = cx.promise()?;
        if self.link.stop.is_cancelled() || self.pending.borrow().len() >= 64 {
            reject.call::<_, ()>((OVERLOAD,))?;
            return Ok(promise);
        }
        let Some(rt) = self.link.tokio.as_ref() else {
            reject.call::<_, ()>((UNAVAILABLE,))?;
            return Ok(promise);
        };
        let id = self.next_id();
        self.pending.borrow_mut().insert(
            id,
            Pending {
                resolve,
                reject,
                frame_bytes: Some(0),
                max_reply: MAX_FRAME,
                local: None,
            },
        );
        let broker = Arc::clone(&self.link.byte_streams);
        let plugin = self.link.plugin.clone();
        let runtime_id = self.link.runtime_id;
        let reply = self.link.reply.clone();
        rt.spawn(async move {
            let res = broker.read(&plugin, runtime_id, &handle_id).await;
            let _ = reply.try_send(Command::Reply(id, res.map(ReplyValue::Bytes)));
        });
        Ok(promise)
    }

    pub(super) fn start_stream_write(
        &self,
        cx: &Ctx<'js>,
        handle_id: String,
        bytes: Vec<u8>,
    ) -> Result<Promise<'js>> {
        let (promise, resolve, reject) = cx.promise()?;
        if self.link.stop.is_cancelled() {
            reject.call::<_, ()>((DENIED,))?;
            return Ok(promise);
        }
        if bytes.is_empty() || bytes.len() > 262_144 || self.pending.borrow().len() >= 64 {
            reject.call::<_, ()>((OVERLOAD,))?;
            return Ok(promise);
        }
        let Some(rt) = self.link.tokio.as_ref() else {
            reject.call::<_, ()>((UNAVAILABLE,))?;
            return Ok(promise);
        };
        let id = self.next_id();
        self.pending.borrow_mut().insert(
            id,
            Pending {
                resolve,
                reject,
                frame_bytes: Some(bytes.len()),
                max_reply: MAX_FRAME,
                local: None,
            },
        );
        let broker = Arc::clone(&self.link.byte_streams);
        let plugin = self.link.plugin.clone();
        let runtime_id = self.link.runtime_id;
        let reply = self.link.reply.clone();
        rt.spawn(async move {
            let res = broker.write(&plugin, runtime_id, &handle_id, bytes).await;
            let _ = reply.try_send(Command::Reply(
                id,
                res.map(|()| ReplyValue::Json(None)),
            ));
        });
        Ok(promise)
    }

    pub(super) fn start_stream_end_write(
        &self,
        cx: &Ctx<'js>,
        handle_id: String,
    ) -> Result<Promise<'js>> {
        let (promise, resolve, reject) = cx.promise()?;
        let Some(rt) = self.link.tokio.as_ref() else {
            reject.call::<_, ()>((UNAVAILABLE,))?;
            return Ok(promise);
        };
        let id = self.next_id();
        self.pending.borrow_mut().insert(
            id,
            Pending {
                resolve,
                reject,
                frame_bytes: Some(0),
                max_reply: MAX_FRAME,
                local: None,
            },
        );
        let broker = Arc::clone(&self.link.byte_streams);
        let plugin = self.link.plugin.clone();
        let runtime_id = self.link.runtime_id;
        let reply = self.link.reply.clone();
        rt.spawn(async move {
            let res = broker.end_write(&plugin, runtime_id, &handle_id).await;
            let _ = reply.try_send(Command::Reply(
                id,
                res.map(|()| ReplyValue::Json(None)),
            ));
        });
        Ok(promise)
    }

    pub(super) fn start_stream_upgrade_tls(
        &self,
        cx: &Ctx<'js>,
        body: String,
    ) -> Result<Promise<'js>> {
        let (promise, resolve, reject) = cx.promise()?;
        let params: Json = serde_json::from_str(&body)
            .map_err(|_| Exception::throw_type(cx, "Invalid request"))?;
        let Some(handle_id) = params["handleId"].as_str().map(str::to_owned) else {
            reject.call::<_, ()>(("Invalid handleId",))?;
            return Ok(promise);
        };
        let Some(rt) = self.link.tokio.as_ref() else {
            reject.call::<_, ()>((UNAVAILABLE,))?;
            return Ok(promise);
        };
        let id = self.next_id();
        self.pending.borrow_mut().insert(
            id,
            Pending {
                resolve,
                reject,
                frame_bytes: Some(body.len()),
                max_reply: MAX_FRAME,
                local: None,
            },
        );
        let broker = Arc::clone(&self.link.byte_streams);
        let plugin = self.link.plugin.clone();
        let runtime_id = self.link.runtime_id;
        let reply = self.link.reply.clone();
        rt.spawn(async move {
            let res = broker
                .upgrade_tls(&plugin, runtime_id, &handle_id, &params)
                .await
                .map(|v| ReplyValue::Json(Some(v)));
            let _ = reply.try_send(Command::Reply(id, res));
        });
        Ok(promise)
    }

    pub(super) fn start_stream_close(
        &self,
        cx: &Ctx<'js>,
        handle_id: String,
    ) -> Result<Promise<'js>> {
        let (promise, resolve, _) = cx.promise()?;
        self.link
            .byte_streams
            .close(&self.link.plugin, self.link.runtime_id, &handle_id);
        resolve.call::<_, ()>(())?;
        Ok(promise)
    }
}

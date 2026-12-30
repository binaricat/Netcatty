//! Binary channels live for the terminal session, independently of its opening
//! request. Guest references are weak. No JS objects cross the worker boundary.
use super::*;
use bytes::Bytes;
use std::sync::atomic::Ordering::AcqRel;
use std::sync::Weak;

pub(super) struct Duplex {
    input: async_channel::Receiver<Bytes>,
    output: async_channel::Sender<Bytes>,
    stop: CancellationToken,
    runtime: tokio::runtime::Handle,
    reading: AtomicBool,
    writing: AtomicBool,
}

impl Drop for Duplex {
    fn drop(&mut self) {
        self.stop.cancel();
        self.input.close();
        self.output.close();
    }
}

impl Session {
    pub(in crate::plugin_host) async fn open_duplex(
        &self,
        payload: Json,
        input: async_channel::Receiver<Bytes>,
        output: async_channel::Sender<Bytes>,
        stop: &CancellationToken,
    ) -> Outcome<Json> {
        if self.kind != "connection" {
            return Err(invalid("Wrong connection provider"));
        }
        self.duplex
            .set(Arc::new(Duplex {
                input,
                output,
                stop: stop.clone(),
                runtime: tokio::runtime::Handle::current(),
                reading: AtomicBool::new(false),
                writing: AtomicBool::new(false),
            }))
            .map_err(|_| invalid("Connection already opened"))?;
        self.invoke("open", payload, None, stop).await
    }
}

fn active(weak: &Weak<Duplex>) -> Result<Arc<Duplex>> {
    weak.upgrade()
        .filter(|d| !d.stop.is_cancelled())
        .ok_or(Error::Unknown)
}

impl Duplex {
    fn busy(&self, write: bool) -> &AtomicBool {
        if write {
            &self.writing
        } else {
            &self.reading
        }
    }
    fn start<'js>(
        self: &Arc<Self>,
        cx: &Ctx<'js>,
        bridge: &rpc::Bridge<'js>,
        data: Option<Bytes>,
    ) -> Result<rquickjs::Promise<'js>> {
        let write = data.is_some();
        let (promise, resolve, reject) = cx.promise()?;
        if bridge.pending.borrow().len() >= 64 || self.busy(write).swap(true, AcqRel) {
            reject.call::<_, ()>((rpc::OVERLOAD,))?;
            return Ok(promise);
        }
        let id = bridge.next_id();
        bridge.pending.borrow_mut().insert(
            id,
            rpc::Pending {
                resolve,
                reject,
                frame_bytes: None,
                max_reply: 0,
                local: None,
            },
        );
        let tx = bridge.link.reply.clone();
        let worker = bridge.link.stop.clone();
        let session = self.stop.clone();
        let input = self.input.clone();
        let output = self.output.clone();
        let weak = Arc::downgrade(self);
        self.runtime.spawn(async move {
            let io=async {
                match data {
                    Some(bytes)=>output.send(bytes).await.map(|_|rpc::ReplyValue::Json(None)).map_err(|_|"Output closed"),
                    None=>Ok(rpc::ReplyValue::Bytes(input.recv().await.ok().map(|b|b.to_vec()))),
                }
            };
            let reply=tokio::select!{
                biased;
                _=worker.cancelled()=>return,
                _=session.cancelled()=>if write {Err("Connection closed")} else {Ok(rpc::ReplyValue::Bytes(None))},
                result=io=>result,
            };
            if let Some(d)=weak.upgrade() {
                d.busy(write).store(false,Ordering::Release);
            }
            if tx.try_send(Command::Reply(id,reply)).is_err() { worker.cancel(); }
        });
        Ok(promise)
    }
}

pub(super) fn handles<'js>(
    cx: &Ctx<'js>,
    bridge: &Rc<rpc::Bridge<'js>>,
    weak: &Weak<Duplex>,
) -> Result<Object<'js>> {
    let object = Object::new(cx.clone())?;
    let read = weak.clone();
    let reader = Rc::downgrade(bridge);
    object.set(
        "read",
        Function::new(cx.clone(), move |cx: Ctx<'js>| {
            let Ok(stream) = active(&read) else {
                let (promise, resolve, _) = cx.promise()?;
                resolve.call::<_, ()>((rquickjs::Null,))?;
                return Ok(promise);
            };
            stream.start(&cx, reader.upgrade().ok_or(Error::Unknown)?.as_ref(), None)
        })?,
    )?;
    let write = weak.clone();
    let writer = Rc::downgrade(bridge);
    object.set(
        "write",
        Function::new(
            cx.clone(),
            move |cx: Ctx<'js>, data: rquickjs::TypedArray<'js, u8>| {
                let stream =
                    active(&write).map_err(|_| Exception::throw_type(&cx, "Output closed"))?;
                // SAFETY: copy before any JS re-entry and never hold the slice across await.
                let bytes = unsafe { data.as_bytes() }
                    .filter(|b| (1..=65536).contains(&b.len()))
                    .ok_or(Error::Unknown)?;
                let payload = Bytes::copy_from_slice(bytes);
                stream.start(
                    &cx,
                    writer.upgrade().ok_or(Error::Unknown)?.as_ref(),
                    Some(payload),
                )
            },
        )?,
    )?;
    let end = weak.clone();
    object.set(
        "end",
        Function::new(cx.clone(), move || {
            if let Some(d) = end.upgrade() {
                d.output.close();
            }
        })?,
    )?;
    let cancel = weak.clone();
    object.set(
        "cancel",
        Function::new(cx.clone(), move || {
            if let Some(d) = cancel.upgrade() {
                d.stop.cancel();
            }
        })?,
    )?;
    Ok(object)
}

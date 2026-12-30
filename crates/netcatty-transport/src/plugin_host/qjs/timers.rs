//! Bounded timers owned by a single runtime. No polling when idle.
use super::*;
use rquickjs::function::{Args, Opt, Rest};

struct Timer<'js> {
    due: Instant,
    interval: Option<Duration>,
    callback: Function<'js>,
    args: Vec<Value<'js>>,
}

#[derive(Default)]
pub(super) struct Timers<'js> {
    next: Cell<u32>,
    jobs: RefCell<HashMap<u32, Timer<'js>>>,
}

impl<'js> Timers<'js> {
    pub fn install(self: &Rc<Self>, ctx: &Ctx<'js>) -> Result<()> {
        for (name, repeat) in [("setTimeout", false), ("setInterval", true)] {
            let timers = Rc::downgrade(self);
            ctx.globals().set(
                name,
                Function::new(
                    ctx.clone(),
                    move |ctx: Ctx<'js>,
                          callback: Function<'js>,
                          delay: Opt<f64>,
                          args: Rest<Value<'js>>| {
                        let timers = timers.upgrade().ok_or(Error::Unknown)?;
                        if timers.jobs.borrow().len() >= 1024 || args.0.len() > 64 {
                            return Err(Exception::throw_range(&ctx, "timer limit"));
                        }
                        let id = timers.next.get().wrapping_add(1);
                        timers.next.set(id);
                        let delay = Duration::from_millis(
                            (delay.0.unwrap_or(0.) as u64).clamp(1, i32::MAX as u64),
                        );
                        timers.jobs.borrow_mut().insert(
                            id,
                            Timer {
                                due: Instant::now() + delay,
                                interval: repeat.then_some(delay),
                                callback,
                                args: args.0,
                            },
                        );
                        Ok(id)
                    },
                )?,
            )?;
        }
        for name in ["clearTimeout", "clearInterval"] {
            let timers = Rc::downgrade(self);
            ctx.globals().set(
                name,
                Function::new(ctx.clone(), move |id: Opt<Value<'js>>| {
                    if let (Some(t), Some(id)) = (timers.upgrade(), id.0.and_then(|v| v.as_int())) {
                        t.jobs.borrow_mut().remove(&(id as u32));
                    }
                })?,
            )?;
        }
        ctx.globals().set(
            "queueMicrotask",
            Function::new(ctx.clone(), |f: Function<'js>| f.defer(()))?,
        )?;
        Ok(())
    }

    pub fn wait(&self) -> Option<Duration> {
        self.jobs
            .borrow()
            .values()
            .map(|t| t.due)
            .min()
            .map(|due| due.saturating_duration_since(Instant::now()))
    }

    pub fn fire(&self, ctx: &Ctx<'js>) -> Result<()> {
        let next = self
            .jobs
            .borrow()
            .iter()
            .min_by_key(|(id, t)| (t.due, **id))
            .map(|(id, _)| *id);
        let Some(id) = next else { return Ok(()) };
        let Some(mut task) = self.jobs.borrow_mut().remove(&id) else {
            return Ok(());
        };
        let callback = task.callback.clone();
        let mut args = Args::new(ctx.clone(), task.args.len());
        args.push_args(task.args.iter().cloned())?;
        if let Some(interval) = task.interval {
            task.due = Instant::now() + interval;
            self.jobs.borrow_mut().insert(id, task);
        }
        args.apply(&callback)
    }
}

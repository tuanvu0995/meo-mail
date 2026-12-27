//! The core on its own Tokio threads. The UI thread never waits for it: `Bridge::run` starts a task, and the
//! task hands its result back to the UI thread with `slint::invoke_from_event_loop`.

use flectar_mail_core::Core;
use flectar_mail_core::config::Paths;
use flectar_mail_core::events::CoreEvent;
use flectar_mail_core::oauth::redirect::LoopbackRedirectBroker;
use std::any::Any;
use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub struct Bridge {
    pub core: Arc<Core>,
    runtime: tokio::runtime::Handle,
}

pub struct Started {
    pub bridge: Bridge,
    // Keeps the runtime's threads alive for as long as Mail runs.
    _runtime: tokio::runtime::Runtime,
}

/// Mail's folders: `$C3_APPDATA` on MeoOS, else `$XDG_DATA_HOME/meo-mail` or `~/.local/share/meo-mail`.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("MEO_MAIL_DATA").or_else(|| std::env::var_os("C3_APPDATA")) {
        return PathBuf::from(dir);
    }
    if let Some(dir) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(dir).join("meo-mail");
    }
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
    home.join(".local/share/meo-mail")
}

pub fn start(data: PathBuf) -> anyhow::Result<Started> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .thread_name("mail-core")
        .enable_all()
        .build()?;
    let credentials = crate::secrets::store(&data)?;
    let paths = Paths::new(data.join("profile"), data.join("cache"));
    let core = runtime.block_on(Core::start_mail_ui_with_platform(
        paths,
        credentials,
        Arc::new(LoopbackRedirectBroker::default()),
    ))?;
    let bridge = Bridge { core: Arc::new(core), runtime: runtime.handle().clone() };
    Ok(Started { bridge, _runtime: runtime })
}

impl Bridge {
    /// Runs `work` on the core's threads, then `done` with its result on the UI thread. Call it on the UI
    /// thread: `done` stays there (it may hold `Rc`s and windows) and only the result crosses threads.
    pub fn run<T, F, D>(&self, work: impl FnOnce(Arc<Core>) -> F + Send + 'static, done: D)
    where
        T: Send + 'static,
        F: Future<Output = T> + Send + 'static,
        D: FnOnce(T) + 'static,
    {
        let id = PENDING.with(|p| {
            let mut p = p.borrow_mut();
            p.next += 1;
            let id = p.next;
            p.waiting.insert(id, Box::new(move |out: Box<dyn Any + Send>| {
                if let Ok(out) = out.downcast::<T>() {
                    done(*out);
                }
            }));
            id
        });
        let core = self.core.clone();
        self.runtime.spawn(async move {
            let out: Box<dyn Any + Send> = Box::new(work(core).await);
            let _ = slint::invoke_from_event_loop(move || {
                let done = PENDING.with(|p| p.borrow_mut().waiting.remove(&id));
                if let Some(done) = done {
                    done(out);
                }
            });
        });
    }

    /// Calls `on_event` on the UI thread for each event of the core.
    pub fn forward_events(&self, on_event: impl Fn(CoreEvent) + Send + Sync + Clone + 'static) {
        let mut rx = self.core.bus.subscribe();
        self.runtime.spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(event) => {
                        let f = on_event.clone();
                        let _ = slint::invoke_from_event_loop(move || f(event));
                    }
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(_) => break,
                }
            }
        });
    }
}

type Done = Box<dyn FnOnce(Box<dyn Any + Send>)>;

#[derive(Default)]
struct Pending {
    next: u64,
    waiting: HashMap<u64, Done>,
}

thread_local! {
    /// The UI-thread halves of the calls under way, by number.
    static PENDING: RefCell<Pending> = RefCell::new(Pending::default());
}

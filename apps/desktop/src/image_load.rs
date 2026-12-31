use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender, SyncSender, TrySendError},
    },
    thread,
};
use tianruo_core::ImageInput;

type Decoded = Result<ImageInput, String>;

struct Job {
    path: PathBuf,
    reply: Sender<Decoded>,
}

pub struct Loader {
    pending: Arc<Mutex<Option<Job>>>,
    wake: SyncSender<()>,
}

impl Loader {
    pub fn spawn(decode: impl Fn(&Path) -> Decoded + Send + 'static) -> std::io::Result<Self> {
        let pending = Arc::new(Mutex::new(None::<Job>));
        let next = Arc::clone(&pending);
        let (wake, ready) = mpsc::sync_channel(1);
        thread::Builder::new()
            .name("tianruo-image".into())
            .spawn(move || {
                while ready.recv().is_ok() {
                    let job = next.lock().unwrap().take();
                    if let Some(job) = job {
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            decode(&job.path)
                        }))
                        .unwrap_or_else(|_| Err("图片解码异常".into()));
                        let _ = job.reply.send(result);
                    }
                }
            })?;
        Ok(Self { pending, wake })
    }

    pub fn submit(&self, path: &Path) -> Receiver<Decoded> {
        let (reply, result) = mpsc::channel();
        *self.pending.lock().unwrap() = Some(Job {
            path: path.to_owned(),
            reply,
        });
        // A full wake channel already guarantees the worker will check the latest slot.
        if let Err(TrySendError::Disconnected(_)) = self.wake.try_send(()) {
            self.pending.lock().unwrap().take();
        }
        result
    }
}

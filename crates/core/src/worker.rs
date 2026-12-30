use crate::{OcrBackend, OcrError, OcrRequest, OcrResult};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

struct State {
    pending: Option<OcrRequest>,
    closed: bool,
}

struct Shared {
    state: Mutex<State>,
    ready: Condvar,
    latest_generation: AtomicU64,
}

/// A single OCR thread that keeps at most one queued capture.
/// A newer request replaces an unprocessed request, and stale in-flight results are dropped.
pub struct OcrWorker {
    shared: Arc<Shared>,
    results: Receiver<WorkerMessage>,
    thread: Option<JoinHandle<()>>,
}

struct WorkerMessage {
    generation: u64,
    result: Result<OcrResult, OcrError>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkerClosed;

impl OcrWorker {
    pub fn spawn(backend: impl OcrBackend + 'static) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                pending: None,
                closed: false,
            }),
            ready: Condvar::new(),
            latest_generation: AtomicU64::new(0),
        });
        let (result_tx, results) = mpsc::channel();
        let worker_shared = Arc::clone(&shared);

        let thread = thread::Builder::new()
            .name("tianruo-ocr".into())
            .spawn(move || run(backend, worker_shared, result_tx))?;

        Ok(Self {
            shared,
            results,
            thread: Some(thread),
        })
    }

    /// Replaces queued work. In-flight work finishes but its stale result is discarded.
    pub fn submit(&self, request: OcrRequest) -> Result<(), WorkerClosed> {
        let generation = request.generation.0;
        let mut state = self.lock_state();
        if state.closed {
            return Err(WorkerClosed);
        }
        if self
            .shared
            .latest_generation
            .fetch_max(generation, Ordering::AcqRel)
            > generation
        {
            return Ok(());
        }
        if state
            .pending
            .as_ref()
            .is_none_or(|pending| pending.generation.0 <= generation)
        {
            state.pending = Some(request);
        }
        self.shared.ready.notify_one();
        Ok(())
    }

    pub fn try_recv(&self) -> Result<Result<OcrResult, OcrError>, TryRecvError> {
        loop {
            let message = self.results.try_recv()?;
            if message.generation == self.current_generation() {
                return Ok(message.result);
            }
        }
    }

    pub fn recv_timeout(
        &self,
        timeout: Duration,
    ) -> Result<Result<OcrResult, OcrError>, RecvTimeoutError> {
        let start = Instant::now();
        loop {
            let message = self
                .results
                .recv_timeout(timeout.saturating_sub(start.elapsed()))?;
            if message.generation == self.current_generation() {
                return Ok(message.result);
            }
        }
    }

    /// Stops accepting work and waits for any in-flight inference to finish.
    pub fn shutdown(mut self) -> thread::Result<()> {
        self.close();
        if let Some(thread) = self.thread.take() {
            thread.join()
        } else {
            Ok(())
        }
    }

    fn current_generation(&self) -> u64 {
        self.shared.latest_generation.load(Ordering::Acquire)
    }

    fn close(&self) {
        let mut state = self.lock_state();
        state.closed = true;
        state.pending = None;
        self.shared.ready.notify_one();
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, State> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

impl Drop for OcrWorker {
    fn drop(&mut self) {
        self.close();
        // shortcut: dropping is nonblocking, an in-flight backend finishes before the detached thread exits
    }
}

fn run(mut backend: impl OcrBackend, shared: Arc<Shared>, results: mpsc::Sender<WorkerMessage>) {
    loop {
        let request = {
            let mut state = shared
                .state
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            while state.pending.is_none() && !state.closed {
                state = shared
                    .ready
                    .wait(state)
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            if state.closed {
                return;
            }
            state.pending.take().expect("pending request checked")
        };

        let generation = request.generation.0;
        if shared.latest_generation.load(Ordering::Acquire) != generation {
            continue;
        }
        let result = request.options.validate().and_then(|()| {
            catch_unwind(AssertUnwindSafe(|| backend.recognize(&request)))
                .unwrap_or_else(|_| Err(OcrError::Backend("OCR backend panicked".into())))
                .and_then(|result| {
                    if result.generation.0 == generation {
                        Ok(result)
                    } else {
                        Err(OcrError::Backend(
                            "OCR backend returned a mismatched generation".into(),
                        ))
                    }
                })
        });

        let state = shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.closed && shared.latest_generation.load(Ordering::Acquire) == generation {
            let _ = results.send(WorkerMessage { generation, result });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Generation, ImageInput, OcrOptions, PixelFormat};

    struct BlockingBackend {
        started: mpsc::Sender<u64>,
        release: Receiver<()>,
    }

    impl OcrBackend for BlockingBackend {
        fn recognize(&mut self, request: &OcrRequest) -> Result<OcrResult, OcrError> {
            self.started.send(request.generation.0).unwrap();
            self.release.recv().unwrap();
            Ok(OcrResult {
                generation: request.generation,
                blocks: Vec::new(),
            })
        }
    }

    fn request(generation: u64) -> OcrRequest {
        OcrRequest {
            generation: Generation(generation),
            image: ImageInput::new(1, 1, 3, PixelFormat::Bgr8, vec![0; 3]).unwrap(),
            options: OcrOptions::default(),
        }
    }

    #[test]
    fn only_latest_queued_and_in_flight_result_is_returned() {
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let worker = OcrWorker::spawn(BlockingBackend {
            started: started_tx,
            release: release_rx,
        })
        .unwrap();

        worker.submit(request(1)).unwrap();
        assert_eq!(started_rx.recv_timeout(Duration::from_secs(1)), Ok(1));
        worker.submit(request(2)).unwrap();
        worker.submit(request(3)).unwrap();
        release_tx.send(()).unwrap();
        assert_eq!(started_rx.recv_timeout(Duration::from_secs(1)), Ok(3));
        release_tx.send(()).unwrap();

        let result = worker
            .recv_timeout(Duration::from_secs(1))
            .unwrap()
            .unwrap();
        assert_eq!(result.generation, Generation(3));
        assert_eq!(worker.try_recv(), Err(TryRecvError::Empty));
    }

    #[test]
    fn polling_discards_results_queued_before_a_newer_submission() {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                pending: None,
                closed: false,
            }),
            ready: Condvar::new(),
            latest_generation: AtomicU64::new(2),
        });
        let (sender, results) = mpsc::channel();
        sender
            .send(WorkerMessage {
                generation: 1,
                result: Ok(OcrResult {
                    generation: Generation(1),
                    blocks: Vec::new(),
                }),
            })
            .unwrap();
        let worker = OcrWorker {
            shared,
            results,
            thread: None,
        };
        assert_eq!(worker.try_recv(), Err(TryRecvError::Empty));
    }
}

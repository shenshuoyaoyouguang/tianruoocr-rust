use crate::{Generation, OcrBackend, OcrError, OcrRequest, OcrResult, OcrStage};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// The submitted generation identifies both successful and failed requests.
#[derive(Debug, PartialEq)]
pub struct OcrCompletion {
    pub generation: Generation,
    pub result: Result<OcrResult, OcrError>,
}

#[derive(Default)]
struct State {
    latest_generation: u64,
    completed: Option<OcrCompletion>,
    pending: Option<OcrRequest>,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    ready: Condvar,
    completed: Condvar,
}

/// A single OCR thread with one queued capture and one unread completion at most.
/// A newer request replaces an unprocessed request, and stale in-flight results are dropped.
pub struct OcrWorker {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkerClosed;

impl OcrWorker {
    pub fn spawn(backend: impl OcrBackend + 'static) -> std::io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let worker_shared = Arc::clone(&shared);

        let thread = thread::Builder::new()
            .name("tianruo-ocr".into())
            .spawn(move || run(backend, worker_shared))?;

        Ok(Self {
            shared,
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
        if generation < state.latest_generation {
            return Ok(());
        }
        state.latest_generation = generation;
        state.completed = None;
        state.pending = Some(request);
        self.shared.ready.notify_one();
        Ok(())
    }

    pub fn try_recv(&self) -> Result<OcrCompletion, TryRecvError> {
        let mut state = self.lock_state();
        if state.closed {
            return Err(TryRecvError::Disconnected);
        }
        state.completed.take().ok_or(TryRecvError::Empty)
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<OcrCompletion, RecvTimeoutError> {
        let (mut state, _) = self
            .shared
            .completed
            .wait_timeout_while(self.lock_state(), timeout, |state| {
                !state.closed && state.completed.is_none()
            })
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.closed {
            return Err(RecvTimeoutError::Disconnected);
        }
        state.completed.take().ok_or(RecvTimeoutError::Timeout)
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

    fn close(&self) {
        let mut state = self.lock_state();
        state.closed = true;
        state.pending = None;
        state.completed = None;
        self.shared.completed.notify_all();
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

fn run(mut backend: impl OcrBackend, shared: Arc<Shared>) {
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
        let result = request.options.validate().and_then(|()| {
            catch_unwind(AssertUnwindSafe(|| backend.recognize(&request)))
                .unwrap_or_else(|_| Err(OcrError::at(OcrStage::Worker, "OCR backend panicked")))
                .and_then(|result| {
                    if result.generation.0 == generation {
                        Ok(result)
                    } else {
                        Err(OcrError::at(
                            OcrStage::Worker,
                            "OCR backend returned a mismatched generation",
                        ))
                    }
                })
        });

        let mut state = shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !state.closed && state.latest_generation == generation {
            state.completed = Some(OcrCompletion {
                generation: request.generation,
                result,
            });
            shared.completed.notify_one();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ImageInput, OcrOptions, PixelFormat};
    use std::sync::mpsc::{self, Receiver};

    struct BlockingBackend {
        started: mpsc::Sender<u64>,
        release: Receiver<Result<(), OcrError>>,
    }

    impl OcrBackend for BlockingBackend {
        fn recognize(&mut self, request: &OcrRequest) -> Result<OcrResult, OcrError> {
            self.started.send(request.generation.0).unwrap();
            self.release.recv().unwrap()?;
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

    const TIMEOUT: Duration = Duration::from_secs(2);

    fn blocking_worker() -> (OcrWorker, Receiver<u64>, mpsc::Sender<Result<(), OcrError>>) {
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let worker = OcrWorker::spawn(BlockingBackend {
            started: started_tx,
            release: release_rx,
        })
        .unwrap();
        (worker, started_rx, release_tx)
    }

    fn wait_for_completion(worker: &OcrWorker) -> std::sync::MutexGuard<'_, State> {
        let (state, _) = worker
            .shared
            .completed
            .wait_timeout_while(worker.lock_state(), TIMEOUT, |state| {
                state.completed.is_none()
            })
            .unwrap();
        assert!(state.completed.is_some());
        state
    }

    #[test]
    fn only_latest_queued_and_in_flight_result_is_returned() {
        let (worker, started, release) = blocking_worker();
        worker.submit(request(1)).unwrap();
        assert_eq!(started.recv_timeout(TIMEOUT), Ok(1));
        worker.submit(request(2)).unwrap();
        worker.submit(request(3)).unwrap();
        release.send(Ok(())).unwrap();
        assert_eq!(started.recv_timeout(TIMEOUT), Ok(3));
        release.send(Ok(())).unwrap();

        let completion = worker.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(completion.generation, Generation(3));
        let result = completion.result.unwrap();
        assert_eq!(result.generation, Generation(3));
        assert_eq!(worker.try_recv(), Err(TryRecvError::Empty));
    }

    #[test]
    fn unread_completions_never_block_or_accumulate() {
        let (worker, started, release) = blocking_worker();
        for generation in 1..=100 {
            worker.submit(request(generation)).unwrap();
            assert_eq!(started.recv_timeout(TIMEOUT), Ok(generation));
            release.send(Ok(())).unwrap();
            let state = wait_for_completion(&worker);
            let result = state.completed.as_ref().unwrap().result.as_ref().unwrap();
            assert_eq!(result.generation, Generation(generation));
        }
        worker.submit(request(1)).unwrap();
        assert_eq!(worker.try_recv().unwrap().generation, Generation(100));
        assert_eq!(worker.try_recv(), Err(TryRecvError::Empty));
    }

    #[test]
    fn newer_submission_discards_an_unread_error() {
        let (worker, started, release) = blocking_worker();
        worker.submit(request(1)).unwrap();
        assert_eq!(started.recv_timeout(TIMEOUT), Ok(1));
        release
            .send(Err(OcrError::Backend("stale".into())))
            .unwrap();
        assert!(matches!(
            wait_for_completion(&worker).completed,
            Some(OcrCompletion {
                generation: Generation(1),
                result: Err(_)
            })
        ));

        worker.submit(request(2)).unwrap();
        assert_eq!(started.recv_timeout(TIMEOUT), Ok(2));
        assert_eq!(worker.try_recv(), Err(TryRecvError::Empty));
        let current = || OcrError::Backend("current".into());
        release.send(Err(current())).unwrap();
        assert_eq!(
            worker.recv_timeout(TIMEOUT),
            Ok(OcrCompletion {
                generation: Generation(2),
                result: Err(current())
            })
        );
    }

    #[test]
    fn backend_faults_keep_the_request_generation_and_worker_alive() {
        struct FaultyBackend;
        impl OcrBackend for FaultyBackend {
            fn recognize(&mut self, request: &OcrRequest) -> Result<OcrResult, OcrError> {
                let generation = match request.generation.0 {
                    1 => panic!("backend failure"),
                    2 => Generation(99),
                    _ => request.generation,
                };
                Ok(OcrResult {
                    generation,
                    blocks: Vec::new(),
                })
            }
        }

        let worker = OcrWorker::spawn(FaultyBackend).unwrap();
        for (id, message) in [
            (1, "OCR backend panicked"),
            (2, "OCR backend returned a mismatched generation"),
        ] {
            worker.submit(request(id)).unwrap();
            let completion = worker.recv_timeout(TIMEOUT).unwrap();
            assert_eq!(completion.generation, Generation(id));
            assert_eq!(
                completion.result,
                Err(OcrError::at(OcrStage::Worker, message))
            );
        }
        worker.submit(request(3)).unwrap();
        let completion = worker.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(completion.result.unwrap().generation, Generation(3));
        worker.shutdown().unwrap();
    }

    #[test]
    fn invalid_options_fail_before_calling_the_backend() {
        let (worker, started, _release) = blocking_worker();
        let mut invalid = request(7);
        invalid.options.det_limit_side_len = 0;
        worker.submit(invalid).unwrap();
        let completion = worker.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(completion.generation, Generation(7));
        assert!(matches!(
            completion.result,
            Err(OcrError::InvalidOptions(_))
        ));
        assert_eq!(started.try_recv(), Err(TryRecvError::Empty));
    }

    #[test]
    fn empty_worker_times_out_until_closed() {
        let (worker, _started, _release) = blocking_worker();
        assert_eq!(
            worker.recv_timeout(Duration::from_millis(1)),
            Err(RecvTimeoutError::Timeout)
        );
        worker.close();
        assert_eq!(worker.try_recv(), Err(TryRecvError::Disconnected));
        assert_eq!(
            worker.recv_timeout(Duration::ZERO),
            Err(RecvTimeoutError::Disconnected)
        );
        assert_eq!(worker.submit(request(1)), Err(WorkerClosed));
        worker.shutdown().unwrap();
    }

    #[test]
    fn drop_returns_before_blocked_inference_finishes() {
        let (worker, started, release) = blocking_worker();
        worker.submit(request(1)).unwrap();
        assert_eq!(started.recv_timeout(TIMEOUT), Ok(1));
        let (dropped, done) = mpsc::channel();
        thread::spawn(move || {
            drop(worker);
            dropped.send(()).unwrap();
        });
        assert_eq!(done.recv_timeout(TIMEOUT), Ok(()));
        release.send(Ok(())).unwrap();
        assert_eq!(
            started.recv_timeout(TIMEOUT),
            Err(RecvTimeoutError::Disconnected)
        );
    }

    #[test]
    fn shutdown_waits_for_blocked_inference_and_discards_pending_work() {
        let (worker, started, release) = blocking_worker();
        worker.submit(request(1)).unwrap();
        assert_eq!(started.recv_timeout(TIMEOUT), Ok(1));
        worker.submit(request(2)).unwrap();
        let shared = Arc::clone(&worker.shared);
        let shutdown = thread::spawn(move || worker.shutdown().unwrap());
        let (state, _) = shared
            .completed
            .wait_timeout_while(shared.state.lock().unwrap(), TIMEOUT, |state| !state.closed)
            .unwrap();
        assert!(state.closed);
        drop(state);
        assert!(!shutdown.is_finished());
        release.send(Ok(())).unwrap();
        assert_eq!(
            started.recv_timeout(TIMEOUT),
            Err(RecvTimeoutError::Disconnected)
        );
        shutdown.join().unwrap();
    }
}

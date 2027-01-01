//! 翻译工作线程：单在途、最新优先生效、代次隔离、按批重试与总时限。
//!
//! 与 `tianruo_core::OcrWorker` 相同的提交/完成语义：新请求替换未开始的排队请求，
//! 过期结果不发布。区别在于取消不强行中断在途的传输层调用，而是在返回后丢弃结果，
//! 由单次请求超时（[`crate::ATTEMPT_TIMEOUT_MS`]）与总时限共同兜底。

use crate::{CancelFlag, Lang, TranslateCache, TranslateError, TranslateRequest, Translator};
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{RecvTimeoutError, TryRecvError};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// 默认可重试错误的最大重试次数：重试 1 次，即最多尝试 2 次。
pub const MAX_RETRIES: usize = 1;
/// 两次尝试之间的等待时间。
pub const RETRY_DELAY: Duration = Duration::from_secs(1);
/// 整次翻译的总时限，从工作线程开始处理算起。
pub const TOTAL_DEADLINE: Duration = Duration::from_secs(20);
/// 取消检查与退避等待的轮询间隔上限。
const POLL_INTERVAL: Duration = Duration::from_millis(50);

/// 工作线程的重试与时限参数；测试可缩短等待，生产使用默认值。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkerPolicy {
    pub max_retries: usize,
    pub retry_delay: Duration,
    pub total_deadline: Duration,
    pub poll_interval: Duration,
}

impl Default for WorkerPolicy {
    fn default() -> Self {
        Self {
            max_retries: MAX_RETRIES,
            retry_delay: RETRY_DELAY,
            total_deadline: TOTAL_DEADLINE,
            poll_interval: POLL_INTERVAL,
        }
    }
}

/// 一次翻译任务的完整输入：与编辑区行号对齐的段、以及按上限切好的批次。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranslateJob {
    pub generation: u64,
    /// 缓存键里的服务标识，例如 `baidu`。
    pub provider: String,
    pub from: Lang,
    pub to: Lang,
    /// 与编辑区每一行对应；空白行为 `None`。
    pub lines: Vec<Option<String>>,
    /// 每批包含的行下标；空行不出现。
    pub batches: Vec<Vec<usize>>,
}

/// 翻译成功结果；`lines` 与编辑区行号一一对应，空白行仍为 `None`。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TranslatedLines {
    pub lines: Vec<Option<String>>,
    pub from: Lang,
    pub to: Lang,
}

/// 带代次的完成事件；过期代次不会被发布。
#[derive(Debug, PartialEq, Eq)]
pub struct TranslateCompletion {
    pub generation: u64,
    pub result: Result<TranslatedLines, TranslateError>,
}

/// 工作线程已关闭。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WorkerClosed;

#[derive(Default)]
struct State {
    latest_generation: u64,
    completed: Option<TranslateCompletion>,
    pending: Option<TranslateJob>,
    active: Option<(u64, CancelFlag)>,
    closed: bool,
}

#[derive(Default)]
struct Shared {
    state: Mutex<State>,
    ready: Condvar,
    completed: Condvar,
}

/// 单后台线程的翻译执行器；同一时刻最多一个在途任务和一个待处理任务。
pub struct TranslateWorker {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
}

impl TranslateWorker {
    /// 使用默认重试与时限策略启动线程。
    pub fn spawn(
        translator: impl Translator + 'static,
        cache: Arc<Mutex<TranslateCache>>,
    ) -> io::Result<Self> {
        Self::spawn_with_policy(translator, cache, WorkerPolicy::default())
    }

    /// 使用自定义策略启动线程；主要用于测试缩短等待时间。
    pub fn spawn_with_policy(
        translator: impl Translator + 'static,
        cache: Arc<Mutex<TranslateCache>>,
        policy: WorkerPolicy,
    ) -> io::Result<Self> {
        let shared = Arc::new(Shared::default());
        let worker_shared = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("tianruo-translate".into())
            .spawn(move || run(translator, cache, policy, worker_shared))?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// 提交任务；更早的代次会被忽略，未开始的旧任务被替换。
    pub fn submit(&self, job: TranslateJob) -> Result<(), WorkerClosed> {
        let generation = job.generation;
        let mut state = self.lock_state();
        if state.closed {
            return Err(WorkerClosed);
        }
        if generation < state.latest_generation {
            return Ok(());
        }
        state.latest_generation = generation;
        // 新请求取代在途旧请求：置取消位，使旧任务尽快在批间/重试等待处退出，
        // 既不再占用翻译线程，也不再向缓存写入旧译文。
        if let Some((active, flag)) = &state.active
            && *active < generation
        {
            flag.cancel();
        }
        state.completed = None;
        state.pending = Some(job);
        self.shared.ready.notify_one();
        Ok(())
    }

    /// 只取消匹配代次的排队或在途任务；命中后返回 `true`。
    ///
    /// 排队任务立即以 [`TranslateError::Cancelled`] 完成；在途任务置取消位，
    /// 结果到达后在发布前被替换为取消，不写入缓存。
    pub fn cancel(&self, generation: u64) -> bool {
        if generation == 0 {
            return false;
        }
        let mut state = self.lock_state();
        if state.closed {
            return false;
        }
        let queued = state
            .pending
            .as_ref()
            .is_some_and(|job| job.generation == generation);
        let active = state
            .active
            .as_ref()
            .filter(|(active, flag)| *active == generation && !flag.is_cancelled())
            .map(|(_, flag)| flag.clone());
        if !queued && active.is_none() {
            return false;
        }
        if queued {
            state.pending = None;
        }
        if let Some(flag) = &active {
            flag.cancel();
        }
        if active.is_none() && state.latest_generation == generation {
            state.completed = Some(TranslateCompletion {
                generation,
                result: Err(TranslateError::Cancelled),
            });
            self.shared.completed.notify_one();
        }
        true
    }

    pub fn try_recv(&self) -> Result<TranslateCompletion, TryRecvError> {
        let mut state = self.lock_state();
        if state.closed {
            return Err(TryRecvError::Disconnected);
        }
        state.completed.take().ok_or(TryRecvError::Empty)
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<TranslateCompletion, RecvTimeoutError> {
        let (mut state, _) = self
            .shared
            .completed
            .wait_timeout_while(self.lock_state(), timeout, |state| {
                !state.closed && state.completed.is_none()
            })
            .unwrap_or_else(PoisonError::into_inner);
        if state.closed {
            return Err(RecvTimeoutError::Disconnected);
        }
        state.completed.take().ok_or(RecvTimeoutError::Timeout)
    }

    /// 停止接收新任务并等待在途任务结束。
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
        if let Some((_, flag)) = &state.active {
            flag.cancel();
        }
        state.pending = None;
        state.completed = None;
        self.shared.completed.notify_all();
        self.shared.ready.notify_one();
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, State> {
        self.shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for TranslateWorker {
    fn drop(&mut self) {
        self.close();
        // 丢弃不阻塞：在途传输结束后线程自行退出。
    }
}

fn run(
    mut translator: impl Translator,
    cache: Arc<Mutex<TranslateCache>>,
    policy: WorkerPolicy,
    shared: Arc<Shared>,
) {
    loop {
        let (job, cancel) = {
            let mut state = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
            while state.pending.is_none() && !state.closed {
                state = shared
                    .ready
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            if state.closed {
                return;
            }
            let job = state.pending.take().expect("pending checked");
            let cancel = CancelFlag::default();
            state.active = Some((job.generation, cancel.clone()));
            (job, cancel)
        };

        let result = catch_unwind(AssertUnwindSafe(|| {
            run_job(&mut translator, &cache, &job, &cancel, &policy)
        }))
        .unwrap_or(Err(TranslateError::Protocol));

        let mut state = shared.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.active = None;
        let result = if cancel.is_cancelled() {
            Err(TranslateError::Cancelled)
        } else {
            result
        };
        if !state.closed && state.latest_generation == job.generation {
            state.completed = Some(TranslateCompletion {
                generation: job.generation,
                result,
            });
            shared.completed.notify_one();
        }
    }
}

fn run_job(
    translator: &mut dyn Translator,
    cache: &Mutex<TranslateCache>,
    job: &TranslateJob,
    cancel: &CancelFlag,
    policy: &WorkerPolicy,
) -> Result<TranslatedLines, TranslateError> {
    let deadline = Instant::now() + policy.total_deadline;
    let mut lines = job.lines.clone();
    for batch in &job.batches {
        if cancel.is_cancelled() {
            return Err(TranslateError::Cancelled);
        }
        let mut misses = Vec::new();
        {
            let guard = cache.lock().unwrap_or_else(PoisonError::into_inner);
            for &index in batch {
                let source = job.lines[index].as_deref().unwrap_or_default();
                match guard.get(&job.provider, job.from, job.to, source) {
                    Some(hit) => lines[index] = Some(hit.to_owned()),
                    None => misses.push(index),
                }
            }
        }
        if misses.is_empty() {
            continue;
        }
        let texts: Vec<String> = misses
            .iter()
            .map(|&index| job.lines[index].clone().unwrap_or_default())
            .collect();
        let translated = translate_batch(translator, job, &texts, cancel, policy, deadline)?;
        if cancel.is_cancelled() {
            return Err(TranslateError::Cancelled);
        }
        if translated.len() != misses.len() {
            return Err(TranslateError::Protocol);
        }
        let mut guard = cache.lock().unwrap_or_else(PoisonError::into_inner);
        // 持锁后再确认一次取消，避免取消落在上面检查与写入之间。
        if cancel.is_cancelled() {
            return Err(TranslateError::Cancelled);
        }
        for ((&index, source), target) in misses.iter().zip(&texts).zip(translated) {
            guard.insert(&job.provider, job.from, job.to, source, &target);
            lines[index] = Some(target);
        }
    }
    Ok(TranslatedLines {
        lines,
        from: job.from,
        to: job.to,
    })
}

fn translate_batch(
    translator: &mut dyn Translator,
    job: &TranslateJob,
    texts: &[String],
    cancel: &CancelFlag,
    policy: &WorkerPolicy,
    deadline: Instant,
) -> Result<Vec<String>, TranslateError> {
    let request = TranslateRequest {
        from: job.from,
        to: job.to,
        texts: texts.to_vec(),
    };
    let mut retries = 0usize;
    loop {
        if cancel.is_cancelled() {
            return Err(TranslateError::Cancelled);
        }
        if Instant::now() >= deadline {
            return Err(TranslateError::Timeout);
        }
        let outcome = catch_unwind(AssertUnwindSafe(|| translator.translate(&request, cancel)));
        match outcome {
            Ok(Ok(translated)) => return Ok(translated.texts),
            Ok(Err(error)) => {
                if !error.retryable() || retries >= policy.max_retries {
                    return Err(error);
                }
                retries += 1;
                wait_retry(cancel, policy, deadline)?;
            }
            Err(_) => return Err(TranslateError::Protocol),
        }
    }
}

/// 退避等待；期间响应取消与总时限。
fn wait_retry(
    cancel: &CancelFlag,
    policy: &WorkerPolicy,
    deadline: Instant,
) -> Result<(), TranslateError> {
    let wake = Instant::now() + policy.retry_delay;
    loop {
        if cancel.is_cancelled() {
            return Err(TranslateError::Cancelled);
        }
        let now = Instant::now();
        if now >= deadline {
            return Err(TranslateError::Timeout);
        }
        if now >= wake {
            return Ok(());
        }
        let step = wake
            .saturating_duration_since(now)
            .min(policy.poll_interval)
            .max(Duration::from_millis(1));
        thread::sleep(step);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Translated;
    use std::sync::mpsc;

    const TIMEOUT: Duration = Duration::from_secs(3);

    fn fast_policy() -> WorkerPolicy {
        WorkerPolicy {
            max_retries: 1,
            retry_delay: Duration::from_millis(10),
            total_deadline: Duration::from_millis(400),
            poll_interval: Duration::from_millis(2),
        }
    }

    type Responder =
        Box<dyn FnMut(&TranslateRequest, &CancelFlag) -> Result<Translated, TranslateError> + Send>;

    struct Scripted {
        calls: Arc<Mutex<Vec<Vec<String>>>>,
        respond: Responder,
    }

    impl Scripted {
        fn new(
            respond: impl FnMut(&TranslateRequest, &CancelFlag) -> Result<Translated, TranslateError>
            + Send
            + 'static,
        ) -> (Self, Arc<Mutex<Vec<Vec<String>>>>) {
            let calls = Arc::new(Mutex::new(Vec::new()));
            (
                Self {
                    calls: Arc::clone(&calls),
                    respond: Box::new(respond),
                },
                calls,
            )
        }
    }

    impl Translator for Scripted {
        fn translate(
            &mut self,
            request: &TranslateRequest,
            cancel: &CancelFlag,
        ) -> Result<Translated, TranslateError> {
            self.calls.lock().unwrap().push(request.texts.clone());
            (self.respond)(request, cancel)
        }
    }

    fn job(generation: u64, lines: &[Option<&str>], batches: &[&[usize]]) -> TranslateJob {
        TranslateJob {
            generation,
            provider: "baidu".into(),
            from: Lang::Zh,
            to: Lang::En,
            lines: lines.iter().map(|line| line.map(str::to_owned)).collect(),
            batches: batches.iter().map(|batch| batch.to_vec()).collect(),
        }
    }

    fn echo()
    -> impl FnMut(&TranslateRequest, &CancelFlag) -> Result<Translated, TranslateError> + Send {
        |request, _| {
            Ok(Translated {
                texts: request
                    .texts
                    .iter()
                    .map(|text| format!("[{text}]"))
                    .collect(),
            })
        }
    }

    #[test]
    fn successful_job_aligns_lines_and_fills_cache() {
        let (translator, calls) = Scripted::new(echo());
        let cache = Arc::new(Mutex::new(TranslateCache::default()));
        let worker =
            TranslateWorker::spawn_with_policy(translator, Arc::clone(&cache), fast_policy())
                .unwrap();
        worker
            .submit(job(1, &[Some("甲"), None, Some("乙")], &[&[0, 2]]))
            .unwrap();
        let completion = worker.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(completion.generation, 1);
        let result = completion.result.unwrap();
        assert_eq!(
            result.lines,
            vec![Some("[甲]".into()), None, Some("[乙]".into())]
        );
        assert_eq!(result.from, Lang::Zh);
        assert_eq!(result.to, Lang::En);
        assert_eq!(
            calls.lock().unwrap().as_slice(),
            &[vec!["甲".to_owned(), "乙".to_owned()]]
        );
        assert_eq!(cache.lock().unwrap().len(), 2);
        worker.shutdown().unwrap();
    }

    #[test]
    fn cached_segments_skip_network_and_only_misses_are_requested() {
        let (translator, calls) = Scripted::new(echo());
        let cache = Arc::new(Mutex::new(TranslateCache::new(8)));
        cache
            .lock()
            .unwrap()
            .insert("baidu", Lang::Zh, Lang::En, "甲", "[甲]");
        let worker =
            TranslateWorker::spawn_with_policy(translator, Arc::clone(&cache), fast_policy())
                .unwrap();
        worker
            .submit(job(1, &[Some("甲"), Some("乙")], &[&[0, 1]]))
            .unwrap();
        let result = worker.recv_timeout(TIMEOUT).unwrap().result.unwrap();
        assert_eq!(result.lines, vec![Some("[甲]".into()), Some("[乙]".into())]);
        assert_eq!(calls.lock().unwrap().as_slice(), &[vec!["乙".to_owned()]]);
        // 再次提交相同内容时全部命中缓存。
        worker
            .submit(job(2, &[Some("甲"), Some("乙")], &[&[0, 1]]))
            .unwrap();
        let result = worker.recv_timeout(TIMEOUT).unwrap().result.unwrap();
        assert_eq!(result.lines, vec![Some("[甲]".into()), Some("[乙]".into())]);
        assert_eq!(calls.lock().unwrap().len(), 1);
        worker.shutdown().unwrap();
    }

    #[test]
    fn retryable_error_is_retried_once_then_succeeds() {
        let mut attempts = 0;
        let (translator, calls) = Scripted::new(move |request, _| {
            attempts += 1;
            if attempts == 1 {
                Err(TranslateError::Timeout)
            } else {
                Ok(Translated {
                    texts: request.texts.iter().map(|_| "ok".to_owned()).collect(),
                })
            }
        });
        let cache = Arc::new(Mutex::new(TranslateCache::default()));
        let worker = TranslateWorker::spawn_with_policy(translator, cache, fast_policy()).unwrap();
        worker.submit(job(1, &[Some("甲")], &[&[0]])).unwrap();
        let result = worker.recv_timeout(TIMEOUT).unwrap().result.unwrap();
        assert_eq!(result.lines, vec![Some("ok".into())]);
        assert_eq!(calls.lock().unwrap().len(), 2);
        worker.shutdown().unwrap();
    }

    #[test]
    fn retryable_error_gives_up_after_one_retry_without_caching() {
        let (translator, calls) = Scripted::new(move |_, _| Err(TranslateError::RateLimited));
        let cache = Arc::new(Mutex::new(TranslateCache::default()));
        let worker =
            TranslateWorker::spawn_with_policy(translator, Arc::clone(&cache), fast_policy())
                .unwrap();
        worker.submit(job(1, &[Some("甲")], &[&[0]])).unwrap();
        assert_eq!(
            worker.recv_timeout(TIMEOUT).unwrap().result,
            Err(TranslateError::RateLimited)
        );
        assert_eq!(calls.lock().unwrap().len(), 2);
        assert!(cache.lock().unwrap().is_empty());
        worker.shutdown().unwrap();
    }

    #[test]
    fn non_retryable_errors_are_not_retried() {
        for error in [
            TranslateError::Unauthorized,
            TranslateError::QuotaExceeded,
            TranslateError::UnsupportedLanguage,
            TranslateError::ContentRejected,
            TranslateError::Protocol,
            TranslateError::Unknown(12345),
        ] {
            let expected = error.clone();
            let (translator, calls) = Scripted::new(move |_, _| Err(error.clone()));
            let cache = Arc::new(Mutex::new(TranslateCache::default()));
            let worker =
                TranslateWorker::spawn_with_policy(translator, cache, fast_policy()).unwrap();
            worker.submit(job(1, &[Some("甲")], &[&[0]])).unwrap();
            assert_eq!(worker.recv_timeout(TIMEOUT).unwrap().result, Err(expected));
            assert_eq!(calls.lock().unwrap().len(), 1);
            worker.shutdown().unwrap();
        }
    }

    #[test]
    fn total_deadline_stops_retry_wait() {
        let (translator, calls) = Scripted::new(move |_, _| Err(TranslateError::Network));
        let cache = Arc::new(Mutex::new(TranslateCache::default()));
        let policy = WorkerPolicy {
            max_retries: 5,
            retry_delay: Duration::from_secs(30),
            total_deadline: Duration::from_millis(60),
            poll_interval: Duration::from_millis(2),
        };
        let worker = TranslateWorker::spawn_with_policy(translator, cache, policy).unwrap();
        let started = Instant::now();
        worker.submit(job(1, &[Some("甲")], &[&[0]])).unwrap();
        assert_eq!(
            worker.recv_timeout(TIMEOUT).unwrap().result,
            Err(TranslateError::Timeout)
        );
        assert!(started.elapsed() < Duration::from_secs(1));
        assert_eq!(calls.lock().unwrap().len(), 1);
        worker.shutdown().unwrap();
    }

    #[test]
    fn earlier_successful_batch_is_cached_even_if_later_batch_fails() {
        let mut batch_calls = 0;
        let (translator, _calls) = Scripted::new(move |request, _| {
            batch_calls += 1;
            if batch_calls == 1 {
                Ok(Translated {
                    texts: request.texts.iter().map(|_| "ok".to_owned()).collect(),
                })
            } else {
                Err(TranslateError::Unauthorized)
            }
        });
        let cache = Arc::new(Mutex::new(TranslateCache::default()));
        let worker =
            TranslateWorker::spawn_with_policy(translator, Arc::clone(&cache), fast_policy())
                .unwrap();
        worker
            .submit(job(1, &[Some("甲"), Some("乙")], &[&[0], &[1]]))
            .unwrap();
        assert_eq!(
            worker.recv_timeout(TIMEOUT).unwrap().result,
            Err(TranslateError::Unauthorized)
        );
        assert_eq!(cache.lock().unwrap().len(), 1);
        assert_eq!(
            cache.lock().unwrap().get("baidu", Lang::Zh, Lang::En, "甲"),
            Some("ok")
        );
        worker.shutdown().unwrap();
    }

    #[test]
    fn translator_panic_is_reported_and_worker_keeps_serving() {
        let mut first = true;
        let (translator, _calls) = Scripted::new(move |request, _| {
            if std::mem::take(&mut first) {
                panic!("boom");
            }
            Ok(Translated {
                texts: request.texts.iter().map(|_| "ok".to_owned()).collect(),
            })
        });
        let cache = Arc::new(Mutex::new(TranslateCache::default()));
        let worker = TranslateWorker::spawn_with_policy(translator, cache, fast_policy()).unwrap();
        worker.submit(job(1, &[Some("甲")], &[&[0]])).unwrap();
        assert_eq!(
            worker.recv_timeout(TIMEOUT).unwrap().result,
            Err(TranslateError::Protocol)
        );
        worker.submit(job(2, &[Some("甲")], &[&[0]])).unwrap();
        assert!(worker.recv_timeout(TIMEOUT).unwrap().result.is_ok());
        worker.shutdown().unwrap();
    }

    #[test]
    fn mismatched_result_length_is_protocol_error() {
        let (translator, _calls) = Scripted::new(move |_, _| {
            Ok(Translated {
                texts: vec!["only one".into()],
            })
        });
        let cache = Arc::new(Mutex::new(TranslateCache::default()));
        let worker =
            TranslateWorker::spawn_with_policy(translator, Arc::clone(&cache), fast_policy())
                .unwrap();
        worker
            .submit(job(1, &[Some("甲"), Some("乙")], &[&[0, 1]]))
            .unwrap();
        assert_eq!(
            worker.recv_timeout(TIMEOUT).unwrap().result,
            Err(TranslateError::Protocol)
        );
        assert!(cache.lock().unwrap().is_empty());
        worker.shutdown().unwrap();
    }

    struct BlockingTranslator {
        started: mpsc::Sender<u64>,
        release: Mutex<mpsc::Receiver<Result<Vec<String>, TranslateError>>>,
    }

    impl Translator for BlockingTranslator {
        fn translate(
            &mut self,
            request: &TranslateRequest,
            _cancel: &CancelFlag,
        ) -> Result<Translated, TranslateError> {
            let _ = self.started.send(0);
            let _ = request;
            self.release
                .lock()
                .unwrap()
                .recv()
                .unwrap()
                .map(|texts| Translated { texts })
        }
    }

    struct BlockingWorker {
        worker: TranslateWorker,
        started: mpsc::Receiver<u64>,
        release: mpsc::Sender<Result<Vec<String>, TranslateError>>,
        cache: Arc<Mutex<TranslateCache>>,
    }

    fn blocking_worker() -> BlockingWorker {
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let cache = Arc::new(Mutex::new(TranslateCache::default()));
        let worker = TranslateWorker::spawn_with_policy(
            BlockingTranslator {
                started: started_tx,
                release: Mutex::new(release_rx),
            },
            Arc::clone(&cache),
            fast_policy(),
        )
        .unwrap();
        BlockingWorker {
            worker,
            started: started_rx,
            release: release_tx,
            cache,
        }
    }

    #[test]
    fn newer_jobs_replace_queued_work_and_older_generations_are_ignored() {
        let BlockingWorker {
            worker,
            started,
            release,
            ..
        } = blocking_worker();
        worker.submit(job(1, &[Some("甲")], &[&[0]])).unwrap();
        started.recv_timeout(TIMEOUT).unwrap();
        worker.submit(job(2, &[Some("乙")], &[&[0]])).unwrap();
        worker.submit(job(3, &[Some("丙")], &[&[0]])).unwrap();
        worker.submit(job(2, &[Some("旧")], &[&[0]])).unwrap();
        release.send(Ok(vec!["一".into()])).unwrap();
        started.recv_timeout(TIMEOUT).unwrap();
        release.send(Ok(vec!["三".into()])).unwrap();
        let completion = worker.recv_timeout(TIMEOUT).unwrap();
        assert_eq!(completion.generation, 3);
        assert_eq!(completion.result.unwrap().lines, vec![Some("三".into())]);
        assert_eq!(worker.try_recv(), Err(TryRecvError::Empty));
        worker.shutdown().unwrap();
    }

    #[test]
    fn cancelling_queued_job_completes_immediately_as_cancelled() {
        let BlockingWorker {
            worker,
            started,
            release,
            ..
        } = blocking_worker();
        worker.submit(job(1, &[Some("甲")], &[&[0]])).unwrap();
        started.recv_timeout(TIMEOUT).unwrap();
        worker.submit(job(2, &[Some("乙")], &[&[0]])).unwrap();
        assert!(worker.cancel(2));
        assert_eq!(
            worker.recv_timeout(TIMEOUT).unwrap().result,
            Err(TranslateError::Cancelled)
        );
        assert!(!worker.cancel(2));
        release.send(Ok(vec!["一".into()])).unwrap();
        worker.shutdown().unwrap();
    }

    #[test]
    fn cancelling_in_flight_job_discards_late_success_and_skips_cache() {
        let BlockingWorker {
            worker,
            started,
            release,
            cache,
        } = blocking_worker();
        worker.submit(job(1, &[Some("甲")], &[&[0]])).unwrap();
        started.recv_timeout(TIMEOUT).unwrap();
        assert!(worker.cancel(1));
        release.send(Ok(vec!["迟到".into()])).unwrap();
        assert_eq!(
            worker.recv_timeout(TIMEOUT).unwrap().result,
            Err(TranslateError::Cancelled)
        );
        assert!(!worker.cancel(1));
        assert!(cache.lock().unwrap().is_empty());
        worker.shutdown().unwrap();
    }

    #[test]
    fn cancel_during_retry_wait_returns_cancelled_promptly() {
        let (translator, calls) = Scripted::new(move |request, cancel| {
            cancel.cancel();
            let _ = request;
            Err(TranslateError::Timeout)
        });
        let cache = Arc::new(Mutex::new(TranslateCache::default()));
        let worker = TranslateWorker::spawn_with_policy(translator, cache, fast_policy()).unwrap();
        let started = Instant::now();
        worker.submit(job(1, &[Some("甲")], &[&[0]])).unwrap();
        assert_eq!(
            worker.recv_timeout(TIMEOUT).unwrap().result,
            Err(TranslateError::Cancelled)
        );
        assert!(started.elapsed() < Duration::from_millis(500));
        assert_eq!(calls.lock().unwrap().len(), 1);
        worker.shutdown().unwrap();
    }

    #[test]
    fn closed_worker_rejects_submission_and_cancel() {
        let (translator, _calls) = Scripted::new(echo());
        let cache = Arc::new(Mutex::new(TranslateCache::default()));
        let worker = TranslateWorker::spawn_with_policy(translator, cache, fast_policy()).unwrap();
        worker.close();
        assert_eq!(
            worker.submit(job(1, &[Some("甲")], &[&[0]])),
            Err(WorkerClosed)
        );
        assert!(!worker.cancel(1));
        assert_eq!(worker.try_recv(), Err(TryRecvError::Disconnected));
        worker.shutdown().unwrap();
    }
}

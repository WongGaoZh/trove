use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use tokio::sync::{Notify, Semaphore, oneshot};

use crate::cancel::CancellationToken;
use crate::collection::{Collection, Request};
use crate::execution::{ExecutionError, ExecutionResult, Executor};
use crate::logs::{HistoryStatus, LogStore};
use crate::variables::VariableContext;

pub const MAX_QUEUED: usize = 100;
pub const MAX_ACTIVE: usize = 2;

static NEXT_EXECUTION_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecutionStatus {
    Queued,
    Running,
    Cancelling,
    Cancelled,
    Finished,
    Failed,
}

pub struct ExecutionHandle {
    pub id: u64,
    status: Arc<Mutex<ExecutionStatus>>,
    cancel: CancellationToken,
    receiver: oneshot::Receiver<Result<ExecutionResult, ExecutionError>>,
}

impl ExecutionHandle {
    pub fn status(&self) -> ExecutionStatus {
        *self
            .status
            .lock()
            .unwrap_or_else(|error| error.into_inner())
    }

    pub fn cancel(&self) {
        self.cancel.cancel();
        let mut status = self
            .status
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        match *status {
            ExecutionStatus::Queued => *status = ExecutionStatus::Cancelled,
            ExecutionStatus::Running => *status = ExecutionStatus::Cancelling,
            _ => {}
        }
    }

    pub fn cancel_token(&self) -> CancellationToken {
        self.cancel.clone()
    }

    pub async fn wait(self) -> Result<ExecutionResult, ExecutionError> {
        self.receiver.await.unwrap_or_else(|_| {
            Err(ExecutionError::Runtime(
                "execution task ended before reporting a result".to_string(),
            ))
        })
    }
}

#[derive(Debug, thiserror::Error)]
pub enum SchedulerError {
    #[error("execution queue is full")]
    QueueFull,
}

#[derive(Clone)]
pub struct ExecutionScheduler {
    inner: Arc<SchedulerInner>,
}

struct SchedulerInner {
    executor: Executor,
    active: Arc<Semaphore>,
    key_queues: Mutex<HashMap<String, Arc<KeyQueue>>>,
    states: Mutex<HashMap<String, Arc<Mutex<VariableContext>>>>,
    logs: Arc<Mutex<LogStore>>,
    queued: AtomicUsize,
}

struct KeyQueue {
    next_ticket: AtomicU64,
    turn: AtomicU64,
    notify: Notify,
    skipped: Mutex<BTreeSet<u64>>,
}

impl KeyQueue {
    fn new() -> Self {
        Self {
            next_ticket: AtomicU64::new(0),
            turn: AtomicU64::new(0),
            notify: Notify::new(),
            skipped: Mutex::new(BTreeSet::new()),
        }
    }

    fn advance(&self, ticket: u64) {
        let mut skipped = self
            .skipped
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if self.turn.load(Ordering::Acquire) == ticket {
            let mut next = ticket.wrapping_add(1);
            while skipped.remove(&next) {
                next = next.wrapping_add(1);
            }
            self.turn.store(next, Ordering::Release);
        }
        drop(skipped);
        self.notify.notify_waiters();
    }

    /// Mark a ticket as cancelled while an earlier ticket still owns the turn.
    /// The ticket is skipped when the predecessor advances. If it is already
    /// this queue's turn, advance immediately so later work is not stranded.
    fn skip(&self, ticket: u64) {
        let mut skipped = self
            .skipped
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let turn = self.turn.load(Ordering::Acquire);
        if ticket < turn {
            return;
        }
        skipped.insert(ticket);
        if turn == ticket {
            // The cancelled ticket is already the current turn. Remove its
            // tombstone before walking over any later cancelled tickets;
            // otherwise every cancellation that races with a predecessor's
            // completion leaves one entry behind forever.
            skipped.remove(&ticket);
            let mut next = ticket.wrapping_add(1);
            while skipped.remove(&next) {
                next = next.wrapping_add(1);
            }
            self.turn.store(next, Ordering::Release);
        }
        drop(skipped);
        self.notify.notify_waiters();
    }
}

struct KeyTurnGuard {
    queue: Arc<KeyQueue>,
    ticket: u64,
}

impl Drop for KeyTurnGuard {
    fn drop(&mut self) {
        self.queue.advance(self.ticket);
    }
}

#[derive(Clone)]
enum JobRequest {
    Id(String),
    Draft(Box<Request>),
}

impl JobRequest {
    fn request_id(&self) -> &str {
        match self {
            JobRequest::Id(id) => id,
            JobRequest::Draft(request) => &request.id,
        }
    }
}

impl ExecutionScheduler {
    pub fn new(executor: Executor) -> Self {
        Self::with_semaphore(executor, Arc::new(Semaphore::new(MAX_ACTIVE)))
    }

    pub fn with_semaphore(executor: Executor, active: Arc<Semaphore>) -> Self {
        Self {
            inner: Arc::new(SchedulerInner {
                executor,
                active,
                key_queues: Mutex::new(HashMap::new()),
                states: Mutex::new(HashMap::new()),
                logs: Arc::new(Mutex::new(LogStore::default())),
                queued: AtomicUsize::new(0),
            }),
        }
    }

    pub fn logs(&self) -> Arc<Mutex<LogStore>> {
        self.inner.logs.clone()
    }

    pub fn replace_collection(&self, collection: &Collection) {
        self.inner.executor.replace_collection(collection.clone());
    }

    pub fn replace_context(
        &self,
        collection: &Collection,
        environment: Option<crate::collection::Environment>,
    ) {
        self.inner
            .executor
            .replace_context(collection.clone(), environment);
    }

    pub fn set_environment_state(&self, key: impl Into<String>, variables: VariableContext) {
        self.inner
            .states
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .insert(key.into(), Arc::new(Mutex::new(variables)));
    }

    pub fn environment_state(&self, key: &str) -> Option<VariableContext> {
        let state = self
            .inner
            .states
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(key)
            .cloned()?;
        Some(
            state
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone(),
        )
    }

    pub fn ensure_environment_state(&self, key: impl Into<String>, variables: VariableContext) {
        let key = key.into();
        let mut states = self
            .inner
            .states
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        states
            .entry(key)
            .or_insert_with(|| Arc::new(Mutex::new(variables)));
    }

    pub fn submit_stateful(
        &self,
        key: impl Into<String>,
        request_id: impl Into<String>,
    ) -> Result<ExecutionHandle, SchedulerError> {
        let key = key.into();
        let state = self
            .inner
            .states
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entry(key.clone())
            .or_insert_with(|| Arc::new(Mutex::new(VariableContext::default())))
            .clone();
        self.submit_inner(key, JobRequest::Id(request_id.into()), None, Some(state))
    }

    pub fn submit_request_stateful(
        &self,
        key: impl Into<String>,
        request: Request,
        variables: VariableContext,
    ) -> Result<ExecutionHandle, SchedulerError> {
        let key = key.into();
        let state = self
            .inner
            .states
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entry(key.clone())
            .or_insert_with(|| Arc::new(Mutex::new(VariableContext::default())))
            .clone();
        self.submit_inner(
            key,
            JobRequest::Draft(Box::new(request)),
            Some(variables),
            Some(state),
        )
    }

    pub fn submit_request(
        &self,
        key: impl Into<String>,
        request: Request,
        variables: VariableContext,
    ) -> Result<ExecutionHandle, SchedulerError> {
        self.submit_inner(
            key.into(),
            JobRequest::Draft(Box::new(request)),
            Some(variables),
            None,
        )
    }

    pub fn submit(
        &self,
        key: impl Into<String>,
        request_id: impl Into<String>,
        variables: VariableContext,
    ) -> Result<ExecutionHandle, SchedulerError> {
        self.submit_inner(
            key.into(),
            JobRequest::Id(request_id.into()),
            Some(variables),
            None,
        )
    }

    fn submit_inner(
        &self,
        key: String,
        job: JobRequest,
        variables: Option<VariableContext>,
        commit_state: Option<Arc<Mutex<VariableContext>>>,
    ) -> Result<ExecutionHandle, SchedulerError> {
        let queued = self.inner.queued.fetch_add(1, Ordering::SeqCst) + 1;
        if queued > MAX_QUEUED {
            self.inner.queued.fetch_sub(1, Ordering::SeqCst);
            return Err(SchedulerError::QueueFull);
        }

        let key_queue = self.key_queue(&key);
        let ticket = key_queue.next_ticket.fetch_add(1, Ordering::Relaxed);
        let id = NEXT_EXECUTION_ID.fetch_add(1, Ordering::SeqCst);
        let status = Arc::new(Mutex::new(ExecutionStatus::Queued));
        let cancel = CancellationToken::new();
        let (sender, receiver) = oneshot::channel();

        let handle = ExecutionHandle {
            id,
            status: status.clone(),
            cancel: cancel.clone(),
            receiver,
        };

        let inner = self.inner.clone();
        tokio::spawn(async move {
            run_job(
                inner,
                id,
                key,
                job,
                variables,
                key_queue,
                ticket,
                status,
                cancel,
                sender,
                commit_state,
            )
            .await;
        });

        Ok(handle)
    }

    fn key_queue(&self, key: &str) -> Arc<KeyQueue> {
        self.inner
            .key_queues
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .entry(key.to_string())
            .or_insert_with(|| Arc::new(KeyQueue::new()))
            .clone()
    }
}

struct QueueSlot {
    inner: Arc<SchedulerInner>,
    active: bool,
}

impl QueueSlot {
    fn release(mut self) {
        self.active = false;
        self.inner.queued.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Drop for QueueSlot {
    fn drop(&mut self) {
        if self.active {
            self.inner.queued.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_job(
    inner: Arc<SchedulerInner>,
    id: u64,
    key: String,
    job: JobRequest,
    variables: Option<VariableContext>,
    key_queue: Arc<KeyQueue>,
    ticket: u64,
    status: Arc<Mutex<ExecutionStatus>>,
    cancel: CancellationToken,
    sender: oneshot::Sender<Result<ExecutionResult, ExecutionError>>,
    commit_state: Option<Arc<Mutex<VariableContext>>>,
) {
    let request_id = job.request_id().to_string();
    let slot = QueueSlot {
        inner: inner.clone(),
        active: true,
    };

    let Some(key_guard) = wait_for_turn(key_queue, ticket, cancel.clone()).await else {
        finish_cancelled(&status, sender);
        return;
    };

    if cancel.is_cancelled() {
        finish_cancelled(&status, sender);
        return;
    }

    // Read the environment snapshot only after acquiring the per-key lock so a
    // queued request observes the previous request's committed variables.
    let variables = match (&commit_state, variables) {
        (Some(state), Some(mut context)) => {
            let state = state.lock().unwrap_or_else(|error| error.into_inner());
            context.environment_session = state.environment_session.clone();
            context.environment_private = state.environment_private.clone();
            context
        }
        (Some(state), None) => state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone(),
        (None, Some(context)) => context,
        (None, None) => VariableContext::default(),
    };

    let permit = tokio::select! {
        result = inner.active.clone().acquire_owned() => match result {
            Ok(permit) => permit,
            Err(_) => {
                finish_error(&status, sender, ExecutionError::Runtime("execution scheduler closed".to_string()));
                return;
            }
        },
        _ = cancel.cancelled() => {
            drop(key_guard);
            finish_cancelled(&status, sender);
            return;
        }
    };

    slot.release();

    if cancel.is_cancelled() {
        drop(permit);
        drop(key_guard);
        finish_cancelled(&status, sender);
        return;
    }

    set_status(&status, ExecutionStatus::Running);
    let started = Instant::now();
    let executor = inner.executor.clone();
    let cancel_exec = cancel.clone();
    let result = tokio::task::spawn_blocking(move || match job {
        JobRequest::Id(request_id) => {
            executor.execute_with_cancel(&request_id, variables, cancel_exec)
        }
        JobRequest::Draft(request) => executor.execute_draft(*request, variables, cancel_exec),
    })
    .await
    .unwrap_or_else(|error| Err(ExecutionError::Runtime(error.to_string())));

    let mut result = result;
    if cancel.is_cancelled()
        && let Ok(execution) = result
    {
        result = Err(ExecutionError::Cancelled {
            response: Some(Box::new(execution.response)),
        });
    }

    let committable = match &result {
        Ok(execution) => Some(&execution.variables),
        Err(ExecutionError::Script(failure)) => Some(&failure.outcome.variables),
        Err(ExecutionError::AfterScript { failure, .. }) => Some(&failure.outcome.variables),
        Err(ExecutionError::WithVariables { variables, .. }) => Some(variables.as_ref()),
        Err(_) => None,
    };
    if let Some(state) = &commit_state
        && let Some(committable) = committable
        && !cancel.is_cancelled()
    {
        let mut state = state.lock().unwrap_or_else(|error| error.into_inner());
        if !cancel.is_cancelled() {
            state.environment_session = committable.environment_session.clone();
            state.environment_private = committable.environment_private.clone();
        }
    }

    let duration_ms = started.elapsed().as_millis() as u64;
    let (history_status, logs) = match &result {
        Ok(execution) => (HistoryStatus::Finished, execution.logs.clone()),
        Err(ExecutionError::Cancelled { .. }) => (HistoryStatus::Cancelled, Vec::new()),
        Err(ExecutionError::Script(failure)) => {
            (HistoryStatus::Failed, failure.outcome.logs.clone())
        }
        Err(ExecutionError::AfterScript { failure, .. }) => {
            (HistoryStatus::Failed, failure.outcome.logs.clone())
        }
        Err(_) => (HistoryStatus::Failed, Vec::new()),
    };
    if let Ok(mut store) = inner.logs.lock() {
        store.record(
            id,
            request_id.clone(),
            key.clone(),
            history_status,
            logs,
            duration_ms,
        );
    }

    let final_status = match &result {
        Ok(_) => ExecutionStatus::Finished,
        Err(ExecutionError::Cancelled { .. }) => ExecutionStatus::Cancelled,
        Err(_) => ExecutionStatus::Failed,
    };
    set_status(&status, final_status);
    let _ = sender.send(result);

    drop(permit);
    drop(key_guard);
}

async fn wait_for_turn(
    queue: Arc<KeyQueue>,
    ticket: u64,
    cancel: CancellationToken,
) -> Option<KeyTurnGuard> {
    loop {
        if cancel.is_cancelled() {
            queue.skip(ticket);
            return None;
        }
        let notified = queue.notify.notified();
        if queue.turn.load(Ordering::Acquire) == ticket {
            drop(notified);
            if cancel.is_cancelled() {
                queue.skip(ticket);
                return None;
            }
            return Some(KeyTurnGuard { queue, ticket });
        }
        tokio::select! {
            _ = notified => {}
            _ = cancel.cancelled() => {
                queue.skip(ticket);
                return None;
            }
        }
    }
}

fn set_status(status: &Arc<Mutex<ExecutionStatus>>, value: ExecutionStatus) {
    *status.lock().unwrap_or_else(|error| error.into_inner()) = value;
}

fn finish_cancelled(
    status: &Arc<Mutex<ExecutionStatus>>,
    sender: oneshot::Sender<Result<ExecutionResult, ExecutionError>>,
) {
    set_status(status, ExecutionStatus::Cancelled);
    let _ = sender.send(Err(ExecutionError::Cancelled { response: None }));
}

fn finish_error(
    status: &Arc<Mutex<ExecutionStatus>>,
    sender: oneshot::Sender<Result<ExecutionResult, ExecutionError>>,
    error: ExecutionError,
) {
    set_status(status, ExecutionStatus::Failed);
    let _ = sender.send(Err(error));
}

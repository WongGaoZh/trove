//! Application-level execution entry shared by the desktop and headless adapters.
//!
//! Permission checks, private credential loading and presentation belong to the
//! calling adapter. The service owns scheduling and submission-time context.
use std::sync::Arc;

use tokio::sync::Semaphore;

use crate::collection::{Collection, Environment, Request};
use crate::execution::{ExecutionError, ExecutionResult, Executor};
use crate::logs::HistoryEntry;
use crate::scheduler::{ExecutionHandle, ExecutionScheduler, MAX_ACTIVE, SchedulerError};
use crate::script::ScriptOptions;
use crate::variables::VariableContext;

/// The prepared executor is not exposed or replaced after submission.
pub struct PreparedExecution {
    executor: Executor,
    request: Request,
    variables: VariableContext,
}

impl PreparedExecution {
    /// Prepare inside a blocking context when loading files or certificates.
    pub fn new(
        collection: Collection,
        environment: Option<Environment>,
        request: Request,
        variables: VariableContext,
    ) -> Result<Self, ExecutionError> {
        let executor = Executor::new(
            collection,
            environment,
            ScriptOptions::default(),
            tokio::runtime::Handle::current(),
        )?;
        Ok(Self {
            executor,
            request,
            variables,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionMode {
    /// Commit process-local environment state between executions (desktop).
    Stateful,
    /// Use only explicitly supplied variables; no cross-call state (MCP).
    Stateless,
}

#[derive(Debug, thiserror::Error)]
pub enum ExecutionServiceError {
    #[error("log state lock poisoned")]
    Logs,
    #[error(transparent)]
    Scheduler(#[from] SchedulerError),
}

pub struct ExecutionService {
    scheduler: ExecutionScheduler,
}

impl std::fmt::Debug for ExecutionService {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ExecutionService")
            .finish_non_exhaustive()
    }
}

impl Default for ExecutionService {
    fn default() -> Self {
        Self::with_semaphore(Arc::new(Semaphore::new(MAX_ACTIVE)))
    }
}

impl ExecutionService {
    /// Several desktop collections can share a workspace-wide active limit.
    pub fn with_semaphore(active: Arc<Semaphore>) -> Self {
        Self {
            scheduler: ExecutionScheduler::for_prepared(active),
        }
    }

    /// The caller supplies an isolated, stable workspace/collection/environment key.
    pub fn submit(
        &self,
        key: String,
        prepared: PreparedExecution,
        session: SessionMode,
    ) -> Result<ExecutionHandle, ExecutionServiceError> {
        Ok(self.scheduler.submit_prepared(
            key,
            prepared.request,
            prepared.variables,
            prepared.executor,
            session == SessionMode::Stateful,
        )?)
    }

    pub fn environment_state(&self, key: &str) -> Option<VariableContext> {
        self.scheduler.environment_state(key)
    }

    pub fn history(&self) -> Result<Vec<HistoryEntry>, ExecutionServiceError> {
        let logs = self.scheduler.logs();
        let logs = logs.lock().map_err(|_| ExecutionServiceError::Logs)?;
        Ok(logs.history().iter().cloned().collect())
    }
}

/// Dropping an awaiting protocol call must cancel work, not leave it running.
/// The desktop keeps its handle separately because it offers explicit cancel.
pub async fn wait_until_done(handle: ExecutionHandle) -> Result<ExecutionResult, ExecutionError> {
    struct CancelOnDrop(Option<crate::cancel::CancellationToken>);
    impl Drop for CancelOnDrop {
        fn drop(&mut self) {
            if let Some(cancel) = &self.0 {
                cancel.cancel();
            }
        }
    }
    let mut guard = CancelOnDrop(Some(handle.cancel_token()));
    let result = handle.wait().await;
    guard.0 = None;
    result
}

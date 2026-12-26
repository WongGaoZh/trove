use std::collections::VecDeque;

use crate::script::ScriptLog;

pub const MAX_CHAIN_ENTRIES: usize = 1_000;
pub const MAX_CHAIN_BYTES: usize = 1024 * 1024;
pub const MAX_GLOBAL_BYTES: usize = 5 * 1024 * 1024;
/// Bound the number of retained chains even when every chain has no entries.
pub const MAX_GLOBAL_CHAINS: usize = 100;
/// Alias kept for callers that describe this limit as a chain count.
pub const MAX_CHAIN_COUNT: usize = MAX_GLOBAL_CHAINS;
pub const MAX_HISTORY: usize = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryStatus {
    Finished,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone)]
pub struct ChainLog {
    pub chain_id: u64,
    pub entries: Vec<ScriptLog>,
    pub omitted: usize,
    pub bytes: usize,
}

#[derive(Debug, Clone)]
pub struct HistoryEntry {
    pub chain_id: u64,
    pub request_id: String,
    pub key: String,
    pub status: HistoryStatus,
    pub log_count: usize,
    pub duration_ms: u64,
}

#[derive(Debug, Default)]
pub struct LogStore {
    chains: VecDeque<ChainLog>,
    history: VecDeque<HistoryEntry>,
    total_bytes: usize,
}

impl LogStore {
    pub fn record(
        &mut self,
        chain_id: u64,
        request_id: String,
        key: String,
        status: HistoryStatus,
        logs: Vec<ScriptLog>,
        duration_ms: u64,
    ) {
        let mut entries = logs;
        let mut omitted = 0;
        let mut bytes: usize = entries.iter().map(log_bytes).sum();

        while entries.len() > MAX_CHAIN_ENTRIES || bytes > MAX_CHAIN_BYTES {
            if entries.is_empty() {
                break;
            }
            let removed = entries.remove(0);
            bytes = bytes.saturating_sub(log_bytes(&removed));
            omitted += 1;
        }

        let log_count = entries.len();
        self.chains.push_back(ChainLog {
            chain_id,
            entries,
            omitted,
            bytes,
        });
        self.total_bytes += bytes;
        while (self.total_bytes > MAX_GLOBAL_BYTES || self.chains.len() > MAX_GLOBAL_CHAINS)
            && !self.chains.is_empty()
        {
            if let Some(removed) = self.chains.pop_front() {
                self.total_bytes = self.total_bytes.saturating_sub(removed.bytes);
            }
        }

        self.history.push_back(HistoryEntry {
            chain_id,
            request_id,
            key,
            status,
            log_count,
            duration_ms,
        });
        while self.history.len() > MAX_HISTORY {
            self.history.pop_front();
        }
    }

    pub fn chain(&self, chain_id: u64) -> Option<&ChainLog> {
        self.chains.iter().find(|chain| chain.chain_id == chain_id)
    }

    pub fn history(&self) -> &VecDeque<HistoryEntry> {
        &self.history
    }

    pub fn total_bytes(&self) -> usize {
        self.total_bytes
    }

    pub fn chain_count(&self) -> usize {
        self.chains.len()
    }
}

fn log_bytes(log: &ScriptLog) -> usize {
    log.message.len() + 32
}

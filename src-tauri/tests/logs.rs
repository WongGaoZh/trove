use rust_api_client_lib::logs::{
    HistoryStatus, LogStore, MAX_CHAIN_BYTES, MAX_CHAIN_ENTRIES, MAX_GLOBAL_BYTES,
    MAX_GLOBAL_CHAINS, MAX_HISTORY,
};
use rust_api_client_lib::script::{ScriptLog, ScriptLogLevel};

fn log(message: String) -> ScriptLog {
    ScriptLog {
        level: ScriptLogLevel::Log,
        message,
        timestamp_millis: 0,
    }
}

fn record(store: &mut LogStore, id: u64, logs: Vec<ScriptLog>) {
    store.record(
        id,
        format!("request-{id}"),
        "key".to_string(),
        HistoryStatus::Finished,
        logs,
        10,
    );
}

#[test]
fn per_chain_entry_limit_keeps_the_newest_entries() {
    let mut store = LogStore::default();
    let logs: Vec<_> = (0..MAX_CHAIN_ENTRIES + 1)
        .map(|index| log(format!("entry-{index}")))
        .collect();
    record(&mut store, 1, logs);

    let chain = store.chain(1).expect("chain");
    assert_eq!(chain.entries.len(), MAX_CHAIN_ENTRIES);
    assert_eq!(chain.omitted, 1);
    assert_eq!(chain.entries.first().unwrap().message, "entry-1");
    assert_eq!(
        chain.entries.last().unwrap().message,
        format!("entry-{MAX_CHAIN_ENTRIES}")
    );
}

#[test]
fn per_chain_byte_limit_drops_oversized_entries() {
    let mut store = LogStore::default();
    record(&mut store, 1, vec![log("x".repeat(MAX_CHAIN_BYTES + 1))]);

    let chain = store.chain(1).expect("chain");
    assert!(chain.entries.is_empty());
    assert_eq!(chain.omitted, 1);
    assert_eq!(chain.bytes, 0);
}

#[test]
fn global_byte_limit_evicts_oldest_chains() {
    let mut store = LogStore::default();
    let message = "x".repeat(MAX_CHAIN_BYTES - 64);
    for id in 1..=6 {
        record(&mut store, id, vec![log(message.clone())]);
    }

    assert!(store.total_bytes() <= MAX_GLOBAL_BYTES);
    assert_eq!(store.chain_count(), 5);
    assert!(store.chain(1).is_none());
    assert!(store.chain(6).is_some());
}

#[test]
fn history_keeps_the_last_fifty_runs() {
    let mut store = LogStore::default();
    for id in 1..=MAX_HISTORY as u64 + 5 {
        record(&mut store, id, Vec::new());
    }

    assert_eq!(store.history().len(), MAX_HISTORY);
    assert_eq!(store.history().front().unwrap().chain_id, 6);
    assert_eq!(
        store.history().back().unwrap().chain_id,
        MAX_HISTORY as u64 + 5
    );
}

#[test]
fn empty_chains_are_bounded_without_dropping_history_metadata() {
    let mut store = LogStore::default();
    for id in 1..=MAX_GLOBAL_CHAINS as u64 + 7 {
        record(&mut store, id, Vec::new());
    }

    assert_eq!(store.chain_count(), MAX_GLOBAL_CHAINS);
    assert!(store.chain(1).is_none());
    assert!(store.chain(MAX_GLOBAL_CHAINS as u64 + 7).is_some());
    assert_eq!(store.total_bytes(), 0);
    assert_eq!(store.history().len(), MAX_HISTORY);
    assert_eq!(
        store.history().back().expect("latest history").chain_id,
        MAX_GLOBAL_CHAINS as u64 + 7
    );
}

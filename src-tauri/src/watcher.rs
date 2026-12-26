use notify::{Config, Event, EventKindMask, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceChange {
    pub collection_roots: Vec<PathBuf>,
    pub workspace_changed: bool,
}

#[derive(Default)]
struct PendingChanges {
    collection_roots: BTreeSet<PathBuf>,
    workspace_changed: bool,
}

impl PendingChanges {
    fn is_empty(&self) -> bool {
        self.collection_roots.is_empty() && !self.workspace_changed
    }

    fn into_change(self) -> WorkspaceChange {
        WorkspaceChange {
            collection_roots: self.collection_roots.into_iter().collect(),
            workspace_changed: self.workspace_changed,
        }
    }
}

enum WatchMessage {
    Event(Event),
    Stop,
}

/// Watches collection directories recursively and reports changes after a
/// quiet debounce window. Workspace watching also classifies its manifest and
/// direct environment YAML files separately from collection changes.
pub struct WorkspaceWatcher {
    watcher: Option<RecommendedWatcher>,
    control: Sender<WatchMessage>,
    thread: Option<JoinHandle<()>>,
}

impl WorkspaceWatcher {
    pub fn start<F>(
        roots: &[PathBuf],
        debounce: Duration,
        on_change: F,
    ) -> Result<Self, notify::Error>
    where
        F: Fn(Vec<PathBuf>) + Send + 'static,
    {
        let roots = normalize_roots(roots);
        Self::start_inner(
            roots.clone(),
            debounce,
            move |event, pending| {
                record_changed_roots(event, &roots, &mut pending.collection_roots);
            },
            move |change| {
                if !change.collection_roots.is_empty() {
                    on_change(change.collection_roots);
                }
            },
        )
    }

    pub fn start_for_workspace<F>(
        workspace_root: &Path,
        collection_roots: &[PathBuf],
        debounce: Duration,
        on_change: F,
    ) -> Result<Self, notify::Error>
    where
        F: Fn(WorkspaceChange) + Send + 'static,
    {
        let workspace_root = normalize_roots(&[workspace_root.to_path_buf()])
            .into_iter()
            .next()
            .unwrap_or_else(|| workspace_root.to_path_buf());
        let collection_roots = normalize_roots(collection_roots);
        let mut roots_to_watch = vec![workspace_root.clone()];
        roots_to_watch.extend(
            collection_roots
                .iter()
                .filter(|root| !root.starts_with(&workspace_root))
                .cloned(),
        );
        let roots_to_watch = normalize_roots(&roots_to_watch);

        Self::start_inner(
            roots_to_watch,
            debounce,
            move |event, pending| {
                record_workspace_changes(event, &workspace_root, &collection_roots, pending);
            },
            on_change,
        )
    }

    fn start_inner<R, F>(
        roots: Vec<PathBuf>,
        debounce: Duration,
        record: R,
        on_change: F,
    ) -> Result<Self, notify::Error>
    where
        R: Fn(&Event, &mut PendingChanges) + Send + 'static,
        F: Fn(WorkspaceChange) + Send + 'static,
    {
        let (sender, receiver) = mpsc::channel::<WatchMessage>();
        let callback_sender = sender.clone();
        let mut watcher = RecommendedWatcher::new(
            move |result: notify::Result<Event>| {
                if let Ok(event) = result {
                    let _ = callback_sender.send(WatchMessage::Event(event));
                }
            },
            Config::default().with_event_kinds(EventKindMask::CORE),
        )?;
        for root in &roots {
            watcher.watch(root, RecursiveMode::Recursive)?;
        }
        let thread = thread::spawn(move || {
            run_debounce(receiver, debounce, record, on_change);
        });
        Ok(Self {
            watcher: Some(watcher),
            control: sender,
            thread: Some(thread),
        })
    }
}

impl Drop for WorkspaceWatcher {
    fn drop(&mut self) {
        let _ = self.control.send(WatchMessage::Stop);
        self.watcher.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn normalize_roots(roots: &[PathBuf]) -> Vec<PathBuf> {
    let mut normalized = roots
        .iter()
        .map(|root| fs::canonicalize(root).unwrap_or_else(|_| root.clone()))
        .collect::<Vec<_>>();
    normalized.sort();
    normalized.dedup();
    normalized
}

fn run_debounce<F>(
    receiver: Receiver<WatchMessage>,
    debounce: Duration,
    record: impl Fn(&Event, &mut PendingChanges),
    on_change: F,
) where
    F: Fn(WorkspaceChange),
{
    let mut pending = PendingChanges::default();
    loop {
        match receiver.recv() {
            Ok(WatchMessage::Stop) | Err(_) => return,
            Ok(WatchMessage::Event(event)) => record(&event, &mut pending),
        }

        let mut deadline = Instant::now() + debounce;
        loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                break;
            }
            match receiver.recv_timeout(remaining) {
                Ok(WatchMessage::Stop) | Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => break,
                Ok(WatchMessage::Event(event)) => {
                    record(&event, &mut pending);
                    deadline = Instant::now() + debounce;
                }
            }
        }

        if !pending.is_empty() {
            on_change(std::mem::take(&mut pending).into_change());
        }
    }
}

fn record_changed_roots(event: &Event, roots: &[PathBuf], pending: &mut BTreeSet<PathBuf>) {
    for path in &event.paths {
        if let Some(root) = most_specific_root(path, roots)
            && is_relevant_path(root, path)
        {
            pending.insert(root.clone());
        }
    }
}

fn record_workspace_changes(
    event: &Event,
    workspace_root: &Path,
    collection_roots: &[PathBuf],
    pending: &mut PendingChanges,
) {
    for path in &event.paths {
        if path.starts_with(workspace_root)
            && is_relevant_path(workspace_root, path)
            && is_workspace_metadata_path(workspace_root, path)
        {
            pending.workspace_changed = true;
            continue;
        }
        if let Some(root) = most_specific_root(path, collection_roots)
            && is_relevant_path(root, path)
        {
            pending.collection_roots.insert(root.clone());
        }
    }
}

fn most_specific_root<'a>(path: &Path, roots: &'a [PathBuf]) -> Option<&'a PathBuf> {
    roots
        .iter()
        .filter(|root| path.starts_with(root))
        .max_by_key(|root| root.components().count())
}

fn is_workspace_metadata_path(workspace_root: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(workspace_root) else {
        return false;
    };
    let components = relative.components().collect::<Vec<_>>();
    if components.len() == 1 {
        return matches!(
            components[0].as_os_str().to_str(),
            Some("workspace.yml" | "workspace.yaml" | "environments")
        );
    }
    if components.len() != 2 || components[0].as_os_str() != "environments" {
        return false;
    }
    components[1]
        .as_os_str()
        .to_str()
        .and_then(|name| Path::new(name).extension())
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            extension.eq_ignore_ascii_case("yml") || extension.eq_ignore_ascii_case("yaml")
        })
}

fn is_relevant_path(root: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(root) else {
        return false;
    };
    relative.components().all(|component| {
        let name = component.as_os_str().to_string_lossy();
        !name.starts_with('.') && name != "node_modules"
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    fn write(root: &Path, relative: &str, contents: &str) {
        let path = root.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent directory");
        }
        fs::write(path, contents).expect("write fixture file");
    }

    #[test]
    fn ignores_hidden_paths_and_dependency_directories() {
        let root = Path::new("/tmp/collection");
        assert!(is_relevant_path(
            root,
            Path::new("/tmp/collection/CDM/folder.yml")
        ));
        assert!(is_relevant_path(root, Path::new("/tmp/collection/CDM")));
        assert!(!is_relevant_path(
            root,
            Path::new("/tmp/collection/.DS_Store")
        ));
        assert!(!is_relevant_path(
            root,
            Path::new("/tmp/collection/.request.yml.tmp-1-2")
        ));
        assert!(!is_relevant_path(
            root,
            Path::new("/tmp/collection/.git/config")
        ));
        assert!(!is_relevant_path(
            root,
            Path::new("/tmp/collection/node_modules/pkg/index.yml")
        ));
    }

    #[test]
    fn maps_changed_paths_to_the_matching_watched_roots() {
        let roots = vec![
            PathBuf::from("/workspace/portal"),
            PathBuf::from("/workspace/dealer"),
        ];
        let mut pending = BTreeSet::new();
        let event = Event {
            kind: notify::EventKind::Any,
            paths: vec![
                PathBuf::from("/workspace/portal/CDM/folder.yml"),
                PathBuf::from("/workspace/portal/.DS_Store"),
                PathBuf::from("/workspace/dealer/requests/list.yml"),
                PathBuf::from("/workspace/other/list.yml"),
            ],
            attrs: Default::default(),
        };

        record_changed_roots(&event, &roots, &mut pending);

        assert_eq!(
            pending.into_iter().collect::<Vec<_>>(),
            vec![
                PathBuf::from("/workspace/dealer"),
                PathBuf::from("/workspace/portal"),
            ]
        );
    }

    #[test]
    fn workspace_metadata_and_collection_changes_are_reported_separately() {
        let workspace_root = PathBuf::from("/workspace");
        let collection_roots = vec![
            PathBuf::from("/workspace/collections/portal"),
            PathBuf::from("/external/dealer"),
        ];
        let event = Event {
            kind: notify::EventKind::Any,
            paths: vec![
                PathBuf::from("/workspace/workspace.yml"),
                PathBuf::from("/workspace/environments/staging.yml"),
                PathBuf::from("/workspace/collections/portal/request.yml"),
                PathBuf::from("/external/dealer/opencollection.yml"),
                PathBuf::from("/workspace/other.yml"),
                PathBuf::from("/workspace/environments/nested/local.yml"),
            ],
            attrs: Default::default(),
        };
        let mut pending = PendingChanges::default();

        record_workspace_changes(&event, &workspace_root, &collection_roots, &mut pending);

        assert!(pending.workspace_changed);
        assert_eq!(
            pending.collection_roots,
            [
                PathBuf::from("/external/dealer"),
                PathBuf::from("/workspace/collections/portal"),
            ]
            .into_iter()
            .collect()
        );
    }

    #[test]
    fn workspace_change_classifier_ignores_hidden_and_nested_environment_files() {
        let workspace_root = PathBuf::from("/workspace");
        let event = Event {
            kind: notify::EventKind::Any,
            paths: vec![
                PathBuf::from("/workspace/environments/.hidden.yml"),
                PathBuf::from("/workspace/environments/nested/local.yml"),
                PathBuf::from("/workspace/collections/local.yml"),
            ],
            attrs: Default::default(),
        };
        let mut pending = PendingChanges::default();

        record_workspace_changes(&event, &workspace_root, &[], &mut pending);

        assert!(pending.is_empty());
    }

    #[test]
    fn reports_collection_root_after_external_file_change() {
        let temp = tempfile::tempdir().expect("tempdir");
        let root = temp.path().join("collection");
        fs::create_dir_all(&root).expect("create collection root");
        write(
            &root,
            "opencollection.yml",
            "opencollection: 1.0.0\ninfo:\n  name: Demo\n",
        );
        let canonical = fs::canonicalize(&root).expect("canonical root");
        let (sender, receiver) = mpsc::channel();
        let _watcher = WorkspaceWatcher::start(
            std::slice::from_ref(&canonical),
            Duration::from_millis(100),
            move |roots| {
                let _ = sender.send(roots);
            },
        )
        .expect("start watcher");

        write(
            &root,
            "CDM/folder.yml",
            "info:\n  name: CDM\n  type: folder\n",
        );
        write(
            &root,
            "CDM/list.yml",
            "info:\n  name: List\n  type: http\nhttp:\n  method: GET\n  url: https://example.test\n",
        );

        let changed = receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("watcher callback");
        assert_eq!(changed, vec![canonical]);
    }

    #[test]
    fn watches_workspace_metadata_and_member_collections_together() {
        let temp = tempfile::tempdir().expect("tempdir");
        let workspace_root = temp.path().join("workspace");
        let collection_root = workspace_root.join("collections/portal");
        fs::create_dir_all(workspace_root.join("environments")).expect("workspace dirs");
        fs::create_dir_all(&collection_root).expect("collection dir");
        write(
            &collection_root,
            "opencollection.yml",
            "opencollection: 1.0.0\ninfo:\n  name: Portal\n",
        );
        fs::write(
            workspace_root.join("workspace.yml"),
            "opencollection: 1.0.0\ninfo:\n  name: Workspace\n  type: workspace\ncollections: []\n",
        )
        .expect("workspace manifest");
        let workspace_root = fs::canonicalize(workspace_root).expect("canonical workspace");
        let collection_root = fs::canonicalize(collection_root).expect("canonical collection");
        let (sender, receiver) = mpsc::channel();
        let _watcher = WorkspaceWatcher::start_for_workspace(
            &workspace_root,
            std::slice::from_ref(&collection_root),
            Duration::from_millis(100),
            move |change| {
                let _ = sender.send(change);
            },
        )
        .expect("start workspace watcher");

        fs::write(
            workspace_root.join("workspace.yml"),
            "opencollection: 1.0.0\ninfo:\n  name: Changed\n  type: workspace\ncollections: []\n",
        )
        .expect("edit workspace manifest");
        fs::write(
            workspace_root.join("environments/dev.yml"),
            "name: dev\nvariables: []\n",
        )
        .expect("edit environment");
        write(
            &collection_root,
            "requests/list.yml",
            "info:\n  name: List\n  type: http\nhttp:\n  method: GET\n  url: https://example.test\n",
        );

        let change = receiver
            .recv_timeout(Duration::from_secs(5))
            .expect("workspace and collection watcher callback");
        assert!(change.workspace_changed);
        assert_eq!(change.collection_roots, vec![collection_root]);
    }
}

use crate::error::Result;
use notify::event::{AccessKind, AccessMode, EventKind, ModifyKind};
use notify::{RecommendedWatcher, RecursiveMode, Watcher};
use std::path::Path;
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

/// 播放和扫库只会打开、读取文件；这些事件不能触发重新扫描，否则会自己把自己扫起来。
pub fn library_changed(kind: &EventKind) -> bool {
    matches!(
        kind,
        EventKind::Create(_)
            | EventKind::Remove(_)
            | EventKind::Modify(
                ModifyKind::Data(_) | ModifyKind::Name(_) | ModifyKind::Any | ModifyKind::Other,
            )
            | EventKind::Access(AccessKind::Close(AccessMode::Write))
            | EventKind::Any
            | EventKind::Other
    )
}

pub struct FolderWatch {
    _watcher: RecommendedWatcher,
    rx: Receiver<()>,
}

impl FolderWatch {
    pub fn start(paths: &[impl AsRef<Path>]) -> Result<Self> {
        let (tx, rx) = mpsc::channel();
        let mut watcher =
            notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
                if let Ok(event) = res {
                    if library_changed(&event.kind) {
                        let _ = tx.send(());
                    }
                }
            })?;
        for path in paths {
            if path.as_ref().exists() {
                watcher.watch(path.as_ref(), RecursiveMode::Recursive)?;
            }
        }
        Ok(Self {
            _watcher: watcher,
            rx,
        })
    }

    pub fn wait_debounced(&self, timeout: Duration) -> bool {
        if self.rx.recv_timeout(timeout).is_err() {
            return false;
        }
        while self.rx.recv_timeout(Duration::from_millis(400)).is_ok() {}
        true
    }
}

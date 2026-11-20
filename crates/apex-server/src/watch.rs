//! Watching the files behind buffers (§9). Parent directories are watched,
//! not files: editors and `git checkout` replace files by rename, which
//! breaks per-file watches. Events name paths; the server decides what
//! they mean by hashing.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, Mutex};

use notify::{RecommendedWatcher, RecursiveMode, Watcher};

/// The watches a server keeps. What touches the disk -- whether a
/// directory is there, its canonical name, adding the watch -- is done on
/// a thread of its own: on a mount that has stopped answering, any of
/// those can block for as long as it stays gone, and the daemon handles
/// every session's events on one thread (issue 31).
pub struct Watches {
    /// What was last asked for: the same ask again is not sent on (a sync
    /// runs after every message the daemon handles).
    asked: BTreeSet<PathBuf>,
    /// To the watching thread: the directories wanted now.
    tx: Sender<BTreeSet<PathBuf>>,
    /// Canonical directory → the directory as buffers name it, as the
    /// watching thread last found it. FSEvents reports `/private/var/...`
    /// for a file opened as `/var/...`.
    canonical: Arc<Mutex<HashMap<PathBuf, PathBuf>>>,
    /// What we last wrote to each path, so our own `Put` is not a change.
    pub written: HashMap<PathBuf, String>,
}

impl Watches {
    /// `on_change` is called from the watcher's thread with each changed
    /// path.
    pub fn new(on_change: impl Fn(PathBuf) + Send + 'static) -> Watches {
        let watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
            if let Ok(ev) = res {
                // reads are not changes: on Linux every open of a watched
                // file is an event, our own reads included, and forwarding
                // those fed a loop that read the file again
                if !is_change(&ev.kind) {
                    return;
                }
                for p in ev.paths {
                    on_change(p);
                }
            }
        })
        .ok();
        let (tx, rx) = channel::<BTreeSet<PathBuf>>();
        let canonical = Arc::new(Mutex::new(HashMap::new()));
        {
            let canonical = canonical.clone();
            std::thread::Builder::new()
                .name("watch".into())
                .spawn(move || {
                    let mut watching = Watching { watcher, dirs: BTreeSet::new() };
                    // until the server goes; only the latest ask counts
                    while let Ok(mut asked) = rx.recv() {
                        while let Ok(a) = rx.try_recv() {
                            asked = a;
                        }
                        let found = watching.sync(&asked);
                        *canonical.lock().unwrap() = found;
                    }
                })
                .expect("a thread to watch on");
        }
        Watches { asked: BTreeSet::new(), tx, canonical, written: HashMap::new() }
    }

    /// Watch exactly the parent directories of `files`, and `dirs`
    /// themselves (directory windows list their entries).
    pub fn sync<'a>(&mut self, files: impl Iterator<Item = &'a Path>, dirs: impl Iterator<Item = &'a Path>) {
        let asked: BTreeSet<PathBuf> = files.filter_map(|f| f.parent().map(Path::to_path_buf)).chain(dirs.map(Path::to_path_buf)).collect();
        if asked == self.asked {
            return;
        }
        self.asked = asked.clone();
        let _ = self.tx.send(asked);
    }

    /// The next `sync` checks again which directories asked for are
    /// there to watch (one made since is watched then).
    pub fn recheck(&mut self) {
        self.asked.clear();
    }

    /// The path of an event, as the buffers name it.
    pub fn as_named(&self, p: &Path) -> PathBuf {
        if let (Some(parent), Some(file)) = (p.parent(), p.file_name()) {
            if let Some(d) = self.canonical.lock().unwrap().get(parent) {
                return d.join(file);
            }
        }
        p.to_path_buf()
    }
}

/// An event that may have changed a file's contents or existence: a
/// write, a creation, a removal, a rename; not an open or a read.
pub fn is_change(kind: &notify::EventKind) -> bool {
    use notify::EventKind::*;
    match kind {
        Access(_) | Other => false,
        Any | Create(_) | Modify(_) | Remove(_) => true,
    }
}

/// The watching thread's side: the watcher, and what it watches.
struct Watching {
    watcher: Option<RecommendedWatcher>,
    dirs: BTreeSet<PathBuf>,
}

impl Watching {
    /// Watch exactly those of `asked` that are directories now; returns
    /// their canonical names (canonical → as asked).
    fn sync(&mut self, asked: &BTreeSet<PathBuf>) -> HashMap<PathBuf, PathBuf> {
        let want: BTreeSet<PathBuf> = asked.iter().filter(|d| d.is_dir()).cloned().collect();
        if let Some(w) = self.watcher.as_mut() {
            for d in self.dirs.difference(&want) {
                let _ = w.unwatch(d);
            }
            for d in want.difference(&self.dirs) {
                let _ = w.watch(d, RecursiveMode::NonRecursive);
            }
        }
        let canonical = want.iter().filter_map(|d| std::fs::canonicalize(d).ok().map(|c| (c, d.clone()))).collect();
        self.dirs = want;
        canonical
    }
}

#[cfg(test)]
mod tests {
    use super::is_change;
    use notify::event::{AccessKind, AccessMode, CreateKind, ModifyKind, RemoveKind};
    use notify::EventKind;

    #[test]
    fn reads_are_not_changes() {
        assert!(!is_change(&EventKind::Access(AccessKind::Open(AccessMode::Read))));
        assert!(!is_change(&EventKind::Access(AccessKind::Close(AccessMode::Read))));
        assert!(!is_change(&EventKind::Other));
        assert!(is_change(&EventKind::Modify(ModifyKind::Any)));
        assert!(is_change(&EventKind::Create(CreateKind::File)));
        assert!(is_change(&EventKind::Remove(RemoveKind::File)));
        assert!(is_change(&EventKind::Any));
    }
}

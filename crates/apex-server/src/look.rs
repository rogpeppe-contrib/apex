//! Looking at files and directories off the daemon's event loop.
//!
//! The daemon handles every event on one thread, so a `stat` that never
//! returns (a hard NFS mount whose server has gone away) stops every
//! session and every client (issue 31). The looks the server makes on its
//! own -- the rescan every `RESCAN`, and what a watcher event asks for --
//! are made on a thread of their own instead, and what they find comes
//! back as a `ServerEvent::Looked`. A path with a look still out is not
//! looked at again until that one answers, so a dead mount ties up one
//! thread per path, not one per rescan.

use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// What a file's metadata said: when it was changed, and how long it
/// was; none when it could not be looked at.
pub type Stamp = Option<(Option<SystemTime>, u64)>;

/// A thing to look at.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Look {
    /// A file: its stamp, and its text when `Read` asks for it.
    File(PathBuf),
    /// A directory window's directory: its listing.
    Dir(PathBuf),
}

/// Whether a look at a file reads its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Read {
    /// Only the stamp: a file seen for the first time, or one no window
    /// shows (a subscription wants to know only that it changed).
    Never,
    /// When the stamp differs from this one, last seen.
    IfChanged(Stamp),
    /// Whatever the stamp says: a watcher said it changed.
    Always,
}

impl Read {
    /// The stronger of two asks for the same file.
    pub fn max(self, other: Read) -> Read {
        match (self, other) {
            (Read::Always, _) | (_, Read::Always) => Read::Always,
            (Read::IfChanged(s), _) | (_, Read::IfChanged(s)) => Read::IfChanged(s),
            _ => Read::Never,
        }
    }
}

/// What a look found.
#[derive(Debug)]
pub struct Looked {
    pub look: Look,
    /// A file's stamp (none for a directory).
    pub stamp: Stamp,
    /// A file's text, when it was read, or a directory's listing; none
    /// when it was not asked for or could not be had.
    pub text: Option<String>,
}

/// Look on a thread of its own, and hand what was found to `done`.
pub fn spawn(look: Look, read: Read, done: impl FnOnce(Looked) + Send + 'static) {
    std::thread::Builder::new()
        .name("look".into())
        .spawn(move || done(look_now(look, read)))
        .expect("a thread to look on");
}

/// Look now, on this thread: what `spawn` does off it.
pub fn look_now(look: Look, read: Read) -> Looked {
    match look {
        Look::File(p) => {
            let stamp = stamp(&p);
            let want = match &read {
                Read::Never => false,
                Read::Always => true,
                Read::IfChanged(was) => *was != stamp,
            };
            let text = want.then(|| std::fs::read(&p).ok()).flatten().map(|b| String::from_utf8_lossy(&b).into_owned());
            Looked { look: Look::File(p), stamp, text }
        }
        Look::Dir(p) => {
            let text = crate::read_path(&p).ok().map(|(_, listing)| listing);
            Looked { look: Look::Dir(p), stamp: None, text }
        }
    }
}

pub fn stamp(p: &Path) -> Stamp {
    std::fs::metadata(p).ok().map(|m| (m.modified().ok(), m.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_is_read_only_when_asked_or_changed() {
        let dir = std::env::temp_dir().join(format!("apex-look-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let f = dir.join("a.txt");
        std::fs::write(&f, "one\n").unwrap();
        let now = stamp(&f);
        assert!(now.is_some());
        let look = |read| look_now(Look::File(f.clone()), read);
        assert_eq!(look(Read::Never).text, None);
        assert_eq!(look(Read::IfChanged(now)).text, None);
        assert_eq!(look(Read::IfChanged(None)).text.as_deref(), Some("one\n"));
        assert_eq!(look(Read::Always).text.as_deref(), Some("one\n"));
        let l = look_now(Look::Dir(dir.clone()), Read::Never);
        assert_eq!(l.text.as_deref(), Some("a.txt\n"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_stronger_read_wins() {
        assert_eq!(Read::Never.max(Read::Always), Read::Always);
        assert_eq!(Read::IfChanged(None).max(Read::Never), Read::IfChanged(None));
        assert_eq!(Read::Never.max(Read::Never), Read::Never);
    }
}

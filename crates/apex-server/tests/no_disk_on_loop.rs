//! The daemon handles every session's events on one thread, so nothing on
//! that thread may wait on the disk: on a mount that has stopped
//! answering, a `stat` blocks until it comes back, and every session and
//! client with it (issues 31, 34). Disk work goes off the loop instead:
//! `look`, `Server::disk`, `Daemon::disk`.
//!
//! This test keeps it that way. It finds every call that touches the disk
//! in the server's and the daemon's source and fails on one in a function
//! not listed below. A new one either goes off the loop, or, if it truly
//! can't block the loop (startup, a thread of its own), is listed here
//! with why.

const CALLS: &[&str] = &["std::fs::", ".exists()", ".is_dir()", ".is_file()", ".metadata()", "canonicalize(", "read_dir(", "OpenOptions::new"];

/// (file, function, why it may touch the disk)
const ALLOWED: &[(&str, &str, &str)] = &[
    // lib.rs: free functions run only off the loop
    ("lib.rs", "read_path", "run by looks and disk jobs; Server::read_path is for the in-process client and tests"),
    ("lib.rs", "candidates", "the daemon runs it in a disk job"),
    ("lib.rs", "read_dump", "Load's disk job"),
    ("lib.rs", "path_kind", "plumbing's disk job (or in-process, without off_loop)"),
    // lib.rs: in a closure that runs on a thread
    ("lib.rs", "read", "the Edit interpreter's files, on run_edit's thread"),
    ("lib.rs", "write", "the Edit interpreter's files, on run_edit's thread"),
    ("lib.rs", "spawn_shell_as", "the directory fallback, in the shell's thread"),
    ("lib.rs", "perform", "New's and Dump's disk jobs"),
    ("lib.rs", "put", "Put's write, in its disk job"),
    ("lib.rs", "pump", "OSC 7's directory check, in a disk job"),
    ("lib.rs", "spawn_pending", "a terminal's directory check, in a disk job"),
    // lib.rs: on the loop, but not on a request's path
    ("lib.rs", "cd", "a session's making, and the in-process client; the daemon's `apex cd` looks off the loop (cd_to)"),
    ("lib.rs", "restored_term", "a session restored from a dump (daemon start, Load)"),
    ("lib.rs", "run_profile", "a new session's setup, once"),
    ("lib.rs", "self_exe", "the apex binary: local"),
    ("lib.rs", "apex_command", "the apex binary: local"),
    ("lib.rs", "command_shell", "the rc binary: local"),
    // daemon.rs: start and stop, on the socket's own directory
    ("daemon.rs", "spawn_server", "starting a daemon"),
    ("daemon.rs", "bind", "the socket, at start"),
    ("daemon.rs", "take", "the socket's lock, at start"),
    ("daemon.rs", "release", "the socket and its lock, at exit"),
    ("daemon.rs", "daemon_log", "the daemon's log, at start"),
    ("daemon.rs", "put_apex_on_path", "at start"),
    ("daemon.rs", "link_beside", "links beside the apex binary, at start"),
    // daemon.rs: in Daemon::disk jobs
    ("daemon.rs", "io_request", "the I/O plane's GETs, in disk jobs"),
    ("daemon.rs", "io", "a PUT stream's write, in a disk job"),
    ("daemon.rs", "watch_read", "a watched file's read, in a disk job"),
    ("daemon.rs", "in_session", "`apex cd`'s check, in a disk job"),
];

#[test]
fn nothing_on_the_daemons_event_loop_touches_the_disk() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut bad = Vec::new();
    for file in ["lib.rs", "daemon.rs"] {
        let text = std::fs::read_to_string(src.join(file)).unwrap();
        let mut func = String::new();
        for (n, line) in text.lines().enumerate() {
            let code = line.trim_start();
            if code.starts_with("//") {
                continue;
            }
            if let Some(name) = fn_name(code) {
                func = name;
            }
            if CALLS.iter().any(|c| code.contains(c) && is_call(code, c)) && !ALLOWED.iter().any(|(f, name, _)| *f == file && *name == func) {
                bad.push(format!("{file}:{}: in {func}: {}", n + 1, code));
            }
        }
    }
    assert!(bad.is_empty(), "disk work on the event loop (move it off, or list it in ALLOWED with why):\n{}", bad.join("\n"));
}

/// The function a line starts, if it does.
fn fn_name(code: &str) -> Option<String> {
    let at = code.find("fn ")?;
    // `fn` as a word: at the start, or after a space (pub fn, pub(crate) fn)
    if at > 0 && !code[..at].ends_with(' ') {
        return None;
    }
    let rest = &code[at + 3..];
    let name: String = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
    (!name.is_empty() && rest[name.len()..].starts_with(['(', '<'])).then_some(name)
}

/// Whether `call` in `code` is a call, not a type (`std::fs::File` in a
/// struct): `std::fs::` must be followed by a function's name.
fn is_call(code: &str, call: &str) -> bool {
    if call != "std::fs::" {
        return true;
    }
    code.match_indices(call).any(|(i, _)| code[i + call.len()..].starts_with(|c: char| c.is_ascii_lowercase()))
}

# A filesystem that stops answering (a dead NFS mount) freezes the whole daemon

**Type:** bug
**Area:** daemon main loop, server file watching (`Server::rescan`, `Watches::sync`)

## Summary

An NFS mount became unreachable while windows in a session had files or
directories open on it. The daemon stopped answering for about 45 s, for
every session and every client. UIs' heartbeats timed out, and an attach
over the local socket took 47 s to complete. Once the mount came back, the
daemon carried on as if nothing had happened, which left issue 30 behind it.

A file on a dead mount should make that window stale or unavailable. It
should not stop the daemon.

## Why

The daemon does all its work on one thread: `Daemon::run_keeping`
(`crates/apex-server/src/daemon.rs:280`) takes each `Event` off one channel
and handles it to completion. Some of that work touches the filesystem, and
a `stat` on a hard NFS mount whose server is unreachable blocks in the kernel
until the server comes back. Nothing else gets handled meanwhile: no accepts,
no client messages, no heartbeat replies.

It happens every 2 s, with or without any user action:

- `Server::new` (`crates/apex-server/src/lib.rs:300`) starts a thread that
  sends `ServerEvent::Rescan` every `RESCAN` (2 s). `Daemon::pump`
  (`daemon.rs:438`) forwards it to the main loop as `Event::Server`, which
  calls `Server::pump` inline (`daemon.rs:329`).
- `Server::rescan` (`lib.rs:1010`):
  - calls `read_path` (`metadata` and `read_dir`) on every directory window;
  - calls `std::fs::metadata` on every open file and subscribed path, and
    `std::fs::read`s each one whose time or length moved (`path_changed`);
  - calls `watches.recheck()`, which clears `asked`, so the next
    `sync_watches` (run from `Daemon::after` after each event) checks
    `is_dir()` and `canonicalize()` on the parent directory of every open
    file again, and `inotify_add_watch`es them (`watch.rs:53`–`62`).
- Watcher events go through the same loop: `ServerEvent::File` calls
  `file_changed`, which `read`s the file and re-lists its directory.

User actions handled inline block in the same way if they touch the dead
mount: Get/Put (`read_path`, `fs::write`), Edit's `r`/`w`/`e`, `Load`/`Dump`,
completion's `read_dir` (`lib.rs:1608`), and the existence checks done for
plumbing and goto (`lib.rs:1728`, `1876`–`1968`). Those are less serious,
since the user just asked for something on that filesystem, but they still
freeze every other session too.

## Steps to reproduce

Any filesystem that blocks on `stat` will do. Without NFS:

1. Make a FUSE filesystem whose `getattr` sleeps, or an NFS export you can
   firewall off, and open a file on it in a session.
2. After at most 2 s, every client of the daemon stops getting answers:
   `apex ls` hangs, typing in another session's windows does nothing, and
   the UIs report the link as lost.

## Expected behaviour

The daemon keeps answering. A window whose file can't be looked at keeps
what it has (later it could say why). A Get on a dead file fails or waits
on its own, without holding up anything else.

## Where to look

- Take filesystem looks off the main loop. The periodic rescan, and watcher
  events, can `stat` and read on a worker thread and post what they found
  back as an event, which the main loop turns into proposals as it does
  now (`content_changed` needs only the text). While a path's last look is
  still out, it isn't asked again, so one dead mount ties up one look, not
  a growing pile of threads.
- `Watches::sync`'s `is_dir`/`canonicalize`/`watch` calls want the same
  treatment, or at least not to be redone every 2 s for directories already
  watched.

## Notes

- Seen 2026-11-20 on the local daemon (up 9½ days at the time). gdb taken
  after it recovered showed every thread idle, so there was no deadlock.
  The user worked out the cause: an NFS mount that had gone away.

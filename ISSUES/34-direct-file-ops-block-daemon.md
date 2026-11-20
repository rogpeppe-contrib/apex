# Asking for a file on a mount that doesn't answer freezes the whole daemon, not just that request

**Type:** bug
**Area:** daemon main loop; server file operations (`open_file`, `get`, `put`, I/O plane)

## Summary

Issue 31 moved the server's own looks at the disk (rescan, watcher
events, watch setup) off the daemon's event loop. What a user or a tool
asks for directly still runs on that loop. When it touches a file that
doesn't answer, everything stops until it does: every session, every
client, `apex ls`, heartbeats. The request itself may have to wait, but
nothing else should.

## Verified

In an isolated Xephyr (the `run-ui` skill), on a build with issue 31's fix
(168bf1c). A FIFO with no writer stands in for a file on a dead mount:
`stat` returns, but reading blocks.

| What was asked for | `apex ls` from another client meanwhile | Once the FIFO was written |
|---|---|---|
| `apex B $W/home/fifo1` (open a window on it) | no answer within 4 s, 3 times | answered in ~12 ms |
| Get (Ctrl+R) in a window whose file was replaced by a FIFO | no answer within 4 s, 3 times | answered in ~10 ms |

Put (Ctrl+S) to a FIFO is unconfirmed: the daemon kept answering, but the
run didn't show whether the Put happened. The code writes on the loop all
the same (`fs::write` in `Server::put`).

## Where it happens

All of these run inline on `Daemon::run_keeping`'s thread:

- Opening a file: `Server::open_file` → `read_path` (`metadata`, `read` or
  `read_dir`), from plumbing, `B`, B3 on a name, goto.
- `Get`: `Server::get` → `read_path`.
- `Put`: `Server::put` → `fs::write`.
- `Load` / `Dump`: `fs::read` / `fs::write`, and `path.exists()`.
- Completion candidates: `read_dir` (`lib.rs:1667`).
- Plumbing and goto's existence checks: `is_file`, `is_dir`, `exists`
  (`lib.rs:1787`, `1935`–`2027`), and `is_dir` checks on window names
  (`lib.rs:390`, `909`) and a terminal's directory (`lib.rs:503`).
- The I/O plane: an `apexfile://` GET (`daemon.rs:1250`, `1264`) and PUT
  (`fs::write`, `daemon.rs:1207`).
- A subscribed file's new contents (`Daemon::file_changed`,
  `daemon.rs:1501`, `fs::read`). This one runs without anyone asking: a
  watcher event for a subscribed path triggers it. Issue 31 missed it.

Edit programs already run on a thread of their own (`run_edit`), and so do
shell commands.

## Expected behaviour

A request that touches the disk waits on its own. Other requests, other
sessions and other clients carry on. The request's answer arrives when the
disk answers, and the window or tool that asked can say it's waiting.

## Where to look

The same shape as issue 31's `look`: do the disk work on a thread, and
finish the request in an event when it comes back. Requests that make
proposals (open, Get, Put) need their context carried across: the window,
the version seen, the column. For Put, the stale and version checks
should be made when the write's result comes back, not only before it.
The I/O plane's GET/PUT already reply asynchronously (frames on a
stream), so they mostly need the read or write moved onto a thread.

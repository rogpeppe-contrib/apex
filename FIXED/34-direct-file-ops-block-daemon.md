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

## Progress

### Done: execs and the daemon's opens

`Server::disk(path, job)` runs a request's disk work on a thread of its
own, after any job still out on the same path, so one Put is never
overtaken by the next. What a job leaves is a closure (`Finish`) sent back
on a channel the server owns. `take_done` runs it on the event loop, in
`pump` (woken by `ServerEvent::Disk`) and in `poll_execs`.

- Get, Put, Putall, `New name`, Load and Dump do their view-dependent
  checks on the loop (stale warning, names, trimming), then hand the read
  or write to `exec_disk` and return `Ok(None)`. The status follows when
  the last job is back; Putall has one per file, gathered (`Gather`). Put
  notes the written hash before writing, and bumps `writes` again when
  done, for issue 31's guard. Its `Clean`/`PutTrimmed` carries the version
  Put saw, so typing meanwhile leaves the buffer dirty.
- The daemon's `OpenFile`, `EditOver` and a goto's window use
  `Server::open_file_later`. A goto lands once its window is open
  (`land_later`, then the daemon calls `take_lands` after applying the
  proposals).

Tests: `a_get_that_blocks_holds_up_only_itself` (tests/server.rs: Get on
a FIFO returns from `poll_execs` at once, another window's exec goes ahead,
the text comes once it's written), `puts_of_one_file_land_in_order`, and
`an_open_that_blocks_leaves_the_daemon_answering` (tests/socket.rs: an
`OpenFile` of a FIFO, and another client's `ListSessions` is answered
meanwhile). The test helper `poll` now waits for disk work to come back.

In the harness, on this build, the two cases above both keep `apex ls`
answering (about 20 ms each time), and the FIFO's window opens once it's
written.

### Done: the I/O plane

`Daemon::disk(work)` runs disk work on a thread and sends the rest back as
`Event::Then`, a closure run on the event loop. An `apexfile://` GET (plain
or with `Watch`) and PUT use it, and so does `Daemon::file_changed`, which
sends a subscribed file's new contents. Reads of one watched file queue
behind each other (`watch_reads`), so every version goes out, in order.
(A first try dropped a read whose stream had moved on to a later version.
apex-cli's `a_watched_file_streams_its_changes_until_unwatched` caught
that: one write is several watcher events, and the first version with the
new text never went out.) Test: `a_plane_read_that_blocks_leaves_the_daemon_answering`
(tests/socket.rs).

`a_tool_takes_a_word_apex_knows_and_can_hand_it_back` (apex-tool) relied
on the watcher's reload finishing before its next edit. Since issue 31 the
reload is a look off the loop, and typing before it lands makes the buffer
stale, so Put refuses once (acme's behaviour when the disk changed since
the last read). The test now waits for the reload, as it means to.

### Done: completion and plumbing

Completion's listing (`ClientMsg::Candidates`) is made with
`Daemon::disk`; `candidates` is a free function the Server method calls.

A plumb walk's checks of the disk (the expansion's "is there a file of
this name", a rule's `isfile`/`isdir`, an Edit action's target, B's
target) go through a per-walk cache (`Plumb::known`). With
`Server::off_loop`, which the daemon sets on every session, an unknown
path is noted instead of stat'ed. The walk then returns `PlumbStep::Wait`,
the paths are stat'ed in a disk job, and the walk goes on from where it
stopped: the expansion is done again, or the rule it stopped at is put
back at the front of `remaining`. The step that follows comes from
`take_plumb_steps`. The daemon remembers who asked for a waiting walk
(`plumb_askers`) and drives it on (`drive_resumed`). Without `off_loop`
(the in-process client, tests) the checks are made then and there, as
before. Test: `a_plumb_walk_off_the_loop_waits_for_the_disk`. The daemon's
B3 tests in tests/socket.rs now go through Wait.

### Done: the rest, and a guard

- `dir_of` goes by the window's name alone: a name ending in `/` (or a
  `Dir` window) is the directory, anything else its parent, if absolute.
  It used to ask the disk (`is_dir`) on nearly every exec and plumb. A
  command whose directory isn't there (a new file's) still runs in the
  session's directory: `spawn_shell_as` looks, on the shell's thread.
- OSC 7: the reported directory becomes the terminal's working directory
  once a disk job has found it to be one.
- A new terminal's shell starts once a disk job has found its directory
  answering, since spawning waits on the child's `chdir`. What's typed
  meanwhile (keys, Send, paste) is held and given to the shell when it
  starts. (`persist.rs`'s `a_session_outlives_its_daemon` types at once
  into a new terminal, and caught the first try, which dropped it.)
- `apex cd` (`ClientMsg::Cd`) checks the directory in a `Daemon::disk`
  job, then `Server::cd_to`.
- `tests/no_disk_on_loop.rs` fails on any call that touches the disk in
  `lib.rs` or `daemon.rs` outside the functions it lists, each listed
  with why. Putting a `p.is_dir()` into `dir_of` makes it fail, naming the
  line.

Left on the loop, listed in the guard with why: a session's making
(`cd` at creation, `run_profile`'s check of `~/.apex/profile`,
`restored_term`'s directory when a dump is restored), the daemon's own
start and exit (socket, lock, log), and finding the local apex and rc
binaries. If `~/.apex` is itself on the dead mount, making a session would
still block.

End to end on the final build (the `run-ui` harness): `apex B` on a FIFO
and Get on a window whose file became a FIFO both keep `apex ls`
answering (~10 ms), the windows get their text once the FIFOs are
written, and a new terminal starts and takes what's typed into it.

## Fix

See Progress above. The commit is the one containing this section.

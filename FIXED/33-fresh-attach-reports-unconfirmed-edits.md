# A freshly attached window says it has unconfirmed edits ("a window, , the layout") when nothing has been typed

**Type:** bug
**Area:** link ack accounting (`Link::connect`, `Acme::unconfirmed`)

## Summary

Straight after an attach, before anything is typed, `Acme::unconfirmed()`
reports every shard the window leads as having entries the daemon hasn't
acknowledged. `unconfirmed_said()` says "a window, , the layout". This arms
the "Attaching again drops edits…" question on every Reconnect (issue 32),
would show "edits in … have not reached it" on a stalled or offline banner
when there are none, and counts in the standing card.

## Why

`Link::connect` (`crates/apex-server/src/remote.rs`, around line 260) starts
`sent` at the snapshot's last sequence number for every shard, since those
entries came from the daemon, but starts `acked` empty:

```rust
let mut sent = HashMap::new();
for shard in log.shards() {
    sent.insert(shard, log.last_seq(shard));
}
Ok((Link { ..., sent, acked: HashMap::new(), ... }))
```

`Acme::unconfirmed` (`crates/apex-client/src/standing.rs:125`) counts
`log.last_seq(shard) - link.acked[shard]` (0 when absent) for each shard this
window leads. Until the daemon acks a later append on that shard, which only
happens after something is typed there, the whole snapshot looks
unconfirmed.

The empty name in the middle is a separate small slip. For a
`Shard::Window`, the name is `window_path(w).rsplit('/').next()`, which is
`""` for a directory window (its path ends in `/`, e.g. `…/home/`). The
`Shard::Buffer` branch filters out empty names and falls back to "a
window"; the `Shard::Window` branch doesn't.

## Steps to reproduce

With the `run-ui` skill: `$U start`, then add a temporary
`log_line(&format!("{:?}", self.unconfirmed()))` in `ask_reconnect` and
press Ctrl+Shift+R. It lists the layout, the directory window (with an
empty name) and a buffer, on a session no one has touched.

## Expected behaviour

What an attach received from the daemon is confirmed by definition:
`unconfirmed()` is empty after an attach, until something is typed and
until it's acknowledged.

## Where to look

- `Link::connect`: start `acked` as a copy of `sent`. Check
  `compact_mirror`, which takes the minimum of `sent` and `acked`. It would
  then be free to compact snapshot entries, which looks right, but confirm.
- `Acme::unconfirmed`: give the `Shard::Window` branch the same
  empty-name fallback as the `Shard::Buffer` branch, and perhaps use the
  directory's own name for a path ending in `/`.

## Fix

`Link::connect` starts `acked` as a copy of `sent`, i.e. at the snapshot's
last sequence number for every shard: what an attach brings is the
daemon's already. `compact_mirror` takes the minimum of what's applied,
sent and acked for a shard this client leads, so it may now drop snapshot
entries on the first ack, which is what a mirror is for (it holds only what
is outstanding). `Acme::unconfirmed` names a window by the last part of
its path with any trailing `/` taken off, and falls back to "a window" if
that's empty, as the buffer branch did. A directory window is now "home",
not "".

Tests: `an_attach_has_nothing_unacknowledged` (tests/socket.rs) checks
that a second UI attaching to a session with a window in it has `acked ==
last_seq` for every shard. It fails without the fix (`Buffer(1)`: 0 vs 2).
`sessions_are_listed_and_made` waited for `acked(Layout) >= 1`, which the
snapshot now satisfies on its own; it now waits for the new window's own
sequence number.

In the `run-ui` harness, on a fresh session, one Ctrl+Shift+R now
reconnects at once ("connecting…", "attached, shown"). The old build did
nothing.

# A Reconnect over a slow link can leave the window saying "attaching to local…" for good

**Type:** bug
**Area:** client tabs and links (`Acme::reconnect`, `Pool::landed`)

## Summary

The daemon was blocked for about 45 s (see issue 31), and the window's link to
it stopped answering heartbeats. A Reconnect followed. The new link arrived,
but the pool threw it away, and the window went on showing "attaching to
local…" with nothing able to end it. The daemon was healthy by then:
`apex ls` answered at once, and its threads were all idle.

The state log (`~/.local/state/apex/log`) for the UI (pid 2133720) shows it:

```
10:34:06 tab 1 (local:///default#7a85…): connecting…
10:34:53 tab 1 (local:///default#7a85…): attached, parked
10:34:53 tab 1 (local:///default#7a85…): shown already; not parked
```

The link landed, nobody took it, and `Pool::park` closed it because a window
already shows the tab.

## How it happens

1. A window's link goes quiet for longer than `HEARTBEAT_TIMEOUT` (8 s), so
   `heartbeat` sets `connected = false`. The link itself is still open; its
   far end is just slow.
2. Reconnect runs `Acme::reconnect` (`crates/apex-client/src/app.rs:1652`).
   That calls `self.park()` to take the old link out and close it, but
   `Acme::park` (`app.rs:879`) returns `None` when `!self.connected`. So the
   old link stays in `self.backend`, still open, and goes on being polled.
   `reconnect` then sets `connected = false`, puts up the waiting page
   ("attaching to local…") and calls `Pool::start`.
3. The old link wakes up. `poll_remote` (`app.rs:2820`) sets
   `self.connected = alive`, and `heartbeat` sets it back to `true` once a
   pong comes. Neither one clears `waiting`, so the page stays up.
4. The new link lands in `Pool::landed` (`crates/apex-client/src/pool.rs:358`).
   `waiting_on` (`pool.rs:430`) looks for the window with `a.tab == id &&
   !a.connected`. The window now says `connected`, so none is found, and the
   link goes to `Pool::park` (`pool.rs:500`). That sees the tab in a window and
   closes the link: "shown already; not parked".

The window ends up on the old link with `waiting` still set. Its title says
"attaching" and its page says "attaching to local…".

## Expected behaviour

A Reconnect lets go of the link the window has, whatever state it's in, and
the window takes the link that comes back.

## Workaround

Reconnect again (⌘⇧R). The window is `connected` this time, so `park` takes
the old link out and closes it, and the new link is adopted.

## Where to look

- `Acme::reconnect`: close the old link even when it's not `connected`, i.e.
  take any `Backend::Remote` out of the window.
- `Pool::waiting_on`: a window is waiting for a link when `waiting` is set and
  it has no link, not just when it's not `connected`.
- `poll_remote` and `heartbeat` setting `connected` while the window is
  waiting is how the two disagree. Once `reconnect` drops the old link, they
  have no link to poll.

## Notes

- Found while looking into the daemon "hang" on 2026-11-20, which turned out
  to be issue 31 (an NFS mount that had gone away).

## Fix

The part of `Acme::park` that takes the link off the window is now a
separate `Acme::unhook`, which doesn't care whether the link is answering.
`park` still refuses a link that isn't `connected` (a switch or a close has
nothing worth keeping), then calls `unhook`. `reconnect` calls `unhook`
directly and closes what it returns, so the old link always goes and the
window is left on the blank stand-in. With no link, `poll_remote` and
`heartbeat` have nothing to mark connected, `connected` stays false until
the new link is adopted, and `waiting_on` finds the window when the link
lands.

Checked in an isolated Xephyr (the `run-ui` skill): `kill -STOP` the test
daemon for 12 s, Reconnect, wait 3 s, `kill -CONT`. Before the fix, the log
says "attached, parked" then "shown already; not parked" and the window stays
on "attaching to local…". After it, the log says "attached, shown" and the
window is back on the session.

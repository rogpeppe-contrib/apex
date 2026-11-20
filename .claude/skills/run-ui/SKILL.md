---
name: run-ui
description: Run apex-ui in a nested Xephyr X server, isolated from the user's own apex (private HOME, XDG_*, APEX_SOCKET), and drive it with keys, clicks and screenshots. Use to reproduce a UI bug or to confirm a client or daemon fix in the real app.
---

# Driving apex-ui in Xephyr

`ui.sh` (next to this file) starts a nested Xephyr on `:77` and runs
`apex-ui` in it. The UI gets a private `HOME`, `XDG_*`, `TMPDIR` and
`APEX_SOCKET`, all under `$W`, so it starts its own daemon and never touches
the user's daemon or windows. Binaries are copied into `$W/bin`, so a rebuild
during a run doesn't swap the daemon out from under the UI.

Run `ui.sh` with no arguments for the subcommands. In outline:

```
export W=<scratchpad>/u        # keep it short: APEX_SOCKET=$W/a.sock must stay under 108 bytes
U=.claude/skills/run-ui/ui.sh
$U start                       # cargo build, copy, Xephyr + apex-ui
$U shot NAME                   # -> $W/shots/NAME.png; Read it to look
$U key ctrl+shift+p            # xdotool key names
$U type 'some text'
$U click X Y [BUTTON]          # screen coordinates, as in the screenshot
$U log 20                      # the UI's state log (~/.local/state/apex/log), "saved" lines dropped
$U daemon                      # pid of the isolated daemon (checks its APEX_SOCKET)
$U run apex ls                 # any command, in the UI's environment
$U stop
```

- `APEX_BIN=DIR $U start` runs binaries from DIR instead, e.g. a build of the
  code before a fix, copied aside, to show the bug and then the fix.
  `APEX_NOBUILD=1` skips the build.
- Waits: foreground `sleep` is blocked, so use `timeout N tail -f /dev/null`.
- A hung daemon is easy to fake: `kill -STOP $($U daemon)`, then `kill -CONT`.
  Only ever signal the pid `$U daemon` prints, never the user's own daemon.
- A file on a dead mount is easy to fake too: a FIFO with no writer (`stat`
  returns, reading blocks until something writes to it).
- Rendering is llvmpipe (no DRI3 in Xephyr), so frames are slow but correct.
  The libEGL/vulkan warnings in `$W/ui.log` are expected.
- Linux key bindings use ctrl where macOS uses ⌘ (`secondary-*` in
  `crates/apex-client/src/shell.rs`). The app menu is the ≡ button at the
  top left (about 71,37 at 1200×800).

## Tips

- When a log line you expect doesn't appear, add a temporary
  `crate::shell::log_line(...)` and rebuild. It's quicker than guessing from
  screenshots. Remove it afterwards.

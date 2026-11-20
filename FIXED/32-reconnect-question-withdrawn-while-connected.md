# Reconnect on a live link with unconfirmed edits does nothing; its question is withdrawn before it's seen

**Type:** bug
**Area:** client standing (`ask_reconnect`, `link_tick`, `standing_banner`)

## Summary

On a window whose link is up and which has edits the daemon hasn't
acknowledged (or thinks it has; see issue 33, which makes this the usual
case), Reconnect (Ctrl+Shift+R / ⌘⇧R, or File ▸ Reconnect) does nothing.
No banner shows, and nothing is attached again. Pressing it again does
nothing either, unless the second press comes within about 100 ms of the
first.

## How it happens

1. `ask_reconnect` (`crates/apex-client/src/standing.rs:162`) sees
   unconfirmed edits, a link that isn't closed, and no question asked yet. It
   sets `confirm_drop` and returns. The banner (`standing_banner`, line ~357)
   would then say "Attaching again drops edits the daemon has not yet had…"
   with Reconnect anyway / Wait.
2. On the next 100 ms tick, `link_tick` (line ~263) clears it:
   ```rust
   // asked whether to drop edits that have since arrived: no question
   if self.confirm_drop && (self.connected || self.unconfirmed().is_empty()) {
       self.confirm_drop = false;
   ```
   `connected` only means the link is answering pings; it says nothing about
   whether the edits were acknowledged. So on a live link the question is
   withdrawn at once, usually before a frame shows it.
3. The next Reconnect finds `confirm_drop` false again and asks again.

When the link has stalled (`connected` false), the question stays up and a
second press goes through, which is why this only affects live links.

## Steps to reproduce

With the `run-ui` skill: `$U start`, then `$U key ctrl+shift+r` a few
times, a second or so apart. The UI log never says "connecting…", and
screenshots show no banner. A temporary log line in `ask_reconnect` shows
each press arming `confirm_drop=false → true` with `lost=Some("a window, ,
the layout")` on a session nobody has typed in (issue 33).

## Expected behaviour

The question stays up until it's answered, or until the edits it's about
are actually acknowledged (`unconfirmed()` empty). A live link with no
unconfirmed edits reconnects at once.

## Where to look

- `link_tick`: drop `self.connected ||` from the condition, so only
  `unconfirmed().is_empty()` withdraws the question.
- Fixing issue 33 removes the common trigger, but the real case (edits
  in flight on a slow but live link) still needs this.

## Fix

`link_tick` withdraws the "drop edits?" question only when `unconfirmed()`
is empty, i.e. when the edits it was about have been acknowledged. It no
longer withdraws it just because the link is `connected`, which only means
the link answers pings. With issue 33 fixed, a live link with nothing
unconfirmed reconnects on the first press, without asking.

Checked in the `run-ui` harness: `kill -STOP` the test daemon, Ctrl+N and
type "unsent" (so there's an edit the daemon hasn't had), then
Ctrl+Shift+R within the 8 s before the link counts as stalled. Two seconds
later the banner is still up: "Attaching again drops edits the daemon has
not yet had, in a window, home, the layout", with Reconnect anyway and Wait.
After `kill -CONT` the edits are acked and the question goes by itself,
with no reconnect. The old build showed no banner at all.

No unit test: this is the client's tick, which needs a live window. (There
is no harness for `Acme` outside a running app yet.)

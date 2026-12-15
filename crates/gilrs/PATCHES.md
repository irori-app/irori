# gilrs, patched

Copied unchanged from crates.io's `gilrs` 0.11.2 (dual Apache-2.0/MIT, used
here under MIT, `LICENSE-MIT`; its `Cargo.lock` and `CHANGELOG.md` left out)
and wired through `[patch.crates-io]` in the root `Cargo.toml`. It stays out of
the workspace, so Irori's fmt and clippy settings don't apply to it.

When gilrs moves to a new version, copy that version's crate here and apply the
patches below again, or drop this folder once upstream has the fix.

## Patches

### Sleep on `rx.recv()` when idle and exit cleanly on channel disconnect (`src/ff/server.rs`)

Upstream `ff::server::run` polled `rx.try_recv()` and ran `combine_and_play()`
every `TICK_DURATION` (50 ms, 20 Hz) forever, even when no force-feedback
effects were playing or no controllers were connected, and never exited when
the sender was dropped.

Now:

- When no effect is in `EffectState::Playing` and no final zero-magnitude tick
  is pending (`!needs_zero_tick`), the loop blocks on `rx.recv()` with zero
  idle wakeups and exits cleanly on `Err(RecvError)`.
- When the last playing effect stops (`Message::Stop` / `Message::HandleDropped`)
  or finishes naturally during `combine_and_play`, the server runs one final
  zero-magnitude `combine_and_play` tick (`needs_zero_tick`) so controller
  motors stop immediately before returning to `rx.recv()`.
- In the active 50 ms loop, `TryRecvError::Disconnected` exits the thread
  cleanly instead of looping forever.
- `server::init` logs a thread-spawn failure instead of panicking under
  `panic = "abort"`.

### Lazy force-feedback server thread (`src/ff/server.rs`, `src/gamepad.rs`, `src/ff/mod.rs`)

Upstream `server::init(true)` spawned the force-feedback worker thread eagerly
inside `GilrsBuilder::build()` and opened FF write descriptors for every
connected controller even when the application never created a rumble effect.

Now:

- `server::init` returns a `LazyServer` holding `(ff_tx, msg_rx)` without
  spawning a thread.
- `GamepadData::new` only opens `gamepad.ff_device()` once the FF server has
  started.
- `EffectBuilder::finish` calls `Gilrs::ensure_ff_server()`, which opens FF
  devices for all currently-connected FF-capable controllers, replays any
  queued pre-start messages (such as `SetListenerPosition`) after `Message::Open`,
  and spawns the `"gilrs-ff"` worker thread on first rumble use.

### Cross-thread `Waker` re-export (`src/gamepad.rs`, `src/lib.rs`)

- Exposed `Gilrs::waker(&self) -> Waker` (re-exporting `gilrs_core::Waker`) so
  callers can interrupt `next_event_blocking` on Linux without idle polling.

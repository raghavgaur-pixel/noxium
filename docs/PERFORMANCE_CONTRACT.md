# Performance Contract

These are engineering targets, not measured claims. Every release candidate must publish measurements and test conditions.

## Design targets

- No continuous high-frequency polling when idle.
- No work tied to display refresh unless a visible animation is actively running.
- Stop all companion blink, gaze, and mood timers while the main window is hidden or starts directly in the tray.
- Pause or reduce nonessential animations when a full-screen game is foreground.
- Bounded memory for caches, IPC queues, and conversation history.
- Cancel network and file work when the owning surface closes.
- Keep system integrations in separate tasks with explicit lifetimes.

## Measurement matrix

Record idle CPU, private working set, handle count, thread count, wakeups, and p50/p95 UI response latency. Measure with overlays disabled and enabled, on battery and AC, across single- and multi-monitor setups, and with representative games running.

## Gaming safety

Noxium must never inject into game processes, hook graphics APIs inside games, modify game binaries, tamper with anti-cheat, disable Defender/firewalls, or kill unrelated processes. Any OS preference changed by a gaming profile must be previewed, recorded, and restored conservatively.

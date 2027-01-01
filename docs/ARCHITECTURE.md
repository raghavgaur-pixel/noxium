# Architecture

## Runtime model

Noxium is a native Windows process with a small core library and explicit platform adapters. UI rendering, integrations, and system controls are separated so inactive modules can remain unloaded or asleep.

## Layers

- **Shell:** window lifecycle, tray, shortcuts, foreground-app awareness, and surface host.
- **Renderer:** Direct2D/DirectWrite/DirectComposition; the renderer must not own business logic.
- **Core:** versioned preferences, theme tokens, profile state, command routing, and capability policies.
- **Integrations:** Windows media sessions, audio sessions, notifications, and Discord-supported APIs.
- **Companion:** isolated provider client; Gemini Developer API is the first provider. Requests are asynchronous and cancellable, and run outside the Win32 UI thread. Each conversation owns a bounded local history.

## Background-work rules

- Prefer OS events and callbacks over polling.
- Any unavoidable polling must have a documented interval and stop when its surface is inactive.
- Bound queues and caches; avoid unbounded chat history or telemetry buffers.
- No per-frame work in the system-control layer.
- Keep game detection cheap and avoid scanning process memory.

## Gaming profile transaction

1. Snapshot only the exact settings Noxium intends to change.
2. Show the user the proposed changes.
3. Apply changes individually and record successful changes.
4. On exit, restore only when the current value still matches the value Noxium applied. Never overwrite a subsequent user or system change.
5. Keep OS notification suppression opt-in and never disable security controls.

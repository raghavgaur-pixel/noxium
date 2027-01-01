# Noxium

**Your desktop. Your flow. No wasted frames.**

Noxium is a Rust-first Windows desktop companion and control centre. It is being built around a native, low-overhead shell, gaming-aware controls, communication and productivity surfaces, and an opt-in Gemini companion.

> Early development. This repository is a foundation, not a finished application. Performance targets are design goals until measured on real hardware.

## Principles

- Native Windows application; no Electron runtime.
- Idle-first architecture: event-driven work, bounded polling, and opt-in background features.
- Gaming profiles are transparent, reversible, and conservative. No process injection, anti-cheat interference, or opaque optimizer tricks.
- Secrets never belong in source control or plaintext config. Gemini credentials use Windows Credential Manager.
- Integrations are permission-scoped and explain what data they access.

## Workspace

- `noxium-core`: versioned configuration, theme tokens, gaming profile model, and secret storage adapter.
- `noxium-shell`: native Win32 application shell with system-tray residency, a global show/hide shortcut, opt-in sign-in startup, and an early dark dashboard.
- `noxium-companion`: Noxy's friendly Gemini-powered companion client with stateless local conversation history and secure key validation.
- `docs/`: architecture, roadmap, performance contract, and privacy model.

## Build on Windows

Requires stable Rust, MSVC C++ build tools, and the Windows SDK.

```powershell
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p noxium-shell
```

## Roadmap

1. Native application shell, configuration, theme foundation, and safe gaming profile model.
2. Direct2D/DirectWrite/DirectComposition renderer, command palette, and desktop surfaces.
3. Windows media session and audio-session controls; Discord integration through supported APIs.
4. Productivity surfaces: quick notes, reminders, search, focus sessions, and app launching.
5. Noxy, a friendly conversational desktop companion with reactive eyes, a native chat surface, user-provided Gemini API key, and private local conversation context.
6. Gaming mode: reversible system preferences, per-game profiles, and transparent performance telemetry.

See [the product roadmap](docs/PRODUCT_ROADMAP.md), [performance contract](docs/PERFORMANCE_CONTRACT.md), [AI companion design](docs/AI_COMPANION.md), and [security model](docs/SECURITY_AND_PRIVACY.md).

## License

MIT. See [LICENSE](LICENSE).

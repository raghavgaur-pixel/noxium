# Noxium

**Your desktop. Your flow. No wasted frames.**

Noxium is a Rust-first Windows desktop companion and control centre focused on a beautiful native experience, low idle overhead, gaming-aware system controls, communications, productivity, and an opt-in Gemini companion.

> Early development. This repository is a foundation, not a finished application. Performance targets are design goals until measured on real hardware.

## Principles

- Native Windows application; no Electron runtime.
- Idle-first architecture: event-driven work, bounded polling, and opt-in background features.
- Gaming profiles must be transparent, reversible, and conservative. No process injection, anti-cheat interference, or opaque “optimizer” tricks.
- Secrets never belong in source control or plaintext config. Gemini credentials use Windows Credential Manager.
- Integrations are permission-scoped and explain what data they access.

## Workspace

- `noxium-core`: configuration, theme tokens, gaming profile model, and secret storage adapter.
- `noxium-shell`: Windows application shell.
- `docs/`: architecture, product roadmap, performance contract, and privacy model.

## Build

Requires the Rust toolchain pinned in `rust-toolchain.toml` and a Windows development environment with the MSVC C++ build tools and Windows SDK.

```powershell
cargo fmt --all -- --check
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo run -p noxium-shell
```

The shell is Windows-only. Core logic is designed to remain testable independently where possible.

## Product roadmap

1. Native application shell, configuration, theme foundation, and safe gaming profile model.
2. Custom visual layer (Direct2D/DirectWrite/DirectComposition), command palette, and desktop surfaces.
3. Windows media session and audio-session controls; Discord presence/status integration via supported APIs.
4. Productivity surfaces: quick notes, reminders, search, focus sessions, and app launching.
5. Gemini companion with user-provided API key, model selection, streaming, explicit context controls, and local secret storage.
6. Gaming mode: reversible power/display/notification preferences, per-game profiles, and transparent performance telemetry.

See `docs/PRODUCT_ROADMAP.md` and `docs/PERFORMANCE_CONTRACT.md`.

## License

MIT. See `LICENSE`.

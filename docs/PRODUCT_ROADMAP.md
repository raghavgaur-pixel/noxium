# Product Roadmap

## Phase 0 — Foundation

- [x] Rust workspace and crate boundaries
- [x] Versioned preferences with atomic save
- [x] Theme token foundation
- [x] Conservative reversible gaming profile model
- [x] Windows Credential Manager secret-store adapter
- [x] Async Gemini Developer API client using stateless Interactions API
- [x] Bounded client-managed conversation context
- [x] CI workflow
- [ ] Compile and test on Windows CI; fix SDK/API mismatches

## Phase 1 — Native experience

- [x] Window lifecycle, system tray, global show/hide hotkey, and opt-in sign-in startup
- [ ] Direct2D/DirectWrite/DirectComposition renderer
- [ ] Motion system, blur/material treatment, responsive layouts
- [ ] Quick command palette and app launcher
- [ ] Floating desktop surfaces with per-surface enable controls

## Phase 2 — Gaming intelligence

- [x] Event-driven foreground application detection via documented Windows APIs
- [x] User-managed per-game executable allow-list with add/remove controls
- [ ] Reversible power mode and notification preferences
- [x] Suspend Noxy animation timers while a saved game profile is foreground
- [ ] Transparent before/after telemetry; no unverified FPS promises

## Phase 3 — Social and productivity

- [ ] Windows media session controls and metadata
- [ ] Per-app audio session discovery and volume controls
- [ ] Discord presence and supported integration points
- [ ] Notes, reminders, focus timer, clipboard helpers, and search
- [ ] Permission prompts and clear integration status

## Phase 4 — AI companion

- [x] Noxy personality instruction and name
- [x] Native companion chat surface with local session context
- [x] Reactive gaze, blinking, and conversational eye states
- [x] Gemini API key onboarding and live key validation through the client
- [ ] Streaming response rendering and persistent local chat history
- [ ] Model selector and streaming responses
- [ ] Explicit context toggles (foreground app, selected text, user-provided files)
- [ ] Local conversation history controls and clear/delete actions
- [ ] Provider abstraction for future local and hosted models

## Phase 5 — Polish and release

- [ ] Installer, auto-updates, crash reporting opt-in
- [ ] Accessibility and keyboard-only workflows
- [ ] Multi-monitor, DPI, and high-refresh validation
- [ ] Idle CPU, memory, wake-up, and frame-time benchmark suite
- [ ] Signed release pipeline and threat model review

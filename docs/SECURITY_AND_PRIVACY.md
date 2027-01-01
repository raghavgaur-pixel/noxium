# Security and Privacy

- Gemini API keys are stored in Windows Credential Manager, never JSON, logs, crash dumps, or repository files.
- API requests use TLS, send keys only in the `x-goog-api-key` header, mark that header sensitive, disable redirects, and redact credentials from diagnostics.
- The Gemini Interactions API is called with `store: false` by default. Prior conversation steps remain in bounded application memory and are replayed for stateless turns; Noxium does not request server-side conversation storage.
- The companion client has request, response, prompt, system-instruction, and history size limits. It returns only visible model-output text to the UI; internal thought steps remain opaque and are retained only when needed for stateless continuity.
- Companion context is opt-in per category. No silent screenshot, microphone, keystroke, or clipboard collection.
- Discord integration uses supported public APIs and user authorization. Do not scrape private client storage or bypass platform access controls.
- Users can disable integrations independently and clear local companion history.
- System changes are auditable and reversible.
- Gaming mode must never inject into games, tamper with anti-cheat, disable security software, or kill unrelated processes.

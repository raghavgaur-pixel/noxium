# Security and Privacy

- Gemini API keys are stored in Windows Credential Manager, never JSON, logs, crash dumps, or repository files.
- API requests use TLS and redact credentials from diagnostics.
- Companion context is opt-in per category. No silent screenshot, microphone, keystroke, or clipboard collection.
- Discord integration uses supported public APIs and user authorization. Do not scrape private client storage or bypass platform access controls.
- Users can disable integrations independently and clear local companion history.
- System changes are auditable and reversible.
- Gaming mode must never inject into games, tamper with anti-cheat, disable security software, or kill unrelated processes.

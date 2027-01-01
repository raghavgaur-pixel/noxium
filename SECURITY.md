# Security Policy

## Reporting

Please report security vulnerabilities privately to the repository owner rather than opening a public issue containing exploit details.

## Secrets

- Never commit API keys, access tokens, credentials, or personal data.
- Gemini API keys must be stored using Windows Credential Manager in production builds.
- Configuration files may contain preferences but must never contain secrets.
- Logs must redact authorization headers, API keys, and sensitive user content.

## System changes

Gaming optimizations must be explicit, documented, reversible, and restore prior values. Noxium must not inject into games, bypass anti-cheat, disable security software, or terminate unrelated processes.

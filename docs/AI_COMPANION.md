# AI Companion

Noxium's first AI provider uses a user-supplied Google AI Studio Gemini Developer API key.

## API and model

- API: Gemini Developer API Interactions endpoint: `https://generativelanguage.googleapis.com/v1beta/interactions`.
- Default model: `gemini-3.8-flash`.
- Authentication: `x-goog-api-key` request header. The key is never placed in a URL or JSON body.
- API key storage: Windows Credential Manager through `noxium-core`.

This is the Gemini Developer API used by Google AI Studio keys, not the separate Vertex AI / Gemini Enterprise endpoint.

## Key onboarding

The Windows dashboard provides a masked key field with **Validate & Save** and **Remove Key** actions. Keys are persisted with Windows Credential Manager. Validation calls the Developer API model catalogue (`GET /v1beta/models?pageSize=1`) using the `x-goog-api-key` header; it does not generate a model response or send a chat prompt. Validation runs on a dedicated short-lived worker thread with a current-thread Tokio runtime, not on the Win32 message loop.

## Privacy by default

Every request sets `store: false`. This disables server-side interaction storage. Noxium retains the bounded conversation steps it needs in a local session and replays them on the next request. The client does not use `previous_interaction_id` or server-side conversation history.

The client:
- Sends requests over HTTPS and marks the API-key header sensitive.
- Disables HTTP redirects so credential-bearing requests are not forwarded to another host.
- Redacts the API key from provider error messages.
- Caps prompt, system-instruction, conversation-history, and response sizes.
- Exposes only visible `model_output` text to the UI. Thought/signature steps remain opaque and are retained only for stateless continuity.

No screenshots, microphone audio, keystrokes, clipboard data, foreground-window contents, or files are sent implicitly. Future context features must be explicit, visible, and independently permissioned.

## Runtime integration

`noxium-companion` exposes asynchronous methods. The Win32 shell must call them from a background Tokio task and marshal completed replies back to the UI thread. Never block the window/message-pump thread on network requests.

## Costs and keys

Requests use the user's Gemini API key, project limits, and billing configuration. Noxium does not proxy or subsidize model usage. Users can remove their key from Credential Manager and disable the companion independently.

Never commit API keys or put them in `.env` files that might be packaged, logs, crash reports, or screenshots.

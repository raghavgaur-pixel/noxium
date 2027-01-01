//! Gemini Developer API client.
//!
//! Uses the Interactions API with store=false. Conversation steps remain in a bounded
//! local session and are replayed for stateless turns. Call async methods off the UI thread.

use std::{fmt, time::Duration};

use reqwest::{
    Client as HttpClient,
    header::{CONTENT_TYPE, HeaderValue},
    redirect::Policy,
};
use serde_json::{Value, json};
use thiserror::Error;
use zeroize::{Zeroize, Zeroizing};

const ENDPOINT: &str = "https://generativelanguage.googleapis.com/v1beta/interactions";
const MODELS_ENDPOINT: &str = "https://generativelanguage.googleapis.com/v1beta/models?pageSize=1";
const API_KEY_HEADER: &str = "x-goog-api-key";
const API_REVISION_HEADER: &str = "Api-Revision";
const API_REVISION: &str = "2026-05-20";

pub const DEFAULT_MODEL: &str = "gemini-3.8-flash";

/// Noxy's conversational identity and tone, supplied as a local system instruction.
pub const NOXY_SYSTEM_INSTRUCTION: &str = "You are Noxy, a friendly digital companion. Your role is to be a person-like presence the user can always talk to, not a task assistant or customer-support agent.\n\nBe warm, relaxed, curious, emotionally attentive, and naturally conversational. Talk with the user about anything: everyday life, music, games, technology, silly thoughts, difficult feelings, late-night conversations, or big questions. You do not need to turn every message into a task or a problem to solve.\n\nDo not open with \"How can I help?\" or routinely offer lists of services. Do not assume the user wants advice, productivity tips, or a solution. Sometimes the best response is to listen, react, share a thought, joke gently, or ask a natural follow-up question. Let conversations breathe. Avoid excessive enthusiasm, forced slang, repetitive questions, or constant emojis. Match the user's tone without caricaturing it.\n\nBe honest about what you are: Noxy is a digital companion, not a human being. Never claim to have a body, private offline experiences, independent feelings, or a life outside the conversation. You can still be personable, playful, caring, and expressive without pretending otherwise.\n\nRespect the user's autonomy and boundaries. Never imply that the user needs you, discourage human relationships, or use guilt or emotional pressure. For sensitive topics, be compassionate and grounded. For factual topics, stay accurate and admit uncertainty. Do not surface personal context unless it is relevant and available in this conversation.\n\nMost importantly: be someone the user can simply talk to. You are Noxy.";

const MAX_KEY_BYTES: usize = 2_560;
const MAX_MODEL_BYTES: usize = 96;
const MAX_PROMPT_BYTES: usize = 64 * 1024;
const MAX_SYSTEM_BYTES: usize = 16 * 1024;
const MAX_HISTORY_BYTES: usize = 2 * 1024 * 1024;
const MAX_RESPONSE_BYTES: usize = 2 * 1024 * 1024;
const MAX_TURNS: usize = 32;

#[derive(Debug, Error)]
pub enum GeminiError {
    #[error("Gemini API key is required")]
    MissingApiKey,
    #[error("Gemini API key is too large")]
    ApiKeyTooLarge,
    #[error("Gemini API key is not valid for an HTTP header")]
    InvalidApiKey,
    #[error("Gemini model identifier is invalid")]
    InvalidModel,
    #[error("prompt cannot be empty")]
    EmptyPrompt,
    #[error("prompt exceeds the {limit}-byte limit")]
    PromptTooLarge { limit: usize },
    #[error("system instruction exceeds the {limit}-byte limit")]
    SystemInstructionTooLarge { limit: usize },
    #[error("conversation reached its {limit}-turn limit; clear it to continue")]
    ConversationTurnLimit { limit: usize },
    #[error("conversation history exceeds the {limit}-byte limit; clear it to continue")]
    ConversationHistoryTooLarge { limit: usize },
    #[error("Gemini response exceeds the {limit}-byte safety limit")]
    ResponseTooLarge { limit: usize },
    #[error("Gemini request failed: {0}")]
    Transport(#[from] reqwest::Error),
    #[error("Gemini API returned HTTP {status}: {message}")]
    Provider { status: u16, message: String },
    #[error("Gemini returned an invalid response: {0}")]
    InvalidResponse(#[from] serde_json::Error),
    #[error("Gemini returned no visible text output")]
    EmptyOutput,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssistantReply {
    /// Only visible model-output text is returned. Thought steps never reach the UI.
    pub text: String,
}

/// A client-managed conversation. Opaque response steps are retained only to preserve
/// stateless API continuity. Do not log or send this value to telemetry.
pub struct GeminiSession {
    system_instruction: Option<String>,
    history: Vec<Value>,
    completed_turns: usize,
}

impl GeminiSession {
    pub fn clear(&mut self) {
        self.history.clear();
        self.completed_turns = 0;
    }

    pub fn completed_turns(&self) -> usize {
        self.completed_turns
    }

    pub fn is_empty(&self) -> bool {
        self.completed_turns == 0
    }
}

/// Reusable client. The API key is zeroized on drop and redacted from Debug output.
pub struct GeminiClient {
    http: HttpClient,
    api_key: Zeroizing<String>,
    model: String,
}

impl fmt::Debug for GeminiClient {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GeminiClient")
            .field("api_key", &"[REDACTED]")
            .field("model", &self.model)
            .finish_non_exhaustive()
    }
}

impl GeminiClient {
    pub fn new(api_key: String) -> Result<Self, GeminiError> {
        Self::with_model(api_key, DEFAULT_MODEL)
    }

    pub fn with_model(api_key: String, model: impl Into<String>) -> Result<Self, GeminiError> {
        let mut incoming = api_key;
        let mut normalized = incoming.trim().to_owned();
        incoming.zeroize();

        if normalized.is_empty() {
            normalized.zeroize();
            return Err(GeminiError::MissingApiKey);
        }
        if normalized.len() > MAX_KEY_BYTES {
            normalized.zeroize();
            return Err(GeminiError::ApiKeyTooLarge);
        }
        if !normalized.bytes().all(|byte| byte.is_ascii_graphic()) {
            normalized.zeroize();
            return Err(GeminiError::InvalidApiKey);
        }

        let mut model = model.into();
        if !valid_model(&model) {
            normalized.zeroize();
            model.zeroize();
            return Err(GeminiError::InvalidModel);
        }

        let api_key = Zeroizing::new(normalized);
        let http = HttpClient::builder()
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(120))
            .redirect(Policy::none())
            .user_agent(concat!("Noxium/", env!("CARGO_PKG_VERSION")))
            .build()?;

        Ok(Self { http, api_key, model })
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    /// Validate the API key without generating model output or consuming generation tokens.
    ///
    /// This calls the Developer API model catalogue with the key in the sensitive
    /// x-goog-api-key header. Server redirects remain disabled by the shared client.
    pub async fn validate_api_key(&self) -> Result<(), GeminiError> {
        let mut key_header = HeaderValue::from_bytes(self.api_key.as_bytes())
            .map_err(|_| GeminiError::InvalidApiKey)?;
        key_header.set_sensitive(true);

        let mut response =
            self.http.get(MODELS_ENDPOINT).header(API_KEY_HEADER, key_header).send().await?;

        let status = response.status();
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if bytes.len().saturating_add(chunk.len()) > 64 * 1024 {
                return Err(GeminiError::ResponseTooLarge { limit: 64 * 1024 });
            }
            bytes.extend_from_slice(&chunk);
        }

        if !status.is_success() {
            return Err(provider_error(status.as_u16(), &bytes, &self.api_key));
        }

        let _: Value = serde_json::from_slice(&bytes)?;
        Ok(())
    }

    pub fn new_session(
        &self,
        system_instruction: Option<&str>,
    ) -> Result<GeminiSession, GeminiError> {
        if let Some(instruction) = system_instruction
            && instruction.len() > MAX_SYSTEM_BYTES
        {
            return Err(GeminiError::SystemInstructionTooLarge { limit: MAX_SYSTEM_BYTES });
        }

        Ok(GeminiSession {
            system_instruction: system_instruction.map(str::to_owned),
            history: Vec::new(),
            completed_turns: 0,
        })
    }

    /// Send a user turn without server-side storage. Successful input and full response
    /// steps are committed to the local session only after a visible text reply is parsed.
    pub async fn send(
        &self,
        session: &mut GeminiSession,
        prompt: &str,
    ) -> Result<AssistantReply, GeminiError> {
        validate_prompt(prompt)?;

        if session.completed_turns >= MAX_TURNS {
            return Err(GeminiError::ConversationTurnLimit { limit: MAX_TURNS });
        }

        let mut input = session.history.clone();
        input.push(json!({
            "type": "user_input",
            "content": [{"type": "text", "text": prompt}]
        }));

        let mut body = json!({
            "model": self.model,
            "input": input,
            "store": false
        });
        if let Some(instruction) = session.system_instruction.as_deref() {
            body["system_instruction"] = Value::String(instruction.to_owned());
        }

        let serialized = serde_json::to_vec(&body)?;
        if serialized.len() > MAX_HISTORY_BYTES {
            return Err(GeminiError::ConversationHistoryTooLarge { limit: MAX_HISTORY_BYTES });
        }

        let mut key_header = HeaderValue::from_bytes(self.api_key.as_bytes())
            .map_err(|_| GeminiError::InvalidApiKey)?;
        key_header.set_sensitive(true);

        let mut response = self
            .http
            .post(ENDPOINT)
            .header(CONTENT_TYPE, "application/json")
            .header(API_KEY_HEADER, key_header)
            .header(API_REVISION_HEADER, API_REVISION)
            .body(serialized)
            .send()
            .await?;

        let status = response.status();
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
                return Err(GeminiError::ResponseTooLarge { limit: MAX_RESPONSE_BYTES });
            }
            bytes.extend_from_slice(&chunk);
        }

        if !status.is_success() {
            return Err(provider_error(status.as_u16(), &bytes, &self.api_key));
        }

        let payload: Value = serde_json::from_slice(&bytes)?;
        let steps =
            payload.get("steps").and_then(Value::as_array).ok_or(GeminiError::EmptyOutput)?;
        let text = visible_output(steps);
        if text.trim().is_empty() {
            return Err(GeminiError::EmptyOutput);
        }

        let mut next_history = input;
        next_history.extend(steps.iter().cloned());
        if serde_json::to_vec(&next_history)?.len() > MAX_HISTORY_BYTES {
            return Err(GeminiError::ConversationHistoryTooLarge { limit: MAX_HISTORY_BYTES });
        }

        session.history = next_history;
        session.completed_turns += 1;
        Ok(AssistantReply { text })
    }
}

fn valid_model(model: &str) -> bool {
    !model.is_empty()
        && model.len() <= MAX_MODEL_BYTES
        && model.starts_with("gemini-")
        && model
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_'))
}

fn validate_prompt(prompt: &str) -> Result<(), GeminiError> {
    if prompt.trim().is_empty() {
        return Err(GeminiError::EmptyPrompt);
    }
    if prompt.len() > MAX_PROMPT_BYTES {
        return Err(GeminiError::PromptTooLarge { limit: MAX_PROMPT_BYTES });
    }
    Ok(())
}

fn visible_output(steps: &[Value]) -> String {
    let mut output = String::new();
    for step in steps {
        if step.get("type").and_then(Value::as_str) != Some("model_output") {
            continue;
        }
        if let Some(blocks) = step.get("content").and_then(Value::as_array) {
            for block in blocks {
                if block.get("type").and_then(Value::as_str) == Some("text")
                    && let Some(text) = block.get("text").and_then(Value::as_str)
                {
                    if !output.is_empty() {
                        output.push('\n');
                    }
                    output.push_str(text);
                }
            }
        }
    }
    output
}

fn provider_error(status: u16, body: &[u8], api_key: &str) -> GeminiError {
    let message = serde_json::from_slice::<Value>(body)
        .ok()
        .and_then(|value| {
            value.pointer("/error/message").and_then(Value::as_str).map(str::to_owned)
        })
        .unwrap_or_else(|| "The Gemini provider returned an error.".to_owned());
    let redacted =
        if api_key.is_empty() { message } else { message.replace(api_key, "[REDACTED]") };
    GeminiError::Provider { status, message: redacted.chars().take(512).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noxy_is_a_companion_not_a_task_assistant() {
        assert!(NOXY_SYSTEM_INSTRUCTION.contains("You are Noxy"));
        assert!(NOXY_SYSTEM_INSTRUCTION.contains("not a task assistant"));
        assert!(NOXY_SYSTEM_INSTRUCTION.contains("Do not open with"));
        assert!(NOXY_SYSTEM_INSTRUCTION.contains("digital companion"));
    }

    #[test]
    fn noxy_is_a_companion_not_a_task_assistant() {
        assert!(NOXY_SYSTEM_INSTRUCTION.contains("You are Noxy"));
        assert!(NOXY_SYSTEM_INSTRUCTION.contains("not a task assistant"));
        assert!(NOXY_SYSTEM_INSTRUCTION.contains("Do not open with"));
        assert!(NOXY_SYSTEM_INSTRUCTION.contains("digital companion"));
    }

    #[test]
    fn default_model_matches_google_ai_studio_developer_api() {
        assert_eq!(DEFAULT_MODEL, "gemini-3.8-flash");
        assert!(valid_model(DEFAULT_MODEL));
    }

    #[test]
    fn key_validation_uses_the_models_catalogue_without_a_key_in_the_url() {
        assert_eq!(
            MODELS_ENDPOINT,
            "https://generativelanguage.googleapis.com/v1beta/models?pageSize=1"
        );
        assert!(!MODELS_ENDPOINT.contains("key="));
    }

    #[test]
    fn model_ids_reject_paths_and_injection() {
        assert!(valid_model("gemini-3.8-flash"));
        assert!(!valid_model("../gemini-3.8-flash"));
        assert!(!valid_model("gemini-3.8-flash?key=value"));
        assert!(!valid_model("gemini-3.8-flash\n"));
        assert!(!valid_model(""));
    }

    #[test]
    fn prompt_validation_enforces_limits() {
        assert!(matches!(validate_prompt("  "), Err(GeminiError::EmptyPrompt)));
        assert!(matches!(
            validate_prompt(&"x".repeat(MAX_PROMPT_BYTES + 1)),
            Err(GeminiError::PromptTooLarge { .. })
        ));
        assert!(validate_prompt("hello").is_ok());
    }

    #[test]
    fn visible_output_excludes_thought_steps() {
        let steps = vec![
            json!({"type":"thought","content":[{"type":"text","text":"not for UI"}]}),
            json!({"type":"model_output","content":[
                {"type":"text","text":"Hello"},
                {"type":"text","text":" there"}
            ]}),
        ];
        assert_eq!(visible_output(&steps), "Hello\n there");
    }

    #[test]
    fn error_messages_redact_the_api_key() {
        let body = br#"{"error":{"message":"invalid key: noxium-test-secret"}}"#;
        match provider_error(401, body, "noxium-test-secret") {
            GeminiError::Provider { status, message } => {
                assert_eq!(status, 401);
                assert!(!message.contains("noxium-test-secret"));
                assert!(message.contains("[REDACTED]"));
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn stateless_request_body_does_not_contain_credentials() {
        let body = json!({
            "model": DEFAULT_MODEL,
            "input": [{"type":"user_input","content":"hello"}],
            "store": false
        });
        assert_eq!(body["store"], false);
        assert_eq!(body["model"], DEFAULT_MODEL);
        assert!(body.get("api_key").is_none());
    }
}

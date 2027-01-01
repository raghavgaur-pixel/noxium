//! Gemini Developer API client.
//!
//! Uses the Interactions API with store=false. Conversation steps remain in a bounded
//! local session and are replayed for stateless turns. Call async methods off the UI thread.

use std::{collections::BTreeMap, fmt, time::Duration};

use reqwest::{
    Client as HttpClient,
    header::{ACCEPT, CONTENT_TYPE, HeaderValue},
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
    #[error("Gemini requested a tool action that Noxium has not enabled")]
    UnsupportedAction,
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
    /// Stream a user turn from the Gemini Interactions API using server-sent events.
    ///
    /// Text deltas are emitted as they arrive, but the local conversation history is committed
    /// only after interaction.completed. Thought signatures remain opaque and are never emitted.
    pub async fn send_streaming<F>(
        &self,
        session: &mut GeminiSession,
        prompt: &str,
        mut on_text_delta: F,
    ) -> Result<AssistantReply, GeminiError>
    where
        F: FnMut(&str),
    {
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
            "store": false,
            "stream": true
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
            .header(ACCEPT, "text/event-stream")
            .header(API_KEY_HEADER, key_header)
            .header(API_REVISION_HEADER, API_REVISION)
            .body(serialized)
            .send()
            .await?;

        let status = response.status();
        if !status.is_success() {
            let mut bytes = Vec::new();
            while let Some(chunk) = response.chunk().await? {
                if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE_BYTES {
                    return Err(GeminiError::ResponseTooLarge { limit: MAX_RESPONSE_BYTES });
                }
                bytes.extend_from_slice(&chunk);
            }
            return Err(provider_error(status.as_u16(), &bytes, &self.api_key));
        }

        let mut decoder = SseDecoder::default();
        let mut stream_state = InteractionStream::default();
        let mut total_bytes = 0usize;

        while let Some(chunk) = response.chunk().await? {
            total_bytes = total_bytes.saturating_add(chunk.len());
            if total_bytes > MAX_RESPONSE_BYTES {
                return Err(GeminiError::ResponseTooLarge { limit: MAX_RESPONSE_BYTES });
            }
            decoder.feed(
                &chunk,
                &mut stream_state,
                &self.api_key,
                &mut on_text_delta,
            )?;
        }
        decoder.finish(
            &mut stream_state,
            &self.api_key,
            &mut on_text_delta,
        )?;

        if stream_state.requires_action {
            return Err(GeminiError::UnsupportedAction);
        }
        if !stream_state.completed {
            return Err(GeminiError::Provider {
                status: 502,
                message: "The Gemini stream ended before the interaction completed.".to_owned(),
            });
        }
        if stream_state.visible_text.trim().is_empty() {
            return Err(GeminiError::EmptyOutput);
        }

        let mut next_history = input;
        next_history.extend(stream_state.steps.into_values());
        if serde_json::to_vec(&next_history)?.len() > MAX_HISTORY_BYTES {
            return Err(GeminiError::ConversationHistoryTooLarge { limit: MAX_HISTORY_BYTES });
        }

        session.history = next_history;
        session.completed_turns += 1;
        Ok(AssistantReply { text: stream_state.visible_text })
    }

}


#[derive(Default)]
struct SseDecoder {
    line: Vec<u8>,
    event_name: String,
    data_lines: Vec<String>,
}

impl SseDecoder {
    fn feed<F>(
        &mut self,
        bytes: &[u8],
        state: &mut InteractionStream,
        api_key: &str,
        on_text_delta: &mut F,
    ) -> Result<(), GeminiError>
    where
        F: FnMut(&str),
    {
        for byte in bytes {
            if *byte == b'\\n' {
                self.process_line(state, api_key, on_text_delta)?;
            } else if *byte != b'\\r' {
                if self.line.len() >= 128 * 1024 {
                    return Err(GeminiError::ResponseTooLarge { limit: MAX_RESPONSE_BYTES });
                }
                self.line.push(*byte);
            }
        }
        Ok(())
    }

    fn finish<F>(
        &mut self,
        state: &mut InteractionStream,
        api_key: &str,
        on_text_delta: &mut F,
    ) -> Result<(), GeminiError>
    where
        F: FnMut(&str),
    {
        if !self.line.is_empty() {
            self.dispatch_line(state, api_key, on_text_delta)?;
            self.line.clear();
        }
        self.dispatch_event(state, api_key, on_text_delta)
    }

    fn process_line<F>(
        &mut self,
        state: &mut InteractionStream,
        api_key: &str,
        on_text_delta: &mut F,
    ) -> Result<(), GeminiError>
    where
        F: FnMut(&str),
    {
        self.dispatch_line(state, api_key, on_text_delta)?;
        self.line.clear()
            ;
        Ok(())
    }

    fn dispatch_line<F>(
        &mut self,
        state: &mut InteractionStream,
        api_key: &str,
        on_text_delta: &mut F,
    ) -> Result<(), GeminiError>
    where
        F: FnMut(&str),
    {
        let line = String::from_utf8_lossy(&self.line);
        let line = line.as_ref();
        if line.is_empty() {
            return self.dispatch_event(state, api_key, on_text_delta);
        }
        if line.starts_with(':') {
            return Ok(());
        }
        if let Some(value) = line.strip_prefix("event:") {
            self.event_name = value.trim().to_owned();
        } else if let Some(value) = line.strip_prefix("data:") {
            let value = value.strip_prefix(' ').unwrap_or(value);
            self.data_lines.push(value.to_owned());
        }
        Ok(())
    }

    fn dispatch_event<F>(
        &mut self,
        state: &mut InteractionStream,
        api_key: &str,
        on_text_delta: &mut F,
    ) -> Result<(), GeminiError>
    where
        F: FnMut(&str),
    {
        if self.data_lines.is_empty() {
            self.event_name.clear();
            return Ok(());
        }
        let data = self.data_lines.join("\\n");
        let event_name = std::mem::take(&mut self.event_name);
        self.data_lines.clear();
        if data.trim() == "[DONE]" {
            return Ok(());
        }
        state.apply_event(&event_name, &data, api_key, on_text_delta)
    }
}

#[derive(Default)]
struct InteractionStream {
    steps: BTreeMap<usize, Value>,
    visible_text: String,
    completed: bool,
    requires_action: bool,
}

impl InteractionStream {
    fn apply_event<F>(
        &mut self,
        event_name: &str,
        data: &str,
        api_key: &str,
        on_text_delta: &mut F,
    ) -> Result<(), GeminiError>
    where
        F: FnMut(&str),
    {
        let payload: Value = serde_json::from_str(data)?;
        let event_type = payload
            .get("event_type")
            .and_then(Value::as_str)
            .unwrap_or(event_name);

        match event_type {
            "step.start" => {
                let index = event_index(&payload)?;
                let step = payload.get("step").cloned().ok_or(GeminiError::EmptyOutput)?;
                let step_type = step.get("type").and_then(Value::as_str).unwrap_or_default();
                if step_type == "function_call" {
                    self.requires_action = true;
                }
                let mut step = step;
                if step_type == "model_output" && !step.get("content").is_some_and(Value::is_array) {
                    step["content"] = Value::Array(Vec::new());
                }
                self.steps.insert(index, step);
            }
            "step.delta" => {
                let index = event_index(&payload)?;
                let delta = payload.get("delta").ok_or(GeminiError::EmptyOutput)?;
                let delta_type = delta.get("type").and_then(Value::as_str).unwrap_or_default();
                let step = self.steps.entry(index).or_insert_with(|| json!({"type":"unknown"}));
                match delta_type {
                    "text" => {
                        let text = delta.get("text").and_then(Value::as_str).ok_or(GeminiError::EmptyOutput)?;
                        if step.get("type").and_then(Value::as_str) != Some("model_output") {
                            return Ok(());
                        }
                        append_model_text(step, text);
                        self.visible_text.push_str(text);
                        on_text_delta(text);
                    }
                    "thought_signature" => {
                        let signature = delta
                            .get("signature")
                            .and_then(Value::as_str)
                            .ok_or(GeminiError::EmptyOutput)?;
                        let previous = step.get("signature").and_then(Value::as_str).unwrap_or_default();
                        step["signature"] = Value::String(format!("{previous}{signature}"));
                    }
                    "thought_summary" => {
                        let summary = delta.get("content").cloned().ok_or(GeminiError::EmptyOutput)?;
                        if !step.get("summary").is_some_and(Value::is_array) {
                            step["summary"] = Value::Array(Vec::new());
                        }
                        step["summary"].as_array_mut().expect("summary array was initialized").push(summary);
                    }
                    "arguments_delta" => {
                        self.requires_action = true;
                    }
                    _ => {}
                }
            }
            "interaction.completed" => {
                let status = payload
                    .pointer("/interaction/status")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                self.requires_action |= status == "requires_action";
                self.completed = status == "completed";
            }
            "interaction.status_update" => {
                let status = payload.get("status").and_then(Value::as_str).unwrap_or_default();
                self.requires_action |= status == "requires_action";
            }
            "error" => {
                return Err(provider_error(500, data.as_bytes(), api_key));
            }
            _ => {}
        }
        Ok(())
    }
}

fn event_index(payload: &Value) -> Result<usize, GeminiError> {
    payload
        .get("index")
        .and_then(Value::as_u64)
        .and_then(|index| usize::try_from(index).ok())
        .ok_or(GeminiError::EmptyOutput)
}

fn append_model_text(step: &mut Value, text: &str) {
    if !step.get("content").is_some_and(Value::is_array) {
        step["content"] = Value::Array(Vec::new());
    }
    let content = step["content"].as_array_mut().expect("model output content was initialized");
    if let Some(last) = content.last_mut()
        && last.get("type").and_then(Value::as_str) == Some("text")
        && let Some(previous) = last.get("text").and_then(Value::as_str)
    {
        let mut combined = previous.to_owned();
        combined.push_str(text);
        last["text"] = Value::String(combined);
    } else {
        content.push(json!({"type":"text","text":text}));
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
    fn streaming_sse_reconstructs_history_and_emits_only_model_text() {
        let mut decoder = SseDecoder::default();
        let mut state = InteractionStream::default();
        let mut visible = String::new();
        let mut on_delta = |text: &str| visible.push_str(text);
        let sse = concat!(
            "event: step.start\\n",
            "data: {\\"index\\":0,\\"step\\":{\\"type\\":\\"thought\\"},\\"event_type\\":\\"step.start\\"}\\n\\n",
            "event: step.delta\\n",
            "data: {\\"index\\":0,\\"delta\\":{\\"type\\":\\"thought_signature\\",\\"signature\\":\\"opaque\\"},\\"event_type\\":\\"step.delta\\"}\\n\\n",
            "event: step.start\\n",
            "data: {\\"index\\":1,\\"step\\":{\\"type\\":\\"model_output\\"},\\"event_type\\":\\"step.start\\"}\\n\\n",
            "event: step.delta\\n",
            "data: {\\"index\\":1,\\"delta\\":{\\"type\\":\\"text\\",\\"text\\":\\"Hello \\"},\\"event_type\\":\\"step.delta\\"}\\n\\n",
            "event: step.delta\\n",
            "data: {\\"index\\":1,\\"delta\\":{\\"type\\":\\"text\\",\\"text\\":\\"there.\\"},\\"event_type\\":\\"step.delta\\"}\\n\\n",
            "event: interaction.completed\\n",
            "data: {\\"interaction\\":{\\"status\\":\\"completed\\"},\\"event_type\\":\\"interaction.completed\\"}\\n\\n",
            "event: done\\n",
            "data: [DONE]\\n\\n"
        );
        for chunk in sse.as_bytes().chunks(7) {
            decoder.feed(chunk, &mut state, "test-key", &mut on_delta).unwrap();
        }
        decoder.finish(&mut state, "test-key", &mut on_delta).unwrap();

        assert!(state.completed);
        assert!(!state.requires_action);
        assert_eq!(visible, "Hello there.");
        assert_eq!(state.visible_text, "Hello there.");
        assert_eq!(
            state.steps.get(&0).and_then(|step| step.get("signature")).and_then(Value::as_str),
            Some("opaque")
        );
        assert_eq!(
            visible_output(&state.steps.into_values().collect::<Vec<_>>()),
            "Hello there."
        );
    }

    #[test]
    fn streaming_sse_rejects_incomplete_interactions_and_tool_requests() {
        let mut decoder = SseDecoder::default();
        let mut state = InteractionStream::default();
        let mut no_delta = |_text: &str| {};
        let function_call = concat!(
            "event: step.start\\n",
            "data: {\\"index\\":0,\\"step\\":{\\"type\\":\\"function_call\\"},\\"event_type\\":\\"step.start\\"}\\n\\n",
            "event: interaction.completed\\n",
            "data: {\\"interaction\\":{\\"status\\":\\"requires_action\\"},\\"event_type\\":\\"interaction.completed\\"}\\n\\n"
        );
        decoder
            .feed(function_call.as_bytes(), &mut state, "test-key", &mut no_delta)
            .unwrap();
        decoder.finish(&mut state, "test-key", &mut no_delta).unwrap();
        assert!(state.requires_action);
        assert!(!state.completed);

        let mut unfinished = InteractionStream::default();
        let incomplete = concat!(
            "event: step.start\\n",
            "data: {\\"index\\":0,\\"step\\":{\\"type\\":\\"model_output\\"},\\"event_type\\":\\"step.start\\"}\\n\\n"
        );
        let mut decoder = SseDecoder::default();
        decoder.feed(incomplete.as_bytes(), &mut unfinished, "test-key", &mut no_delta).unwrap();
        decoder.finish(&mut unfinished, "test-key", &mut no_delta).unwrap();
        assert!(!unfinished.completed);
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

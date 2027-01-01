//! Provider clients for Noxium's opt-in AI companion.

pub mod gemini;

pub use gemini::{
    AssistantReply, GeminiClient, GeminiError, GeminiSession, NOXY_SYSTEM_INSTRUCTION,
};

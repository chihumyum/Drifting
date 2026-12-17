//! A tool's look at pictures (E.md G2, the 0.1 client's `view_material`;
//! 作者 2026-12-17): the tool ends with a [`Look`] instead of a value; the
//! runtime asks the run's own model once, in a separate request of its own
//! (no tools, no web search, [`SYSTEM_PROMPT`], at most
//! [`MAX_OUTPUT_TOKENS`]), and only the text answer goes back into the
//! conversation, under `answer` in the tool's result. The pictures are never
//! stored or synced.
//!
//! - **Why a separate request** and not the pictures in the tool result:
//!   every route that takes pictures takes them in an author message
//!   (CM4a), the same way on each; not every route takes them in a tool
//!   result (Chat Completions' tool messages are text). It is what 0.1 did.
//! - **A model that cannot see** ([`crate::RunConfig::sees_images`]): the
//!   call ends in an error that says so ([`cannot_see`]); no request is made.
//! - **Not counted** in the conversation's usage, as in 0.1.

use std::sync::Arc;

use dr_model::conversation::{ConversationEntry, ConversationEntryKind};
use serde_json::{Value, json};

use crate::{DriverRequest, ImageError, RequestPurpose, RunConfig, ThinkingLevel};

/// The look request's instructions, the 0.1 client's `VISION_SYSTEM_PROMPT`.
pub const SYSTEM_PROMPT: &str = "You look at images from a novelist's research library for the writing Agent working in Drifting. Answer the question from what the images actually show. Transcribe visible text faithfully, including handwriting and captions; say plainly when something is illegible or absent. Do not invent details, and do not give writing advice unless the question asks for it. Answer in the language of the question.";

/// The answer's ceiling, the 0.1 client's `VISION_MAX_OUTPUT_TOKENS`.
pub const MAX_OUTPUT_TOKENS: u32 = 4000;

/// The longest answer kept (bytes); a longer stream is a failed look.
pub const MAX_ANSWER_BYTES: usize = 64 * 1024;

/// What a tool hands the runtime to look at.
#[derive(Clone, Debug)]
pub struct Look {
    /// The words of the request: what the pictures are, then the question.
    pub prompt: String,
    /// The pictures in order, PNG, JPEG or WebP ([`crate::images::inspect`]),
    /// at most [`crate::images::MAX_IMAGES_PER_MESSAGE`].
    pub images: Vec<Arc<[u8]>>,
    /// The tool's result; the answer goes in as `answer`.
    pub result: Value,
}

/// How a look ended, before it becomes the call's result.
#[derive(Clone, Debug, PartialEq)]
pub enum Looked {
    /// The tool's result with the model's answer in it.
    Answered(Value),
    /// Why there is no answer, for the model.
    Failed(Value),
    /// The run stopped while the model was looking.
    Cancelled,
}

/// The call's error when the run's model cannot see pictures.
pub fn cannot_see(config: &RunConfig) -> Value {
    json!({"error": format!(
        "The current model ({}) cannot view images, so nothing was looked at. To have the pictures looked at, the author switches this conversation to a model that can see images and asks again.",
        config.route.model
    )})
}

/// The request that asks `config`'s model about `look`'s pictures, for call
/// `call` of `session`'s `turn`.
pub fn request(
    config: &RunConfig,
    session: &str,
    turn: u32,
    call: &str,
    look: &Look,
) -> Result<DriverRequest, ImageError> {
    if look.images.is_empty() || look.images.len() > crate::images::MAX_IMAGES_PER_MESSAGE {
        return Err(ImageError::TooMany);
    }
    let named = look
        .images
        .iter()
        .map(|bytes| crate::images::inspect(bytes))
        .collect::<Result<Vec<_>, _>>()?;
    let mut config = config.clone();
    config.system_prompt = SYSTEM_PROMPT.into();
    config.max_output_tokens = Some(MAX_OUTPUT_TOKENS);
    config.web_search = false;
    config.read_only_tools = false;
    // Pictures are described, not reasoned over; a model that always thinks
    // still does (each adapter's rule for `Off`).
    config.route.thinking = ThinkingLevel::Off;
    let id = format!("{call}:look");
    let mut images = crate::RequestImages::default();
    for (index, bytes) in look.images.iter().enumerate() {
        images.insert(id.clone(), index, bytes.clone());
    }
    let session = format!("look:{session}");
    Ok(DriverRequest {
        purpose: RequestPurpose::SingleRequest,
        config: Arc::new(config),
        session: session.clone(),
        turn,
        round: 1,
        conversation: vec![ConversationEntry {
            id,
            session,
            turn,
            kind: ConversationEntryKind::User,
            payload: crate::images::user_payload(&look.prompt, &named, &[]),
        }],
        tools: Vec::new(),
        images,
    })
}

/// `look`'s result with `answer` in it; an empty answer is a failed look.
pub fn answered(look: Look, answer: &str) -> Looked {
    let answer = answer.trim();
    if answer.is_empty() {
        return Looked::Failed(
            json!({"error":"the model returned no description of the pictures"}),
        );
    }
    let mut result = look.result;
    match result.as_object_mut() {
        Some(object) => {
            object.insert("answer".into(), answer.into());
        }
        None => result = json!({"answer": answer}),
    }
    Looked::Answered(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Provider;

    fn look(images: usize) -> Look {
        Look {
            prompt: "Asset: synthetic\n\nWhat is drawn?".into(),
            images: (0..images)
                .map(|_| Arc::from(dr_testkit::media::png(8, 6).as_slice()))
                .collect(),
            result: json!({"asset":"synthetic"}),
        }
    }

    #[test]
    fn the_request_carries_the_pictures_and_nothing_of_the_run() {
        let mut config = RunConfig::new(Provider::Anthropic, "synthetic-model");
        config.system_prompt = "the run's own prompt".into();
        config.route.thinking = ThinkingLevel::High;
        config.read_only_tools = true;
        let request = request(&config, "s", 3, "call-1", &look(2)).unwrap();
        assert!(request.purpose.is_single());
        assert!(request.tools.is_empty());
        assert_eq!(request.config.system_prompt, SYSTEM_PROMPT);
        assert_eq!(request.config.max_output_tokens, Some(MAX_OUTPUT_TOKENS));
        assert!(!request.config.web_search);
        assert_eq!(request.config.route.thinking, ThinkingLevel::Off);
        assert_eq!(request.conversation.len(), 1);
        let entry = &request.conversation[0];
        assert_eq!(entry.payload["text"], "Asset: synthetic\n\nWhat is drawn?");
        assert_eq!(crate::images::payload_images(&entry.payload).len(), 2);
        assert_eq!(request.images.len(), 2);
        assert!(request.images.get(&entry.id, 1).is_some());
    }

    #[test]
    fn no_pictures_too_many_or_unreadable_ones_are_refused() {
        let config = RunConfig::new(Provider::Openai, "synthetic-model");
        assert!(request(&config, "s", 1, "c", &look(0)).is_err());
        assert!(request(&config, "s", 1, "c", &look(5)).is_err());
        let mut bad = look(1);
        bad.images = vec![Arc::from(&b"not a picture"[..])];
        assert_eq!(
            request(&config, "s", 1, "c", &bad).unwrap_err(),
            ImageError::Unsupported
        );
    }

    #[test]
    fn the_answer_is_trimmed_into_the_result_and_an_empty_one_fails() {
        assert_eq!(
            answered(look(1), "  a lighthouse \n"),
            Looked::Answered(json!({"asset":"synthetic","answer":"a lighthouse"}))
        );
        assert!(matches!(answered(look(1), " \n"), Looked::Failed(_)));
    }
}

//! OpenAI-compatible Chat Completions for a custom service: a local server
//! (Ollama, LM Studio, llama.cpp …) or a provider on the internet. Like the
//! DeepSeek adapter in shape, without its own fields: no `thinking`, no
//! reasoning effort, no web search, and an output limit only when one was set
//! explicitly. What a model thinks arrives as `reasoning_content` or
//! `reasoning`, in parts of `content` (Mistral), or inline as
//! `<think>…</think>`; each becomes thinking, never answer text.
//!
//! Many of these services refuse the next tool round, or answer it worse,
//! when what they sent beside the answer does not come back: the thinking
//! (DeepSeek, Kimi, GLM, MiniMax, Qwen), OpenRouter's `reasoning_details`,
//! Doubao's `encrypted_content`, the signature Gemini puts on a call
//! (`extra_content`). So it goes back as it came, and only to the service and
//! model it came from. A server that will not have it is asked again without.

use std::collections::{BTreeMap, BTreeSet};

use dr_agent::{
    AssistantMessage, ContentBlock, DriverEvent, DriverRequest, FinishReason, ModelRoute, Provider,
    ProviderReplay, ToolCall, Usage,
};
use dr_model::conversation::ConversationEntryKind;
use serde_json::{Value, json};

use crate::deepseek::{check_tool_closure, nonblank, optional_string, tool_result, wire_call};
use crate::{ProviderError, Result, SseEvent};

/// The two fields a service gives thinking in, and takes it back in.
const THOUGHTS: [&str; 2] = ["reasoning_content", "reasoning"];

/// Whose [`ProviderReplay`] it is: nothing one service said for itself goes
/// to another, or to another model.
fn whose(route: &ModelRoute) -> Value {
    json!({
        "service": route.local.as_ref().map(|local| local.base_url.as_str()),
        "model": route.model,
    })
}

/// What `route`'s service sent beside the answer of this message, if it did.
fn kept<'a>(replay: Option<&'a ProviderReplay>, route: &ModelRoute) -> Option<&'a Value> {
    let item = replay
        .filter(|replay| replay.provider == Provider::Local)?
        .items
        .first()?;
    let owner = whose(route);
    (item["service"] == owner["service"] && item["model"] == owner["model"]).then_some(item)
}

/// Puts what the service sent beside its answer back on the message.
/// `thought` is what the model thought there, which the replay does not
/// repeat.
fn give_back(message: &mut Value, kept: &Value, thought: String) {
    match kept["thinking"].as_str() {
        Some("content") if !thought.is_empty() => {
            let mut parts = vec![json!({
                "type": "thinking", "thinking": [{"type": "text", "text": thought}],
            })];
            if let Some(text) = message["content"].as_str().filter(|text| !text.is_empty()) {
                parts.push(json!({"type": "text", "text": text}));
            }
            message["content"] = parts.into();
        }
        Some(field) if THOUGHTS.contains(&field) => message[field] = thought.into(),
        _ => {}
    }
    for field in ["reasoning_details", "encrypted_content"] {
        if let Some(value) = kept.get(field) {
            message[field] = value.clone();
        }
    }
    let calls = message.get_mut("tool_calls").and_then(Value::as_array_mut);
    for call in calls.into_iter().flatten() {
        let extra = call["id"]
            .as_str()
            .and_then(|id| kept.get("extra_content")?.get(id));
        if let Some(extra) = extra {
            call["extra_content"] = extra.clone();
        }
    }
}

/// Whether this service has already refused what it had sent
/// ([`refuses_what_it_sent`]) in this conversation.
pub fn refused_before(request: &DriverRequest) -> bool {
    request.conversation.iter().any(|entry| {
        entry.kind == ConversationEntryKind::Assistant
            && entry.payload["replay"]["drop_thinking"] == true
            && serde_json::from_value::<ProviderReplay>(entry.payload["replay"].clone())
                .is_ok_and(|replay| kept(Some(&replay), &request.config.route).is_some())
    })
}

/// Whether a refused request had anything [`give_back`] puts in, and the
/// refusal is about that.
pub fn refuses_what_it_sent(body: &Value, refusal: &str) -> bool {
    let said = refusal.to_ascii_lowercase();
    let messages = body["messages"].as_array();
    messages.into_iter().flatten().any(|message| {
        THOUGHTS
            .into_iter()
            .chain(["reasoning_details", "encrypted_content"])
            .any(|field| message.get(field).is_some() && said.contains(field))
            || (message["role"] == "assistant"
                && message["content"].is_array()
                && (said.contains("thinking") || said.contains("content")))
            || (said.contains("extra_content")
                && message["tool_calls"]
                    .as_array()
                    .is_some_and(|calls| calls.iter().any(|c| c.get("extra_content").is_some())))
    })
}

/// `plain`: without anything the service had sent beside its answers.
pub fn request(request: &DriverRequest, plain: bool) -> Result<Value> {
    crate::transport::single_request(request)?;
    let config = &request.config;
    let mut messages = vec![json!({"role": "system", "content": config.system_prompt})];
    let conversation = crate::conversation::project(&request.conversation)?;
    for entry in conversation.iter() {
        match entry.kind {
            ConversationEntryKind::User => messages.push(json!({
                "role": "user",
                "content": crate::images::user_content(entry, request)?.chat_content(),
            })),
            ConversationEntryKind::Assistant => {
                let message: AssistantMessage = serde_json::from_value(entry.payload.clone())
                    .map_err(|_| {
                        ProviderError::protocol("invalid assistant conversation record")
                    })?;
                let mut content = String::new();
                let mut thought = String::new();
                let mut calls = Vec::new();
                for block in message.blocks {
                    match block {
                        ContentBlock::Text { text, .. } => content.push_str(&text),
                        ContentBlock::ToolCall { call } => calls.push(wire_call(&call)),
                        ContentBlock::Thinking { text, .. } => thought.push_str(&text),
                    }
                }
                let mut item = json!({"role": "assistant", "content": content});
                if !calls.is_empty() {
                    if content.is_empty() {
                        item["content"] = Value::Null;
                    }
                    item["tool_calls"] = calls.into();
                }
                if !plain && let Some(kept) = kept(message.replay.as_ref(), &config.route) {
                    give_back(&mut item, kept, thought);
                }
                messages.push(item);
            }
            ConversationEntryKind::ToolResult => messages.push(json!({
                "role": "tool", "tool_call_id": nonblank(&entry.payload, "call")?,
                "content": tool_result(&entry.payload)?,
            })),
            ConversationEntryKind::ToolCall => {
                let call: ToolCall = serde_json::from_value(entry.payload.clone())
                    .map_err(|_| ProviderError::protocol("invalid tool conversation record"))?;
                messages.push(
                    json!({"role":"assistant", "content":null, "tool_calls":[wire_call(&call)]}),
                );
            }
            _ => {}
        }
    }
    check_tool_closure(&messages)?;
    let mut body = json!({
        "model": config.route.model, "messages": messages, "stream": true,
        "stream_options": {"include_usage": true},
    });
    if let Some(max) = config.max_output_tokens {
        body["max_tokens"] = max.into();
    }
    if !request.tools.is_empty() {
        body["tools"] = request.tools.iter().map(|tool| json!({
            "type":"function", "function": {"name":tool.name,"description":tool.description,"parameters":tool.input_schema},
        })).collect::<Vec<_>>().into();
    }
    Ok(body)
}

const OPEN: &str = "<think>";
const CLOSE: &str = "</think>";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// Nothing visible yet: a `<think>` may still open.
    Start,
    Thinking,
    /// Just after `</think>`: the answer's leading blank lines are dropped.
    AfterThinking,
    Answer,
}

#[derive(Debug, PartialEq, Eq)]
enum Piece {
    Thinking(String),
    Text(String),
}

/// Splits streamed content into thinking and answer across arbitrary chunk
/// boundaries. Only a `<think>` before any visible text opens thinking.
struct Splitter {
    phase: Phase,
    pending: String,
}

impl Splitter {
    fn new() -> Self {
        Self {
            phase: Phase::Start,
            pending: String::new(),
        }
    }

    fn push(&mut self, text: &str) -> Vec<Piece> {
        let mut out = Vec::new();
        self.pending.push_str(text);
        loop {
            match self.phase {
                Phase::Start => {
                    let trimmed = self.pending.trim_start();
                    if let Some(rest) = trimmed.strip_prefix(OPEN) {
                        self.pending = rest.to_owned();
                        self.phase = Phase::Thinking;
                    } else if OPEN.starts_with(trimmed) {
                        return out;
                    } else {
                        self.phase = Phase::Answer;
                    }
                }
                Phase::Thinking => {
                    if let Some(at) = self.pending.find(CLOSE) {
                        let thought = self.pending[..at].to_owned();
                        self.pending = self.pending[at + CLOSE.len()..].to_owned();
                        if !thought.is_empty() {
                            out.push(Piece::Thinking(thought));
                        }
                        self.phase = Phase::AfterThinking;
                    } else {
                        let keep = held_back(&self.pending, CLOSE);
                        let emit = self.pending.len() - keep;
                        if emit > 0 {
                            out.push(Piece::Thinking(self.pending[..emit].to_owned()));
                            self.pending.drain(..emit);
                        }
                        return out;
                    }
                }
                Phase::AfterThinking => {
                    let trimmed = self.pending.trim_start();
                    if trimmed.is_empty() {
                        self.pending.clear();
                        return out;
                    }
                    self.pending = trimmed.to_owned();
                    self.phase = Phase::Answer;
                }
                Phase::Answer => {
                    if !self.pending.is_empty() {
                        out.push(Piece::Text(std::mem::take(&mut self.pending)));
                    }
                    return out;
                }
            }
        }
    }

    /// The stream ended: whatever is held back is what it looked like.
    fn finish(&mut self) -> Vec<Piece> {
        let rest = std::mem::take(&mut self.pending);
        match self.phase {
            _ if rest.is_empty() => Vec::new(),
            Phase::Thinking => vec![Piece::Thinking(rest)],
            Phase::AfterThinking => Vec::new(),
            Phase::Start | Phase::Answer => vec![Piece::Text(rest)],
        }
    }
}

/// How many trailing bytes of `text` could be the start of `tag`.
fn held_back(text: &str, tag: &str) -> usize {
    (1..tag.len().min(text.len() + 1))
        .rev()
        .find(|&n| {
            text.is_char_boundary(text.len() - n) && tag.starts_with(&text[text.len() - n..])
        })
        .unwrap_or(0)
}

#[derive(Default)]
struct Call {
    id: String,
    name: String,
    arguments: String,
    /// What the service wants back with the call (Gemini's signature).
    extra: Option<Value>,
}

pub struct Decoder {
    index_offset: u32,
    whose: Value,
    /// This request among those of its run, for a call without its own id.
    round: String,
    /// The calls the conversation already has.
    taken: BTreeSet<String>,
    splitter: Splitter,
    calls: Vec<Call>,
    /// Which of [`Self::calls`] a fragment with this `index` belongs to.
    at: BTreeMap<u64, usize>,
    /// The field the model's thinking came in.
    field: Option<&'static str>,
    details: Vec<Value>,
    encrypted: String,
    usage: Option<Usage>,
    reason: Option<String>,
    terminal: bool,
}

impl Decoder {
    pub fn new(index_offset: u32, request: &DriverRequest) -> Self {
        let blocks = request
            .conversation
            .iter()
            .filter(|entry| entry.kind == ConversationEntryKind::Assistant)
            .filter_map(|entry| entry.payload["blocks"].as_array())
            .flatten();
        Self {
            index_offset,
            whose: whose(&request.config.route),
            round: format!("{}_{}", request.turn, request.round),
            taken: blocks
                .filter_map(|block| block["call"]["id"].as_str())
                .map(str::to_owned)
                .collect(),
            splitter: Splitter::new(),
            calls: Vec::new(),
            at: BTreeMap::new(),
            field: None,
            details: Vec::new(),
            encrypted: String::new(),
            usage: None,
            reason: None,
            terminal: false,
        }
    }

    fn events(&self, pieces: Vec<Piece>) -> Result<Vec<DriverEvent>> {
        let text_index = self
            .index_offset
            .checked_add(1)
            .ok_or_else(|| ProviderError::protocol("content index overflow"))?;
        Ok(pieces
            .into_iter()
            .map(|piece| match piece {
                Piece::Thinking(text) => DriverEvent::ThinkingDelta {
                    index: self.index_offset,
                    text,
                },
                Piece::Text(text) => DriverEvent::TextDelta {
                    index: text_index,
                    text,
                },
            })
            .collect())
    }

    pub fn push(&mut self, event: &SseEvent) -> Result<Vec<DriverEvent>> {
        if self.terminal {
            return Err(ProviderError::protocol("event after stream completion"));
        }
        if event.data.trim() == "[DONE]" {
            return self.complete();
        }
        let chunk: Value = serde_json::from_str(&event.data)
            .map_err(|_| ProviderError::protocol("stream contains invalid JSON"))?;
        if !chunk.is_object() {
            return Err(ProviderError::protocol("stream event is not an object"));
        }
        if chunk.get("error").is_some_and(|error| !error.is_null()) {
            return Err(ProviderError::in_stream(&chunk["error"]));
        }
        if let Some(usage) = chunk.get("usage").filter(|v| !v.is_null()) {
            self.usage = Some(parse_usage(usage));
        }
        let Some(choices) = chunk.get("choices").and_then(Value::as_array) else {
            return Ok(Vec::new());
        };
        if choices.is_empty() {
            return Ok(Vec::new());
        }
        if choices.len() != 1
            || choices[0]
                .get("index")
                .and_then(Value::as_u64)
                .is_some_and(|index| index != 0)
        {
            return Err(ProviderError::protocol("server returned multiple choices"));
        }
        let choice = &choices[0];
        let empty = json!({});
        let delta = choice
            .get("delta")
            .filter(|v| v.is_object())
            .unwrap_or(&empty);
        let (mut thought, content) = parts(delta.get("content"))?;
        if !thought.is_empty() {
            self.field = Some("content");
        }
        // The first of the two that says anything; one that is there but
        // empty is still where thinking goes back.
        for field in THOUGHTS {
            let Some(text) = delta.get(field).and_then(Value::as_str) else {
                continue;
            };
            if text.is_empty() {
                self.field = self.field.or(Some(field));
            } else {
                self.field = Some(field);
                thought.push_str(text);
                break;
            }
        }
        for detail in delta["reasoning_details"].as_array().into_iter().flatten() {
            self.detail(detail);
        }
        if let Some(text) = delta.get("encrypted_content").and_then(Value::as_str) {
            self.encrypted.push_str(text);
        }
        let calls = delta
            .get("tool_calls")
            .filter(|v| !v.is_null())
            .map(|calls| {
                calls
                    .as_array()
                    .ok_or_else(|| ProviderError::protocol("invalid tool delta"))
            })
            .transpose()?
            .filter(|calls| !calls.is_empty());
        if self.reason.is_some() && (!content.is_empty() || calls.is_some()) {
            return Err(ProviderError::protocol("content after finish reason"));
        }
        let mut events = Vec::new();
        if !thought.is_empty() {
            events.push(DriverEvent::ThinkingDelta {
                index: self.index_offset,
                text: thought,
            });
        }
        if !content.is_empty() {
            let pieces = self.splitter.push(&content);
            events.extend(self.events(pieces)?);
        }
        for part in calls.into_iter().flatten() {
            self.tool_delta(part)?;
        }
        if let Some(reason) = optional_string(choice, "finish_reason")?
            && !reason.is_empty()
        {
            self.reason = Some(reason.into());
        }
        Ok(events)
    }

    /// Adds a piece of OpenRouter's `reasoning_details`: they go back as one
    /// list, every piece in the order it came. The pieces of one text are
    /// put together; encrypted ones are whole already.
    fn detail(&mut self, piece: &Value) {
        let text = match piece["type"].as_str() {
            Some("reasoning.text") => "text",
            Some("reasoning.summary") => "summary",
            _ => "",
        };
        let same = |last: &&mut Value| {
            !text.is_empty()
                && last["type"] == piece["type"]
                && last["index"] == piece["index"]
                && (last["id"] == piece["id"] || last["id"].is_null() || piece["id"].is_null())
        };
        let Some(last) = self.details.last_mut().filter(same) else {
            if piece.is_object() {
                self.details.push(piece.clone());
            }
            return;
        };
        for (key, value) in piece.as_object().into_iter().flatten() {
            if value.is_null() {
                continue;
            }
            last[key] = match (last[key].as_str(), value.as_str()) {
                (Some(before), Some(more)) if key == text => format!("{before}{more}").into(),
                _ => value.clone(),
            };
        }
    }

    fn tool_delta(&mut self, part: &Value) -> Result<()> {
        let id = optional_string(part, "id")?.filter(|id| !id.is_empty());
        let index = part.get("index").and_then(Value::as_u64);
        let known = match (index.and_then(|index| self.at.get(&index)), id) {
            // Gemini has given several calls the same index: another id is
            // another call.
            (Some(&at), Some(id)) if self.calls[at].id.is_empty() || self.calls[at].id == id => {
                Some(at)
            }
            (Some(&at), None) => Some(at),
            // Some servers omit the index: an id names the call, otherwise
            // the fragment continues the last one.
            (_, Some(id)) => self.calls.iter().position(|call| call.id == id),
            (None, None) if index.is_none() => self.calls.len().checked_sub(1),
            (None, None) => None,
        };
        let at = known.unwrap_or_else(|| {
            self.calls.push(Call::default());
            self.calls.len() - 1
        });
        if let Some(index) = index {
            self.at.insert(index, at);
        }
        let call = &mut self.calls[at];
        if let Some(id) = id {
            call.id = id.into();
        }
        if let Some(extra) = part.get("extra_content").filter(|extra| extra.is_object()) {
            call.extra = Some(extra.clone());
        }
        if let Some(kind) = optional_string(part, "type")?
            && kind != "function"
        {
            return Err(ProviderError::protocol("unsupported tool type"));
        }
        if let Some(function) = part.get("function").filter(|v| !v.is_null()) {
            if !function.is_object() {
                return Err(ProviderError::protocol("invalid function delta"));
            }
            if let Some(name) = optional_string(function, "name")? {
                call.name.push_str(name);
            }
            match function.get("arguments") {
                None | Some(Value::Null) => {}
                Some(Value::String(arguments)) => call.arguments.push_str(arguments),
                // A whole object instead of JSON text.
                Some(arguments @ Value::Object(_)) => {
                    call.arguments.push_str(&arguments.to_string())
                }
                Some(_) => return Err(ProviderError::protocol("invalid tool arguments")),
            }
        }
        Ok(())
    }

    /// What has to go back with this answer, for [`give_back`].
    fn replay(&self, calls: &[ToolCall]) -> Option<ProviderReplay> {
        let mut item = self.whose.clone();
        if self.details.is_empty() {
            if let Some(field) = self.field {
                item["thinking"] = field.into();
            }
        } else {
            // OpenRouter's two fields say the same: the whole one goes back.
            item["reasoning_details"] = self.details.clone().into();
            if let Some(field) = self.field.filter(|field| *field != "reasoning") {
                item["thinking"] = field.into();
            }
        }
        if !self.encrypted.is_empty() {
            item["encrypted_content"] = self.encrypted.as_str().into();
        }
        for (call, sent) in self.calls.iter().zip(calls) {
            if let Some(extra) = &call.extra {
                item["extra_content"][&sent.id] = extra.clone();
            }
        }
        let owner = self.whose.as_object().map_or(0, |owner| owner.len());
        (item.as_object()?.len() > owner).then(|| ProviderReplay {
            provider: Provider::Local,
            items: vec![item],
            native_search: None,
            drop_thinking: false,
        })
    }

    fn complete(&mut self) -> Result<Vec<DriverEvent>> {
        let pieces = self.splitter.finish();
        let mut events = self.events(pieces)?;
        let reason = self
            .reason
            .as_deref()
            .ok_or_else(|| ProviderError::protocol("stream ended without finish reason"))?;
        match reason {
            "length" => return Err(ProviderError::cut()),
            // GLM's name for it, and Mistral's.
            "model_context_window_exceeded" | "model_length" => {
                return Err(ProviderError::too_long());
            }
            "content_filter" | "sensitive" => return Err(ProviderError::refused()),
            "network_error" | "insufficient_system_resource" | "aborted" | "error" => {
                return Err(ProviderError::service());
            }
            _ => {}
        }
        let has_tools = !self.calls.is_empty();
        // Older servers end a tool call with "stop".
        let finished = match reason {
            "stop" => true,
            "tool_calls" | "function_call" => has_tools,
            _ => false,
        };
        if !finished {
            return Err(ProviderError::protocol(
                "response was truncated or has inconsistent tool completion",
            ));
        }
        let mut ids = BTreeSet::new();
        let mut calls = Vec::new();
        for (index, call) in self.calls.iter().enumerate() {
            let name = call.name.trim();
            if name.is_empty() {
                return Err(ProviderError::protocol("tool call without a name"));
            }
            let mut id = call.id.trim().to_owned();
            // The runtime tells the calls of a whole run apart by their ids,
            // and some servers give none, or begin again with every answer.
            if id.is_empty() {
                id = format!("call_{}_{index}", self.round);
            } else if self.taken.contains(&id) {
                id = format!("{id}_{}", self.round);
            }
            if !ids.insert(id.clone()) {
                return Err(ProviderError::protocol("duplicate tool identity"));
            }
            let arguments: Value = if call.arguments.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(&call.arguments)
                    .map_err(|_| ProviderError::protocol("tool arguments are not valid JSON"))?
            };
            if !arguments.is_object() {
                return Err(ProviderError::protocol("tool arguments must be an object"));
            }
            calls.push(ToolCall {
                id,
                name: name.to_owned(),
                arguments,
            });
        }
        let replay = self.replay(&calls);
        events.extend(calls.into_iter().map(DriverEvent::ToolCall));
        events.push(DriverEvent::Usage(self.usage.unwrap_or_default()));
        events.extend(replay.map(|replay| DriverEvent::Replay { replay }));
        events.push(DriverEvent::Finish(if has_tools {
            FinishReason::Tools
        } else {
            FinishReason::Complete
        }));
        self.terminal = true;
        Ok(events)
    }

    /// Whether the server said why it ends, though not `[DONE]`: some of
    /// those people set up themselves close the connection instead.
    pub fn is_done(&self) -> bool {
        !self.terminal && self.reason.is_some()
    }

    pub fn finish(&self) -> Result<Option<Vec<Value>>> {
        if self.terminal {
            Ok(None)
        } else {
            Err(ProviderError::protocol("stream disconnected before [DONE]"))
        }
    }
}

/// The thinking and the words in a delta's `content`: a string, or Mistral's
/// parts (`{"type":"thinking","thinking":[{"type":"text",…}]}` and
/// `{"type":"text","text":…}`; what else it lists, such as a source, is
/// neither).
fn parts(content: Option<&Value>) -> Result<(String, String)> {
    let (mut thought, mut text) = (String::new(), String::new());
    match content {
        None | Some(Value::Null) => {}
        Some(Value::String(words)) => text.push_str(words),
        Some(Value::Array(parts)) => {
            for part in parts {
                match part["type"].as_str() {
                    Some("text") => text.push_str(part["text"].as_str().unwrap_or_default()),
                    Some("thinking") => match &part["thinking"] {
                        Value::String(words) => thought.push_str(words),
                        inner => inner
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|inner| inner["text"].as_str())
                            .for_each(|words| thought.push_str(words)),
                    },
                    _ => {}
                }
            }
        }
        Some(_) => return Err(ProviderError::protocol("invalid content")),
    }
    Ok((thought, text))
}

/// Servers report usage loosely or not at all; a missing count is 0.
fn parse_usage(value: &Value) -> Usage {
    let count = |path: &str| value.pointer(path).and_then(Value::as_u64);
    Usage {
        input_tokens: count("/prompt_tokens").unwrap_or(0),
        output_tokens: count("/completion_tokens").unwrap_or(0),
        cached_input_tokens: count("/prompt_tokens_details/cached_tokens")
            .or_else(|| count("/prompt_cache_hit_tokens"))
            .unwrap_or(0),
        cache_write_tokens: count("/prompt_tokens_details/cache_write_tokens").unwrap_or(0),
        reasoning_tokens: count("/completion_tokens_details/reasoning_tokens").unwrap_or(0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dr_agent::{
        ModelCapabilities, RequestPurpose, RunConfig, ThinkingLevel, ToolAccess, ToolDescriptor,
        ToolPolicy,
    };
    use dr_model::conversation::ConversationEntry;
    use std::sync::Arc;

    fn fresh() -> Decoder {
        Decoder::new(0, &base())
    }
    fn sse(value: Value) -> SseEvent {
        SseEvent {
            event: None,
            data: value.to_string(),
        }
    }
    fn done() -> SseEvent {
        SseEvent {
            event: None,
            data: "[DONE]".into(),
        }
    }
    fn delta(delta: Value, reason: Value) -> SseEvent {
        sse(json!({"choices":[{"index":0,"delta":delta,"finish_reason":reason}]}))
    }
    fn collect(events: &[DriverEvent]) -> (String, String) {
        let (mut text, mut thinking) = (String::new(), String::new());
        for event in events {
            match event {
                DriverEvent::TextDelta { index, text: t } => {
                    assert_eq!(*index, 1);
                    text.push_str(t);
                }
                DriverEvent::ThinkingDelta { index, text: t } => {
                    assert_eq!(*index, 0);
                    thinking.push_str(t);
                }
                _ => {}
            }
        }
        (text, thinking)
    }

    fn run(chunks: &[&str]) -> (String, String) {
        let mut decoder = fresh();
        let mut events = Vec::new();
        for chunk in chunks {
            events.extend(
                decoder
                    .push(&delta(json!({"content": chunk}), Value::Null))
                    .unwrap(),
            );
        }
        events.extend(decoder.push(&delta(json!({}), json!("stop"))).unwrap());
        events.extend(decoder.push(&done()).unwrap());
        assert!(matches!(
            events.last(),
            Some(DriverEvent::Finish(FinishReason::Complete))
        ));
        collect(&events)
    }

    #[test]
    fn inline_think_tags_become_thinking_across_any_chunk_boundary() {
        let whole = "\n<think>\nweigh the chapter\n</think>\n\nThe tide came in.";
        for size in 1..=whole.len() {
            let bytes: Vec<char> = whole.chars().collect();
            let chunks: Vec<String> = bytes.chunks(size).map(|c| c.iter().collect()).collect();
            let chunks: Vec<&str> = chunks.iter().map(String::as_str).collect();
            let (text, thinking) = run(&chunks);
            assert_eq!(text, "The tide came in.", "chunk size {size}");
            assert_eq!(thinking, "\nweigh the chapter\n", "chunk size {size}");
        }
        // A tag after visible text is just text; an unfinished tag stays text.
        assert_eq!(
            run(&["Use ", "<think>", " here"]),
            ("Use <think> here".into(), String::new())
        );
        assert_eq!(run(&["<thi"]), ("<thi".into(), String::new()));
        // An unclosed thought is still thinking, not answer.
        assert_eq!(
            run(&["<think>still", " going"]),
            (String::new(), "still going".into())
        );
        assert_eq!(held_back("abc</thi", CLOSE), 5);
        assert_eq!(held_back("abc", CLOSE), 0);
        assert_eq!(held_back("想<", CLOSE), 1);
    }

    #[test]
    fn reasoning_fields_and_usage_are_optional() {
        for field in ["reasoning_content", "reasoning"] {
            let mut decoder = fresh();
            let mut events = decoder
                .push(&delta(json!({field: "plan"}), Value::Null))
                .unwrap();
            events.extend(
                decoder
                    .push(&delta(json!({"content": "Done."}), json!("stop")))
                    .unwrap(),
            );
            events.extend(decoder.push(&done()).unwrap());
            assert_eq!(collect(&events), ("Done.".into(), "plan".into()));
            assert!(events.iter().any(|e| matches!(
                e,
                DriverEvent::Usage(usage) if *usage == Usage::default()
            )));
        }
        // Thinking inside the answer has no field to go back in.
        let mut decoder = fresh();
        decoder
            .push(&delta(
                json!({"content": "<think>plan</think>Done."}),
                json!("stop"),
            ))
            .unwrap();
        assert!(
            !decoder
                .push(&done())
                .unwrap()
                .iter()
                .any(|e| matches!(e, DriverEvent::Replay { .. }))
        );
        let mut decoder = fresh();
        decoder
            .push(&delta(json!({"content": "x"}), json!("stop")))
            .unwrap();
        decoder
            .push(&sse(
                json!({"choices":[],"usage":{"prompt_tokens":7,"completion_tokens":2}}),
            ))
            .unwrap();
        let events = decoder.push(&done()).unwrap();
        assert!(events.iter().any(|e| matches!(
            e,
            DriverEvent::Usage(usage) if usage.input_tokens == 7 && usage.output_tokens == 2
        )));
        for (usage, cached) in [
            (json!({"prompt_tokens_details":{"cached_tokens":5}}), 5),
            (json!({"prompt_cache_hit_tokens":4}), 4),
            (json!({"prompt_tokens_details":null}), 0),
        ] {
            assert_eq!(parse_usage(&usage).cached_input_tokens, cached, "{usage}");
        }
    }

    /// The answer in `chunks`, put into the conversation as the runtime does,
    /// then asked on: the assistant message of the next request, and what was
    /// shown.
    fn told_again(chunks: &[Value], reason: &str) -> (Value, String, String) {
        let mut decoder = fresh();
        let mut events = Vec::new();
        for chunk in chunks {
            events.extend(decoder.push(&delta(chunk.clone(), Value::Null)).unwrap());
        }
        events.extend(decoder.push(&delta(json!({}), json!(reason))).unwrap());
        events.extend(decoder.push(&done()).unwrap());
        let (text, thinking) = collect(&events);
        let mut message = AssistantMessage {
            complete: true,
            ..AssistantMessage::default()
        };
        if !thinking.is_empty() {
            message.blocks.push(ContentBlock::Thinking {
                index: 0,
                text: thinking.clone(),
                signature: None,
                replay: None,
            });
        }
        if !text.is_empty() {
            message.blocks.push(ContentBlock::Text {
                index: 1,
                text: text.clone(),
            });
        }
        let mut input = base();
        input.conversation.truncate(1);
        let mut results = Vec::new();
        for event in events {
            match event {
                DriverEvent::ToolCall(call) => {
                    results.push(ConversationEntry {
                        kind: ConversationEntryKind::ToolResult,
                        payload: json!({"call":call.id,"status":"success","output":"read"}),
                        ..input.conversation[0].clone()
                    });
                    message.blocks.push(ContentBlock::ToolCall { call });
                }
                DriverEvent::Replay { replay } => message.replay = Some(replay),
                _ => {}
            }
        }
        input.conversation.push(ConversationEntry {
            kind: ConversationEntryKind::Assistant,
            payload: serde_json::to_value(message).unwrap(),
            ..input.conversation[0].clone()
        });
        input.conversation.extend(results);
        let sent = request(&input, false).unwrap()["messages"][2].clone();
        // Refused, or for another model or another service, none of it goes.
        let plain = request(&input, true).unwrap()["messages"][2].clone();
        for other in ["model", "service"] {
            let mut input = input.clone();
            let route = &mut Arc::make_mut(&mut input.config).route;
            match other {
                "model" => route.model = "another".into(),
                _ => route.local.as_mut().unwrap().base_url = "https://api.example.com".into(),
            }
            assert_eq!(request(&input, false).unwrap()["messages"][2], plain);
        }
        for field in [
            "reasoning_content",
            "reasoning",
            "reasoning_details",
            "encrypted_content",
        ] {
            assert!(plain.get(field).is_none(), "{field}");
        }
        assert!(!plain.to_string().contains("extra_content"));
        assert!(!plain["content"].is_array());
        (sent, text, thinking)
    }

    const CALL: &str =
        r#"{"index":0,"id":"a","type":"function","function":{"name":"read","arguments":"{}"}}"#;
    fn call() -> Value {
        serde_json::from_str(CALL).unwrap()
    }

    #[test]
    fn thinking_goes_back_in_the_field_it_came_in() {
        for field in THOUGHTS {
            let (sent, _, thinking) = told_again(
                &[
                    json!({field: "I should "}),
                    json!({field: "read it."}),
                    json!({"tool_calls":[call()]}),
                ],
                "tool_calls",
            );
            assert_eq!(thinking, "I should read it.");
            assert_eq!(sent[field], "I should read it.");
            assert_eq!(sent["tool_calls"][0]["id"], "a");
            assert!(sent["content"].is_null());
        }
        // It called without thinking, though it has the field: DeepSeek
        // refuses the call without it.
        let (sent, _, _) = told_again(
            &[
                json!({"content":null,"reasoning_content":""}),
                json!({"tool_calls":[call()]}),
            ],
            "tool_calls",
        );
        assert_eq!(sent["reasoning_content"], "");
        // One that says the same in both.
        let (sent, _, thinking) = told_again(
            &[json!({"reasoning":"once","reasoning_content":"once","content":"Yes."})],
            "stop",
        );
        assert_eq!(thinking, "once");
        assert_eq!(sent["reasoning_content"], "once");
        assert!(sent.get("reasoning").is_none());
    }

    #[test]
    fn mistrals_parts_are_thinking_and_words_and_go_back_as_parts() {
        let (sent, text, thinking) = told_again(
            &[
                json!({"content":[{"type":"thinking","thinking":[{"type":"text","text":"I should "}]}]}),
                json!({"content":[{"type":"thinking","thinking":[{"type":"text","text":"read it."}]}]}),
                json!({"content":[{"type":"text","text":"Let me "},{"type":"reference","reference_ids":[1]}]}),
                json!({"content":"look."}),
                json!({"tool_calls":[call()]}),
            ],
            "tool_calls",
        );
        assert_eq!(
            (text.as_str(), thinking.as_str()),
            ("Let me look.", "I should read it.")
        );
        assert_eq!(
            sent["content"],
            json!([
                {"type":"thinking","thinking":[{"type":"text","text":"I should read it."}]},
                {"type":"text","text":"Let me look."},
            ])
        );
    }

    #[test]
    fn what_a_service_signs_or_encrypts_goes_back_untouched() {
        let (sent, _, _) = told_again(
            &[
                json!({"reasoning":"I ","reasoning_details":[{"type":"reasoning.text","text":"I ","id":null,"index":0,"signature":null}]}),
                json!({"reasoning":"think.","reasoning_details":[{"type":"reasoning.text","text":"think.","index":0}]}),
                json!({"reasoning_details":[{"type":"reasoning.text","signature":"signed","index":0}]}),
                json!({"reasoning_details":[{"type":"reasoning.encrypted","data":"opaque-1","index":1}]}),
                json!({"reasoning_details":[{"type":"reasoning.encrypted","data":"opaque-2","index":1}]}),
                json!({"tool_calls":[call()]}),
            ],
            "tool_calls",
        );
        assert_eq!(
            sent["reasoning_details"],
            json!([
                {"type":"reasoning.text","text":"I think.","id":null,"index":0,"signature":"signed"},
                {"type":"reasoning.encrypted","data":"opaque-1","index":1},
                {"type":"reasoning.encrypted","data":"opaque-2","index":1},
            ])
        );
        assert!(sent.get("reasoning").is_none());

        let (sent, _, _) = told_again(
            &[
                json!({"reasoning_content":"a summary","encrypted_content":"opa"}),
                json!({"encrypted_content":"que","tool_calls":[call()]}),
            ],
            "tool_calls",
        );
        assert_eq!(sent["encrypted_content"], "opaque");
        assert_eq!(sent["reasoning_content"], "a summary");

        // Gemini: the first of several calls has the signature, and all of
        // them may have the same index.
        let signature = json!({"google":{"thought_signature":"signed"}});
        let mut first = call();
        first["extra_content"] = signature.clone();
        let mut second = call();
        second["id"] = "b".into();
        let (sent, _, _) = told_again(
            &[
                json!({"tool_calls":[first]}),
                json!({"tool_calls":[second]}),
            ],
            "stop",
        );
        assert_eq!(sent["tool_calls"][0]["extra_content"], signature);
        assert_eq!(sent["tool_calls"][1]["id"], "b");
        assert!(sent["tool_calls"][1].get("extra_content").is_none());
    }

    /// The runtime ends a run in which two calls have one id.
    #[test]
    fn a_call_never_has_the_id_of_an_earlier_one() {
        let mut input = base();
        input.round = 2;
        let message = AssistantMessage {
            blocks: vec![ContentBlock::ToolCall {
                call: ToolCall {
                    id: "a".into(),
                    name: "read".into(),
                    arguments: json!({}),
                },
            }],
            complete: true,
            ..AssistantMessage::default()
        };
        input.conversation.push(ConversationEntry {
            kind: ConversationEntryKind::Assistant,
            payload: serde_json::to_value(message).unwrap(),
            ..input.conversation[0].clone()
        });
        for (sent, id) in [
            (json!("a"), "a_1_2"),
            (json!("b"), "b"),
            (Value::Null, "call_1_2_0"),
        ] {
            let mut decoder = Decoder::new(0, &input);
            let mut call = call();
            call["id"] = sent;
            decoder
                .push(&delta(json!({"tool_calls":[call]}), json!("tool_calls")))
                .unwrap();
            let events = decoder.push(&done()).unwrap();
            assert!(
                events
                    .iter()
                    .any(|e| matches!(e, DriverEvent::ToolCall(call) if call.id == id)),
                "{id}: {events:?}"
            );
        }
    }

    #[test]
    fn a_refusal_of_what_goes_back_is_told_from_any_other() {
        let body = |message: Value| json!({"messages":[{"role":"user","content":"x"}, message]});
        let refusal =
            r#"{"error":{"message":"'messages.1' : property 'reasoning' is unsupported"}}"#;
        let with = body(json!({"role":"assistant","content":"y","reasoning":"z"}));
        assert!(refuses_what_it_sent(&with, refusal));
        assert!(!refuses_what_it_sent(
            &with,
            r#"{"error":{"message":"model not found"}}"#
        ));
        assert!(!refuses_what_it_sent(
            &body(json!({"role":"assistant","content":"y"})),
            refusal
        ));
        assert!(refuses_what_it_sent(
            &body(
                json!({"role":"assistant","content":null,"tool_calls":[{"id":"a","extra_content":{}}]})
            ),
            "Unknown field extra_content"
        ));
        assert!(refuses_what_it_sent(
            &body(json!({"role":"assistant","content":[{"type":"thinking","thinking":[]}]})),
            "content must be a string"
        ));
    }

    #[test]
    fn how_an_answer_ended_says_whether_to_ask_again() {
        use dr_agent::ModelErrorCategory::*;
        for (reason, category, retryable) in [
            ("length", Length, false),
            ("model_context_window_exceeded", TooLong, false),
            ("model_length", TooLong, false),
            ("content_filter", Refused, false),
            ("sensitive", Refused, false),
            ("network_error", Service, true),
            ("error", Service, true),
            ("something_new", InvalidResponse, true),
        ] {
            let mut decoder = fresh();
            decoder
                .push(&delta(json!({"content":"half"}), json!(reason)))
                .unwrap();
            let error = decoder.push(&done()).unwrap_err();
            assert_eq!(
                (error.category, error.retryable),
                (category, retryable),
                "{reason}"
            );
        }
    }

    #[test]
    fn tool_calls_tolerate_missing_index_id_and_object_arguments() {
        let mut decoder = fresh();
        decoder
            .push(&delta(
                json!({"tool_calls":[
                    {"id":"a","type":"function","function":{"name":"read","arguments":"{\"n\":"}},
                ]}),
                Value::Null,
            ))
            .unwrap();
        // No index and no id: the fragment continues the last call.
        decoder
            .push(&delta(
                json!({"tool_calls":[{"function":{"arguments":"1}"}}]}),
                Value::Null,
            ))
            .unwrap();
        // No index but a new id: another call.
        decoder
            .push(&delta(
                json!({"tool_calls":[{"id":"b","function":{"name":"list","arguments":{"all":true}}}]}),
                Value::Null,
            ))
            .unwrap();
        // Ollama's older servers finish tool calls with "stop".
        decoder.push(&delta(json!({}), json!("stop"))).unwrap();
        let events = decoder.push(&done()).unwrap();
        let calls: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                DriverEvent::ToolCall(call) => Some(call.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(calls.len(), 2);
        assert_eq!(
            (calls[0].id.as_str(), calls[0].name.as_str()),
            ("a", "read")
        );
        assert_eq!(calls[0].arguments, json!({"n":1}));
        assert_eq!(
            (calls[1].id.as_str(), calls[1].name.as_str()),
            ("b", "list")
        );
        assert_eq!(calls[1].arguments, json!({"all":true}));
        assert!(matches!(
            events.last(),
            Some(DriverEvent::Finish(FinishReason::Tools))
        ));
        let mut decoder = fresh();
        decoder
            .push(&delta(
                json!({"tool_calls":[
                    {"index":0,"function":{"name":"read","arguments":""}},
                    {"index":1,"id":"b","function":{"name":"list","arguments":{"all":true}}},
                ]}),
                json!("tool_calls"),
            ))
            .unwrap();
        let events = decoder.push(&done()).unwrap();
        let calls: Vec<_> = events
            .iter()
            .filter_map(|e| match e {
                DriverEvent::ToolCall(call) => Some(call.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(calls[0].id, "call_1_2_0", "a missing id is made up, stably");
        assert_eq!(calls[0].arguments, json!({}));
        assert_eq!(calls[1].arguments, json!({"all":true}));
        assert!(matches!(
            events.last(),
            Some(DriverEvent::Finish(FinishReason::Tools))
        ));
    }

    #[test]
    fn truncation_errors_and_disconnects_fail_closed() {
        for (deltas, reason) in [
            (json!({"content":"none"}), json!("tool_calls")),
            (
                json!({"tool_calls":[{"index":0,"id":"a","function":{"name":"read","arguments":"{"}}]}),
                json!("tool_calls"),
            ),
            (
                json!({"tool_calls":[{"index":0,"id":"a","function":{"name":"read","arguments":"[]"}}]}),
                json!("tool_calls"),
            ),
            (
                json!({"tool_calls":[{"index":0,"id":"a","function":{"arguments":"{}"}}]}),
                json!("tool_calls"),
            ),
        ] {
            let mut decoder = fresh();
            decoder.push(&delta(deltas, reason)).unwrap();
            assert!(decoder.push(&done()).is_err());
        }
        for cut in [
            json!({"content":"cut"}),
            json!({"tool_calls":[{"index":0,"id":"a","function":{"name":"read","arguments":"{"}}]}),
        ] {
            let mut decoder = fresh();
            decoder.push(&delta(cut, json!("length"))).unwrap();
            let error = decoder.push(&done()).unwrap_err();
            assert_eq!(error.category, dr_agent::ModelErrorCategory::Length);
            assert!(!error.retryable);
        }
        let mut decoder = fresh();
        decoder
            .push(&delta(json!({"content":"no reason"}), Value::Null))
            .unwrap();
        assert!(!decoder.is_done());
        assert!(decoder.push(&done()).is_err());
        assert!(fresh().finish().is_err());
        assert!(
            fresh()
                .push(&sse(json!({"error":{"message":"model not found"}})))
                .is_err()
        );
        let mut decoder = fresh();
        decoder
            .push(&delta(json!({"content":"a"}), json!("stop")))
            .unwrap();
        assert!(
            decoder
                .push(&delta(json!({"content":"b"}), Value::Null))
                .is_err()
        );
    }

    fn base() -> DriverRequest {
        let mut config = RunConfig::new(Provider::Local, "qwen3:14b");
        config.route.local = Some(dr_agent::LocalRoute {
            server: "server".into(),
            base_url: "http://localhost:11434".into(),
            has_key: false,
        });
        config.system_prompt = "synthetic system".into();
        config.capabilities = Some(ModelCapabilities {
            context_window: Some(40_960),
            ..ModelCapabilities::default()
        });
        DriverRequest {
            purpose: RequestPurpose::Chat,
            config: Arc::new(config),
            session: "session".into(),
            turn: 1,
            round: 2,
            conversation: vec![
                ConversationEntry {
                    id: "session:1".into(),
                    session: "session".into(),
                    turn: 1,
                    kind: ConversationEntryKind::User,
                    payload: json!({"text":"synthetic request"}),
                },
                ConversationEntry {
                    id: "session:2".into(),
                    session: "session".into(),
                    turn: 1,
                    kind: ConversationEntryKind::Assistant,
                    payload: serde_json::to_value(AssistantMessage {
                        blocks: vec![
                            ContentBlock::Thinking {
                                index: 0,
                                text: "private plan".into(),
                                signature: None,
                                replay: None,
                            },
                            ContentBlock::ToolCall {
                                call: ToolCall {
                                    id: "call-1".into(),
                                    name: "read".into(),
                                    arguments: json!({}),
                                },
                            },
                        ],
                        complete: true,
                        ..AssistantMessage::default()
                    })
                    .unwrap(),
                },
                ConversationEntry {
                    id: "session:3".into(),
                    session: "session".into(),
                    turn: 1,
                    kind: ConversationEntryKind::ToolResult,
                    payload: json!({"call":"call-1","status":"success","output":{"n":1}}),
                },
            ],
            tools: vec![ToolDescriptor {
                name: "read".into(),
                revision: "v1".into(),
                description: "synthetic read".into(),
                input_schema: json!({"type":"object"}),
                access: ToolAccess::Read,
                policy: ToolPolicy::Local,
            }],
            images: Default::default(),
        }
    }

    #[test]
    fn request_has_no_deepseek_fields_and_no_unasked_output_limit() {
        let mut input = base();
        Arc::make_mut(&mut input.config).route.thinking = ThinkingLevel::High;
        let body = request(&input, false).unwrap();
        for absent in ["thinking", "reasoning_effort", "max_tokens", "tool_choice"] {
            assert!(body.get(absent).is_none(), "{absent}");
        }
        assert_eq!(body["model"], "qwen3:14b");
        assert_eq!(body["stream"], true);
        assert_eq!(body["tools"][0]["function"]["name"], "read");
        assert_eq!(body["messages"][0]["content"], "synthetic system");
        assert_eq!(body["messages"][2]["tool_calls"][0]["id"], "call-1");
        assert!(body["messages"][2]["content"].is_null());
        assert!(!body.to_string().contains("private plan"));
        assert_eq!(body["messages"][3]["role"], "tool");
        assert!(!body.to_string().contains("web_search"));
        Arc::make_mut(&mut input.config).max_output_tokens = Some(64);
        assert_eq!(request(&input, false).unwrap()["max_tokens"], 64);
    }
}

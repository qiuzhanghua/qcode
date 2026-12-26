//! Anthropic Messages API provider (streaming).
//!
//! Anthropic's wire format differs from OpenAI's chat-completions:
//!
//! - `system` is a top-level field, not a message;
//! - images use `source: {type: "base64", media_type, data}`;
//! - tool results are user messages with `tool_result` blocks;
//! - streaming uses `message_start` / `content_block_*` / `message_delta` /
//!   `message_stop` events, and tool arguments arrive as `input_json_delta`.
//!
//! The HTTP shell is the only part that needs a socket; request conversion and
//! the SSE mapper are pure and covered by recorded fixtures.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::StreamExt;
use qcode_core::event::{ContentBlock, Usage};
use qcode_core::provider::{
    Capabilities, CompletionRequest, EventStream, Message, Provider, ProviderError, Role,
    StopReason, StreamEvent,
};
use serde_json::{Value, json};
use tokio_stream::wrappers::ReceiverStream;
use tokio_util::sync::CancellationToken;

use crate::diagnose::parse_tool_arguments;
use crate::sse::{SseDecoder, SseEvent};

const ANTHROPIC_VERSION: &str = "2023-06-01";
const DEFAULT_MAX_TOKENS: u64 = 393_216;

#[derive(Clone)]
pub struct AnthropicConfig {
    /// Display name, e.g. `anthropic` or `claude`.
    pub name: String,
    /// Base URL, e.g. `https://api.anthropic.com` or a compatible gateway.
    pub base_url: String,
    pub api_key: Option<String>,
    /// Session egress proxy; `None` uses a direct connection (tests/offline).
    pub proxy_url: Option<String>,
    /// Deployment-level request headers (gateway auth, custom headers).
    /// Applied before the mandatory headers, so reserved names can never be
    /// overridden.
    pub headers: BTreeMap<String, String>,
    /// Whether this deployment's models accept image input. Anthropic's own
    /// models do; a gateway fronting something else may not, which is why this
    /// is configuration instead of a constant.
    pub images: bool,
    /// Default `max_tokens` for requests whose caller did not specify one. The
    /// model catalog's `max_tokens` feeds this, so a model that advertises a
    /// large output budget is not truncated at [`DEFAULT_MAX_TOKENS`].
    pub max_output_tokens: Option<u64>,
    /// Replay signed `thinking` blocks from earlier assistant messages. The
    /// signature binds a block to the exact history that produced it; a
    /// rejected replay is retried once without thinking blocks.
    pub replay_reasoning: bool,
}

impl std::fmt::Debug for AnthropicConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AnthropicConfig")
            .field("name", &self.name)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("proxy_url", &self.proxy_url)
            .field("images", &self.images)
            .field("max_output_tokens", &self.max_output_tokens)
            .field("replay_reasoning", &self.replay_reasoning)
            // Header *names* only: values may carry gateway secrets.
            .field("headers", &self.headers.keys().collect::<Vec<_>>())
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct AnthropicProvider {
    client: reqwest::Client,
    config: AnthropicConfig,
    replay_rejected: Arc<AtomicBool>,
}

impl AnthropicProvider {
    pub fn new(config: AnthropicConfig) -> Result<Self, ProviderError> {
        let mut builder = reqwest::Client::builder().connect_timeout(Duration::from_secs(10));
        if let Some(proxy) = &config.proxy_url {
            let proxy = reqwest::Proxy::all(proxy)
                .map_err(|err| ProviderError::Network(err.to_string()))?;
            builder = builder.proxy(proxy).no_proxy();
        }
        let client = builder
            .build()
            .map_err(|err| ProviderError::Network(err.to_string()))?;
        Ok(Self {
            client,
            config,
            replay_rejected: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn config(&self) -> &AnthropicConfig {
        &self.config
    }

    fn endpoint(&self) -> String {
        let base = self.config.base_url.trim_end_matches('/');
        if base.ends_with("/v1") {
            format!("{base}/messages")
        } else {
            format!("{base}/v1/messages")
        }
    }

    async fn send(
        &self,
        body: &Value,
        cancel: &CancellationToken,
    ) -> Result<reqwest::Response, ProviderError> {
        let mut builder = self.client.post(self.endpoint());
        // Deployment-level headers first; the mandatory headers below are
        // applied with replace semantics, so reserved names (authorization,
        // accept, content-type, anthropic-version, x-api-key) can never be
        // overridden by the config.
        for (name, value) in &self.config.headers {
            if let (Ok(name), Ok(value)) = (
                reqwest::header::HeaderName::try_from(name.as_str()),
                reqwest::header::HeaderValue::from_str(value),
            ) {
                builder = builder.header(name, value);
            }
        }
        let mut mandatory = reqwest::header::HeaderMap::new();
        mandatory.insert(
            reqwest::header::CONTENT_TYPE,
            reqwest::header::HeaderValue::from_static("application/json"),
        );
        mandatory.insert(
            reqwest::header::ACCEPT,
            reqwest::header::HeaderValue::from_static("text/event-stream"),
        );
        mandatory.insert(
            reqwest::header::HeaderName::from_static("anthropic-version"),
            reqwest::header::HeaderValue::from_static(ANTHROPIC_VERSION),
        );
        if let Some(key) = &self.config.api_key {
            // A key that cannot become a header value (pathological config)
            // sends no x-api-key rather than panicking.
            if let Ok(value) = reqwest::header::HeaderValue::from_str(key) {
                mandatory.insert(reqwest::header::HeaderName::from_static("x-api-key"), value);
            }
        }
        builder = builder.headers(mandatory).json(body);

        tokio::select! {
            _ = cancel.cancelled() => Err(ProviderError::Cancelled),
            result = builder.send() => result.map_err(|err| ProviderError::Network(err.to_string())),
        }
    }
}

#[async_trait]
impl Provider for AnthropicProvider {
    fn name(&self) -> &str {
        &self.config.name
    }

    fn capabilities(&self) -> Capabilities {
        Capabilities {
            tools: true,
            parallel_tools: true,
            streaming_tool_args: true,
            reasoning: true,
            prompt_cache: true,
            images: self.config.images,
            max_context: None,
            max_output: None,
        }
    }

    async fn stream(
        &self,
        request: CompletionRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError> {
        let replay_reasoning =
            self.config.replay_reasoning && !self.replay_rejected.load(Ordering::Relaxed);
        let (body, replayed) =
            build_body_inner(&request, self.config.max_output_tokens, replay_reasoning)?;
        let mut response = self.send(&body, &cancel).await?;
        // A thinking signature is only valid for the exact history that
        // produced it. If the endpoint rejects the replayed blocks, fall back
        // to plain history and stop replaying for the rest of this provider's
        // lifetime so stale signatures do not cost a failed round trip each turn.
        if replayed && response.status() == reqwest::StatusCode::BAD_REQUEST {
            self.replay_rejected.store(true, Ordering::Relaxed);
            let (fallback, _) = build_body_inner(&request, self.config.max_output_tokens, false)?;
            response = self.send(&fallback, &cancel).await?;
        }

        let status = response.status();
        if !status.is_success() {
            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok());
            let text = response.text().await.unwrap_or_default();
            return Err(map_status(status.as_u16(), &text, retry_after));
        }

        let (tx, rx) = tokio::sync::mpsc::channel(64);

        tokio::spawn(async move {
            let mut decoder = SseDecoder::new();
            let mut state = StreamState::default();
            let mut bytes = response.bytes_stream();
            let mut ended = false;

            loop {
                let chunk = tokio::select! {
                    _ = cancel.cancelled() => {
                        let _ = tx.send(Err(ProviderError::Cancelled)).await;
                        return;
                    }
                    next = bytes.next() => next,
                };

                let Some(chunk) = chunk else {
                    break;
                };
                let chunk = match chunk {
                    Ok(chunk) => chunk,
                    Err(err) => {
                        let _ = tx.send(Err(ProviderError::Network(err.to_string()))).await;
                        return;
                    }
                };

                for event in decoder.feed(&chunk) {
                    match process_event(&event, &mut state) {
                        Ok(events) => {
                            for event in events {
                                if matches!(event, StreamEvent::Ended { .. }) {
                                    ended = true;
                                }
                                if tx.send(Ok(event)).await.is_err() {
                                    return;
                                }
                            }
                        }
                        Err(err) => {
                            let _ = tx.send(Err(err)).await;
                            return;
                        }
                    }
                    if ended {
                        return;
                    }
                }
            }

            // EOF without `message_stop`: close the stream so the engine can
            // finish. A truncated tool call is reported as a protocol error.
            if !ended {
                match finish(&mut state) {
                    Ok(events) => {
                        for event in events {
                            if tx.send(Ok(event)).await.is_err() {
                                return;
                            }
                        }
                    }
                    Err(err) => {
                        let _ = tx.send(Err(err)).await;
                    }
                }
            }
        });

        Ok(Box::pin(ReceiverStream::new(rx)))
    }
}

#[derive(Debug, Default)]
struct StreamState {
    usage: Usage,
    stop_reason: Option<String>,
    /// Content-block index -> accumulated tool use.
    tools: BTreeMap<u64, ToolAccum>,
    usage_sent: bool,
}

#[derive(Debug, Default)]
struct ToolAccum {
    id: String,
    name: String,
    arguments: String,
}

#[cfg(test)]
fn build_body(
    request: &CompletionRequest,
    default_max_tokens: Option<u64>,
) -> Result<Value, ProviderError> {
    build_body_inner(request, default_max_tokens, true).map(|(body, _)| body)
}

/// Builds the request body and reports whether any signed thinking block was
/// replayed (so the transport can retry without it on a 400).
fn build_body_inner(
    request: &CompletionRequest,
    default_max_tokens: Option<u64>,
    replay_reasoning: bool,
) -> Result<(Value, bool), ProviderError> {
    let (messages, replayed) = convert_messages(&request.messages, replay_reasoning)?;
    let mut body = json!({
        "model": request.model,
        "max_tokens": request
            .max_output_tokens
            .or(default_max_tokens)
            .unwrap_or(DEFAULT_MAX_TOKENS),
        "messages": messages,
        "stream": true,
    });
    if !request.system.is_empty() {
        body["system"] = json!(request.system);
    }
    if !request.tools.is_empty() {
        body["tools"] = Value::Array(request.tools.iter().map(convert_tool).collect());
        body["tool_choice"] = json!({ "type": "auto" });
    }
    Ok((body, replayed))
}

/// Convert normalized messages into Anthropic's alternating-role shape.
///
/// Consecutive tool results are one user message with multiple `tool_result`
/// blocks; Anthropic rejects two user messages in a row.
fn convert_messages(
    messages: &[Message],
    replay_reasoning: bool,
) -> Result<(Vec<Value>, bool), ProviderError> {
    let mut out: Vec<Value> = Vec::new();
    let mut replayed = false;
    for message in messages {
        let (role, blocks) = convert_message(message, replay_reasoning, &mut replayed)?;
        if let Some(last) = out.last_mut()
            && last.get("role").and_then(Value::as_str) == Some(role)
            && let Some(existing) = last.get_mut("content").and_then(Value::as_array_mut)
        {
            existing.extend(blocks);
            continue;
        }
        out.push(json!({ "role": role, "content": blocks }));
    }
    Ok((out, replayed))
}

fn convert_message(
    message: &Message,
    replay_reasoning: bool,
    replayed: &mut bool,
) -> Result<(&'static str, Vec<Value>), ProviderError> {
    match message.role {
        Role::User => {
            let mut blocks = Vec::new();
            for block in &message.blocks {
                match block {
                    ContentBlock::Text { text } => {
                        if !text.is_empty() {
                            blocks.push(json!({ "type": "text", "text": text }));
                        }
                    }
                    ContentBlock::Image {
                        mime_type,
                        data_base64,
                    } => blocks.push(json!({
                        "type": "image",
                        "source": {
                            "type": "base64",
                            "media_type": mime_type,
                            "data": data_base64,
                        },
                    })),
                    // A user message carrying tool calls is not produced by the
                    // engine; ignore it instead of inventing a role.
                    ContentBlock::ToolCall { .. } | ContentBlock::Reasoning { .. } => {}
                }
            }
            Ok(("user", blocks))
        }
        Role::Assistant => {
            let mut thinking = Vec::new();
            let mut blocks = Vec::new();
            for block in &message.blocks {
                match block {
                    ContentBlock::Text { text } => {
                        if !text.is_empty() {
                            blocks.push(json!({ "type": "text", "text": text }));
                        }
                    }
                    ContentBlock::ToolCall {
                        call_id,
                        name,
                        arguments,
                    } => blocks.push(json!({
                        "type": "tool_use",
                        "id": call_id,
                        "name": name,
                        "input": arguments,
                    })),
                    // Only a block with a complete signature can be replayed;
                    // old logs and signature-less providers take the skip path.
                    ContentBlock::Reasoning { text, signature } => {
                        if let Some(signature) = signature.as_deref().filter(|sig| !sig.is_empty())
                            && !text.is_empty()
                            && replay_reasoning
                        {
                            thinking.push(json!({
                                "type": "thinking",
                                "thinking": text,
                                "signature": signature,
                            }));
                            *replayed = true;
                        }
                    }
                    ContentBlock::Image { .. } => {}
                }
            }
            // Anthropic requires thinking blocks before the rest of the
            // assistant turn.
            thinking.extend(blocks);
            Ok(("assistant", thinking))
        }
        Role::Tool => {
            let call_id = message.tool_call_id.as_deref().ok_or_else(|| {
                // i18n:keep 内部不变量：会话构造错了，不是用户能改的输入
                ProviderError::InvalidRequest("a tool message must carry tool_call_id".to_string())
            })?;
            let text = message
                .blocks
                .iter()
                .filter_map(|block| match block {
                    ContentBlock::Text { text } => Some(text.as_str()),
                    _ => None,
                })
                .collect::<String>();
            Ok((
                "user",
                vec![json!({
                    "type": "tool_result",
                    "tool_use_id": call_id,
                    "content": text,
                })],
            ))
        }
    }
}

fn convert_tool(tool: &qcode_core::provider::ToolSpec) -> Value {
    json!({
        "name": tool.name,
        "description": tool.description,
        "input_schema": tool.parameters,
    })
}

fn process_event(
    event: &SseEvent,
    state: &mut StreamState,
) -> Result<Vec<StreamEvent>, ProviderError> {
    let data = event.data.trim();
    if data.is_empty() {
        return Ok(Vec::new());
    }
    let value: Value = serde_json::from_str(data).map_err(|err| {
        // i18n:keep 线上协议诊断，读者是排障的人（ADR-0105 §5 同类）
        ProviderError::Protocol(format!("invalid chunk: {err}"))
    })?;
    let kind = event
        .event
        .as_deref()
        .or_else(|| value.get("type").and_then(Value::as_str))
        .unwrap_or("");

    match kind {
        "message_start" => {
            if let Some(usage) = value.pointer("/message/usage") {
                state.usage = merge_usage(&state.usage, usage);
            }
        }
        "content_block_start" => {
            let index = value.get("index").and_then(Value::as_u64).unwrap_or(0);
            let Some(block) = value.get("content_block") else {
                return Ok(Vec::new());
            };
            match block.get("type").and_then(Value::as_str) {
                Some("text") => {
                    if let Some(text) = block.get("text").and_then(Value::as_str)
                        && !text.is_empty()
                    {
                        return Ok(vec![StreamEvent::TextDelta(text.to_string())]);
                    }
                }
                Some("tool_use") => {
                    let id = block
                        .get("id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    let name = block
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string();
                    state.tools.insert(
                        index,
                        ToolAccum {
                            id,
                            name,
                            arguments: String::new(),
                        },
                    );
                }
                Some("thinking") => {
                    let mut out = Vec::new();
                    if let Some(text) = block.get("thinking").and_then(Value::as_str)
                        && !text.is_empty()
                    {
                        out.push(StreamEvent::ReasoningDelta(text.to_string()));
                    }
                    if let Some(signature) = block.get("signature").and_then(Value::as_str)
                        && !signature.is_empty()
                    {
                        out.push(StreamEvent::ReasoningSignature(signature.to_string()));
                    }
                    return Ok(out);
                }
                _ => {}
            }
        }
        "content_block_delta" => {
            let index = value.get("index").and_then(Value::as_u64).unwrap_or(0);
            let Some(delta) = value.get("delta") else {
                return Ok(Vec::new());
            };
            match delta.get("type").and_then(Value::as_str) {
                Some("text_delta") => {
                    if let Some(text) = delta.get("text").and_then(Value::as_str)
                        && !text.is_empty()
                    {
                        return Ok(vec![StreamEvent::TextDelta(text.to_string())]);
                    }
                }
                Some("thinking_delta") => {
                    if let Some(text) = delta.get("thinking").and_then(Value::as_str)
                        && !text.is_empty()
                    {
                        return Ok(vec![StreamEvent::ReasoningDelta(text.to_string())]);
                    }
                }
                Some("signature_delta") => {
                    if let Some(signature) = delta.get("signature").and_then(Value::as_str)
                        && !signature.is_empty()
                    {
                        return Ok(vec![StreamEvent::ReasoningSignature(signature.to_string())]);
                    }
                }
                Some("input_json_delta") => {
                    let partial = delta
                        .get("partial_json")
                        .and_then(Value::as_str)
                        .unwrap_or_default();
                    if let Some(tool) = state.tools.get_mut(&index) {
                        tool.arguments.push_str(partial);
                        return Ok(vec![StreamEvent::ToolCallDelta {
                            call_id: tool.id.clone(),
                            name: if tool.name.is_empty() {
                                None
                            } else {
                                Some(tool.name.clone())
                            },
                            arguments_delta: partial.to_string(),
                        }]);
                    }
                }
                _ => {}
            }
        }
        "content_block_stop" => {
            let index = value.get("index").and_then(Value::as_u64).unwrap_or(0);
            if let Some(tool) = state.tools.remove(&index) {
                return Ok(vec![emit_tool(tool)]);
            }
        }
        "message_delta" => {
            if let Some(usage) = value.get("usage") {
                state.usage = merge_usage(&state.usage, usage);
            }
            if let Some(reason) = value.pointer("/delta/stop_reason").and_then(Value::as_str) {
                state.stop_reason = Some(reason.to_string());
            }
            if !state.usage_sent {
                state.usage_sent = true;
                return Ok(vec![StreamEvent::Usage(state.usage.clone())]);
            }
        }
        "message_stop" => {
            let mut out = Vec::new();
            for (_, tool) in std::mem::take(&mut state.tools) {
                out.push(emit_tool(tool));
            }
            if !state.usage_sent {
                out.push(StreamEvent::Usage(state.usage.clone()));
            }
            out.push(StreamEvent::Ended {
                stop_reason: stop_reason(state.stop_reason.as_deref()),
            });
            return Ok(out);
        }
        "error" => {
            let message = value
                .pointer("/error/message")
                .and_then(Value::as_str)
                .unwrap_or("stream error");
            return Err(map_stream_error(
                // i18n:keep JSON Pointer（协议字段名）
                value.pointer("/error/type").and_then(Value::as_str),
                message,
            ));
        }
        // `ping` and unknown events are ignored for forward compatibility.
        _ => {}
    }

    Ok(Vec::new())
}

fn finish(state: &mut StreamState) -> Result<Vec<StreamEvent>, ProviderError> {
    let mut out = Vec::new();
    for (_, tool) in std::mem::take(&mut state.tools) {
        out.push(emit_tool(tool));
    }
    if !state.usage_sent {
        out.push(StreamEvent::Usage(state.usage.clone()));
    }
    out.push(StreamEvent::Ended {
        stop_reason: stop_reason(state.stop_reason.as_deref()),
    });
    Ok(out)
}

fn emit_tool(tool: ToolAccum) -> StreamEvent {
    // An empty `input` is a legitimate call with no arguments (`` `{}` ``).
    if tool.arguments.trim().is_empty() {
        return StreamEvent::ToolCallDone {
            call_id: tool.id,
            name: tool.name,
            arguments: json!({}),
        };
    }
    match parse_tool_arguments(&tool.name, &tool.arguments) {
        Ok(arguments) => StreamEvent::ToolCallDone {
            call_id: tool.id,
            name: tool.name,
            arguments,
        },
        // 同 openai_compat：参数写坏了交给引擎回工具错误，模型自己重发。
        Err(detail) => StreamEvent::ToolCallMalformed {
            call_id: tool.id,
            name: tool.name,
            detail,
        },
    }
}

fn merge_usage(current: &Usage, value: &Value) -> Usage {
    Usage {
        input_tokens: value
            .get("input_tokens")
            .and_then(Value::as_u64)
            .or(current.input_tokens),
        output_tokens: value
            .get("output_tokens")
            .and_then(Value::as_u64)
            .or(current.output_tokens),
        cache_read_tokens: value
            .get("cache_read_input_tokens")
            .and_then(Value::as_u64)
            .or(current.cache_read_tokens),
        cache_write_tokens: value
            .get("cache_creation_input_tokens")
            .and_then(Value::as_u64)
            .or(current.cache_write_tokens),
    }
}

fn stop_reason(reason: Option<&str>) -> StopReason {
    match reason {
        Some("tool_use") => StopReason::ToolUse,
        Some("max_tokens") => StopReason::MaxTokens,
        Some("stop_sequence") => StopReason::StopSequence,
        _ => StopReason::EndTurn,
    }
}

fn map_stream_error(kind: Option<&str>, message: &str) -> ProviderError {
    match kind {
        Some("authentication_error") | Some("permission_error") => {
            ProviderError::Auth(message.to_string())
        }
        Some("rate_limit_error") => ProviderError::RateLimit {
            retry_after_secs: None,
            detail: message.to_string(),
        },
        Some("invalid_request_error") => ProviderError::InvalidRequest(message.to_string()),
        _ => ProviderError::Server(message.to_string()),
    }
}

fn map_status(status: u16, body: &str, retry_after: Option<u64>) -> ProviderError {
    match status {
        401 | 403 => ProviderError::Auth(body.to_string()),
        429 => ProviderError::RateLimit {
            retry_after_secs: retry_after,
            detail: body.to_string(),
        },
        400 if body.contains("context")
            || body.contains("too many tokens")
            || body.contains("maximum") =>
        {
            ProviderError::ContextOverflow
        }
        400 | 422 => ProviderError::InvalidRequest(body.to_string()),
        500..=599 => ProviderError::Server(body.to_string()),
        _ => ProviderError::Protocol(format!("unexpected status {status}: {body}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect(sse: &str) -> Vec<StreamEvent> {
        let mut decoder = SseDecoder::new();
        let mut state = StreamState::default();
        let mut out = Vec::new();
        for event in decoder.feed(sse.as_bytes()) {
            out.extend(process_event(&event, &mut state).expect("chunk should parse"));
        }
        out
    }

    #[test]
    fn text_stream() {
        let events = collect(include_str!("../tests/fixtures/anthropic_text.sse"));
        let text: String = events
            .iter()
            .filter_map(|event| match event {
                StreamEvent::TextDelta(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(text, "Hello world");
        assert!(matches!(
            events.last(),
            Some(StreamEvent::Ended {
                stop_reason: StopReason::EndTurn
            })
        ));
        assert!(events.iter().any(|event| matches!(
            event,
            StreamEvent::Usage(Usage {
                input_tokens: Some(12),
                output_tokens: Some(3),
                ..
            })
        )));
    }

    #[test]
    fn tool_call_stream() {
        let events = collect(include_str!("../tests/fixtures/anthropic_tool_call.sse"));
        assert!(
            events
                .iter()
                .any(|event| matches!(event, StreamEvent::ToolCallDelta { .. })),
            "tool argument deltas must be surfaced"
        );
        let (name, arguments) = events
            .iter()
            .find_map(|event| match event {
                StreamEvent::ToolCallDone {
                    name, arguments, ..
                } => Some((name.clone(), arguments.clone())),
                _ => None,
            })
            .expect("a completed tool call");
        assert_eq!(name, "read_file");
        assert_eq!(arguments["path"], "src/main.rs");
        assert!(matches!(
            events.last(),
            Some(StreamEvent::Ended {
                stop_reason: StopReason::ToolUse
            })
        ));
    }

    #[test]
    fn image_and_system_are_converted_to_anthropic_blocks() {
        let request = CompletionRequest {
            model: "claude-test".to_string(),
            system: "be concise".to_string(),
            messages: vec![Message {
                role: Role::User,
                blocks: vec![
                    ContentBlock::Text {
                        text: "look".to_string(),
                    },
                    ContentBlock::Image {
                        mime_type: "image/png".to_string(),
                        data_base64: "aGk=".to_string(),
                    },
                ],
                tool_call_id: None,
            }],
            tools: Vec::new(),
            max_output_tokens: None,
        };
        let body = build_body(&request, None).expect("body");
        assert_eq!(body["system"], "be concise");
        assert_eq!(body["max_tokens"], DEFAULT_MAX_TOKENS);
        assert_eq!(body["messages"][0]["content"][1]["type"], "image");
        assert_eq!(
            body["messages"][0]["content"][1]["source"]["media_type"],
            "image/png"
        );
    }

    #[test]
    fn tool_results_are_user_messages_with_tool_result_blocks() {
        let request = CompletionRequest {
            model: "claude-test".to_string(),
            system: String::new(),
            messages: vec![
                Message {
                    role: Role::Assistant,
                    blocks: vec![ContentBlock::ToolCall {
                        call_id: "toolu_1".to_string(),
                        name: "read_file".to_string(),
                        arguments: json!({"path": "a"}),
                    }],
                    tool_call_id: None,
                },
                Message {
                    role: Role::Tool,
                    blocks: vec![ContentBlock::Text {
                        text: "contents".to_string(),
                    }],
                    tool_call_id: Some("toolu_1".to_string()),
                },
            ],
            tools: Vec::new(),
            max_output_tokens: Some(100),
        };
        let body = build_body(&request, None).expect("body");
        assert_eq!(body["messages"][0]["content"][0]["type"], "tool_use");
        assert_eq!(body["messages"][1]["role"], "user");
        assert_eq!(body["messages"][1]["content"][0]["type"], "tool_result");
        assert_eq!(body["messages"][1]["content"][0]["tool_use_id"], "toolu_1");
        assert_eq!(body["max_tokens"], 100);
    }

    #[test]
    fn parallel_tool_results_share_one_user_message() {
        let request = CompletionRequest {
            model: "claude-test".to_string(),
            system: String::new(),
            messages: vec![
                Message {
                    role: Role::Assistant,
                    blocks: vec![
                        ContentBlock::ToolCall {
                            call_id: "toolu_1".to_string(),
                            name: "read_file".to_string(),
                            arguments: json!({"path": "a"}),
                        },
                        ContentBlock::ToolCall {
                            call_id: "toolu_2".to_string(),
                            name: "read_file".to_string(),
                            arguments: json!({"path": "b"}),
                        },
                    ],
                    tool_call_id: None,
                },
                Message {
                    role: Role::Tool,
                    blocks: vec![ContentBlock::Text {
                        text: "a".to_string(),
                    }],
                    tool_call_id: Some("toolu_1".to_string()),
                },
                Message {
                    role: Role::Tool,
                    blocks: vec![ContentBlock::Text {
                        text: "b".to_string(),
                    }],
                    tool_call_id: Some("toolu_2".to_string()),
                },
            ],
            tools: Vec::new(),
            max_output_tokens: None,
        };
        let body = build_body(&request, None).expect("body");
        assert_eq!(body["messages"].as_array().expect("messages").len(), 2);
        assert_eq!(body["messages"][1]["role"], "user");
        let results = body["messages"][1]["content"]
            .as_array()
            .expect("tool results");
        assert_eq!(results.len(), 2);
        assert_eq!(results[0]["tool_use_id"], "toolu_1");
        assert_eq!(results[1]["tool_use_id"], "toolu_2");
    }

    #[test]
    fn thinking_stream_keeps_signature_in_order() {
        let sse = concat!(
            "event: content_block_start\n",
            "data: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"thinking\",\"thinking\":\"\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"let me check\"}}\n\n",
            "event: content_block_delta\n",
            "data: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"signature_delta\",\"signature\":\"sig-abc\"}}\n\n",
            "event: content_block_stop\n",
            "data: {\"type\":\"content_block_stop\",\"index\":0}\n\n",
        );
        let events = collect(sse);
        let reasoning: String = events
            .iter()
            .filter_map(|event| match event {
                StreamEvent::ReasoningDelta(text) => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(reasoning, "let me check");
        let signature = events.iter().find_map(|event| match event {
            StreamEvent::ReasoningSignature(sig) => Some(sig.as_str()),
            _ => None,
        });
        assert_eq!(signature, Some("sig-abc"));
    }

    fn assistant_with_reasoning(signature: Option<&str>) -> Message {
        Message {
            role: Role::Assistant,
            blocks: vec![
                ContentBlock::Reasoning {
                    text: "thought".to_string(),
                    signature: signature.map(str::to_string),
                },
                ContentBlock::ToolCall {
                    call_id: "toolu_1".to_string(),
                    name: "read_file".to_string(),
                    arguments: json!({"path": "a"}),
                },
            ],
            tool_call_id: None,
        }
    }

    #[test]
    fn signed_thinking_is_replayed_before_tool_use() {
        let request = CompletionRequest {
            model: "claude-test".to_string(),
            system: String::new(),
            messages: vec![assistant_with_reasoning(Some("sig-abc"))],
            tools: Vec::new(),
            max_output_tokens: None,
        };
        let body = build_body(&request, None).expect("body");
        let content = body["messages"][0]["content"].as_array().expect("blocks");
        assert_eq!(content[0]["type"], "thinking");
        assert_eq!(content[0]["thinking"], "thought");
        assert_eq!(content[0]["signature"], "sig-abc");
        assert_eq!(content[1]["type"], "tool_use");
    }

    #[test]
    fn unsigned_thinking_is_not_replayed() {
        let request = CompletionRequest {
            model: "claude-test".to_string(),
            system: String::new(),
            messages: vec![assistant_with_reasoning(None)],
            tools: Vec::new(),
            max_output_tokens: None,
        };
        let body = build_body(&request, None).expect("body");
        let content = body["messages"][0]["content"].as_array().expect("blocks");
        assert_eq!(content.len(), 1);
        assert_eq!(content[0]["type"], "tool_use");
    }

    #[test]
    fn replay_can_be_disabled() {
        let request = CompletionRequest {
            model: "claude-test".to_string(),
            system: String::new(),
            messages: vec![assistant_with_reasoning(Some("sig-abc"))],
            tools: Vec::new(),
            max_output_tokens: None,
        };
        let (body, replayed) = build_body_inner(&request, None, false).expect("body");
        assert!(!replayed);
        let content = body["messages"][0]["content"].as_array().expect("blocks");
        assert_eq!(content.len(), 1);
        assert_eq!(content[0]["type"], "tool_use");
    }

    #[test]
    fn endpoint_does_not_double_v1() {
        let config = AnthropicConfig {
            name: "anthropic".to_string(),
            base_url: "https://api.anthropic.com/v1/".to_string(),
            api_key: None,
            proxy_url: None,
            headers: Default::default(),
            images: true,
            max_output_tokens: None,
            replay_reasoning: true,
        };
        let provider = AnthropicProvider::new(config).expect("provider");
        assert_eq!(provider.endpoint(), "https://api.anthropic.com/v1/messages");
    }

    #[test]
    fn debug_redacts_api_key() {
        let config = AnthropicConfig {
            name: "test".to_string(),
            base_url: "https://example.com".to_string(),
            api_key: Some("sk-ant-secret".to_string()),
            proxy_url: None,
            headers: Default::default(),
            images: true,
            max_output_tokens: None,
            replay_reasoning: true,
        };
        let debug = format!("{config:?}");
        assert!(!debug.contains("sk-ant-secret"));
        assert!(debug.contains("<redacted>"));
    }

    #[test]
    fn status_mapping() {
        assert!(matches!(map_status(401, "", None), ProviderError::Auth(_)));
        assert!(matches!(
            map_status(429, "", Some(3)),
            ProviderError::RateLimit {
                retry_after_secs: Some(3),
                ..
            }
        ));
        assert!(matches!(
            map_status(400, "too many tokens", None),
            ProviderError::ContextOverflow
        ));
        assert!(matches!(
            map_status(529, "", None),
            ProviderError::Server(_)
        ));
    }
}

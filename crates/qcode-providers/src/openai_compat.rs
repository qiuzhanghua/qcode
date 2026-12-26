//! OpenAI-compatible chat-completions provider (streaming).
//!
//! Covers OpenAI, DeepSeek, Ollama, vLLM and anything else that speaks the same
//! wire format. The SSE decoder and the chunk mapper are pure and covered by
//! recorded fixtures; only the HTTP shell needs a socket.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use futures_util::StreamExt;
use qcode_core::event::{ContentBlock, Usage};
use qcode_core::provider::{
    Capabilities, CompletionRequest, EventStream, Message, Provider, ProviderError, Role,
    StopReason, StreamEvent, ToolSpec,
};
use serde_json::{Value, json};
use tokio_stream::wrappers::ReceiverStream;
use tokio_util::sync::CancellationToken;

use crate::diagnose::parse_tool_arguments;
use crate::sse::{SseDecoder, SseEvent};

const DEFAULT_MAX_TOKENS: u64 = 393_216;

#[derive(Clone)]
pub struct OpenAiCompatConfig {
    /// Display name, e.g. `openai` / `deepseek` / `ollama`.
    pub name: String,
    /// Base URL including the version segment, e.g. `https://api.openai.com/v1`.
    pub base_url: String,
    pub api_key: Option<String>,
    /// Ask for a final usage chunk via `stream_options.include_usage`.
    pub stream_usage: bool,
    /// Session egress proxy; `None` uses a direct connection (tests/offline).
    pub proxy_url: Option<String>,
    /// Provider-specific body fields, merged last so they can override the
    /// defaults. MiniMax uses this for `reasoning_split`, which moves the
    /// thinking text into `reasoning_content` instead of inline `<think>` tags.
    pub extra_body: serde_json::Map<String, serde_json::Value>,
    /// Deployment-level request headers (gateway auth, custom headers).
    /// Applied before the mandatory headers, so reserved names like
    /// `authorization` and `content-type` can never be overridden.
    pub headers: BTreeMap<String, String>,
    /// Whether this deployment's models accept image input.
    ///
    /// Not a constant of the protocol: Chat Completions carries images as
    /// `image_url` parts, and whether the model behind the endpoint looks at
    /// them is the deployment's business. It lives here (rather than being
    /// hardcoded `false`) because `false` made the engine replace every
    /// picture with a placeholder *before* sending, so a vision model never
    /// got the chance to answer.
    pub images: bool,
    /// Default `max_tokens` for requests whose caller did not specify one. The
    /// model catalog's `max_tokens` feeds this; absent, [`DEFAULT_MAX_TOKENS`]
    /// applies so the gateway's own (often much smaller) default never
    /// truncates a long tool call.
    pub max_output_tokens: Option<u64>,
    /// Echo earlier assistant reasoning back as `reasoning_content`. Some
    /// compatible endpoints (DeepSeek among them) reject history that carries
    /// the field; a 400 disables replay for the rest of the provider's lifetime.
    pub replay_reasoning: bool,
}

impl std::fmt::Debug for OpenAiCompatConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OpenAiCompatConfig")
            .field("name", &self.name)
            .field("base_url", &self.base_url)
            .field("api_key", &self.api_key.as_ref().map(|_| "<redacted>"))
            .field("stream_usage", &self.stream_usage)
            .field("images", &self.images)
            .field("max_output_tokens", &self.max_output_tokens)
            .field("replay_reasoning", &self.replay_reasoning)
            .field("proxy_url", &self.proxy_url)
            // Header *names* only: values may carry gateway secrets.
            .field("headers", &self.headers.keys().collect::<Vec<_>>())
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct OpenAiCompatProvider {
    client: reqwest::Client,
    config: OpenAiCompatConfig,
    replay_rejected: Arc<AtomicBool>,
}

impl OpenAiCompatProvider {
    pub fn new(config: OpenAiCompatConfig) -> Result<Self, ProviderError> {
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

    /// Shares the "this endpoint rejected replayed reasoning" flag with a
    /// wrapper that rebuilds the adapter per request (Tj / OAuth2).
    pub(crate) fn with_replay_state(mut self, replay_rejected: Arc<AtomicBool>) -> Self {
        self.replay_rejected = replay_rejected;
        self
    }

    pub fn config(&self) -> &OpenAiCompatConfig {
        &self.config
    }

    fn endpoint(&self) -> String {
        format!(
            "{}/chat/completions",
            self.config.base_url.trim_end_matches('/')
        )
    }
}

#[async_trait]
impl Provider for OpenAiCompatProvider {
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
        let mut include_usage = self.config.stream_usage;
        // A gateway's own output ceiling, learned from a 400 like vLLM's
        // "max_tokens=393216 cannot be greater than max_model_len=262144".
        // The request is retried once with the reported value instead of
        // failing the turn: the default is only a guess, the gateway's is fact.
        let mut max_tokens_cap: Option<u64> = None;
        let mut replay_reasoning =
            self.config.replay_reasoning && !self.replay_rejected.load(Ordering::Relaxed);
        let response = loop {
            let mut body = build_body(
                &request,
                include_usage,
                &self.config.extra_body,
                self.config.max_output_tokens,
                replay_reasoning,
            )?;
            if let Some(cap) = max_tokens_cap
                && let Some(current) = body.get("max_tokens").and_then(Value::as_u64)
            {
                body["max_tokens"] = json!(current.min(cap));
            }
            let mut builder = self.client.post(self.endpoint());
            // Deployment-level headers first; the mandatory headers below are
            // applied with replace semantics, so reserved names (authorization,
            // accept, content-type) can never be overridden by the config.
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
            if let Some(key) = &self.config.api_key {
                // A key that cannot become a header value (pathological config)
                // sends no Authorization rather than panicking.
                if let Ok(value) = reqwest::header::HeaderValue::from_str(&format!("Bearer {key}"))
                {
                    mandatory.insert(reqwest::header::AUTHORIZATION, value);
                }
            }
            builder = builder.headers(mandatory).json(&body);

            let response = tokio::select! {
                _ = cancel.cancelled() => return Err(ProviderError::Cancelled),
                result = builder.send() => {
                    result.map_err(|err| ProviderError::Network(err.to_string()))?
                }
            };

            let status = response.status();
            if status.is_success() {
                break response;
            }

            let retry_after = response
                .headers()
                .get("retry-after")
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok());
            let text = response.text().await.unwrap_or_default();

            // Some endpoints reject replayed `reasoning_content`; retry once
            // with plain history instead of failing the turn.
            if status.as_u16() == 400 && replay_reasoning && request_has_reasoning(&request) {
                self.replay_rejected.store(true, Ordering::Relaxed);
                replay_reasoning = false;
                continue;
            }

            // Some OpenAI-compatible servers reject `stream_options`; retry
            // once without it instead of failing the whole turn.
            if status.as_u16() == 400 && include_usage && text.contains("stream_options") {
                include_usage = false;
                continue;
            }

            // vLLM-style gateways reject a max_tokens above the model's
            // max_model_len. The ceiling is only knowable from this 400, so
            // retry with it once; a second rejection falls through to the error.
            if status.as_u16() == 400
                && let Some(limit) = max_model_len_from_error(&text)
            {
                let current = body
                    .get("max_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(u64::MAX);
                if current > limit && max_tokens_cap != Some(limit) {
                    max_tokens_cap = Some(limit);
                    continue;
                }
            }

            return Err(map_status(status.as_u16(), &text, retry_after));
        };

        let (tx, rx) = tokio::sync::mpsc::channel(64);

        tokio::spawn(async move {
            let mut decoder = SseDecoder::new();
            let mut state = ChunkState::default();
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

            // EOF without `[DONE]`: close the stream so the engine can finish.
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
struct ChunkState {
    tool_calls: BTreeMap<u32, ToolCallAccum>,
    finish_reason: Option<String>,
}

#[derive(Debug, Default)]
struct ToolCallAccum {
    id: String,
    name: String,
    arguments: String,
}

fn build_body(
    request: &CompletionRequest,
    include_usage: bool,
    extra_body: &serde_json::Map<String, Value>,
    default_max_tokens: Option<u64>,
    replay_reasoning: bool,
) -> Result<Value, ProviderError> {
    let mut messages = vec![json!({
        "role": "system",
        "content": request.system,
    })];

    for message in &request.messages {
        messages.push(convert_message(message, replay_reasoning)?);
    }

    let mut body = json!({
        "model": request.model,
        "messages": messages,
        "stream": true,
    });

    if include_usage {
        body["stream_options"] = json!({ "include_usage": true });
    }

    if !request.tools.is_empty() {
        body["tools"] = Value::Array(request.tools.iter().map(convert_tool).collect());
        body["tool_choice"] = json!("auto");
    }
    body["max_tokens"] = json!(
        request
            .max_output_tokens
            .or(default_max_tokens)
            .unwrap_or(DEFAULT_MAX_TOKENS)
    );
    for (key, value) in extra_body {
        body[key] = value.clone();
    }

    Ok(body)
}

fn request_has_reasoning(request: &CompletionRequest) -> bool {
    request.messages.iter().any(|message| {
        message.role == Role::Assistant
            && message.blocks.iter().any(
                |block| matches!(block, ContentBlock::Reasoning { text, .. } if !text.is_empty()),
            )
    })
}

fn convert_message(message: &Message, replay_reasoning: bool) -> Result<Value, ProviderError> {
    let mut text = String::new();
    let mut reasoning = String::new();
    let mut tool_calls = Vec::new();
    let mut images = Vec::new();

    for block in &message.blocks {
        match block {
            ContentBlock::Text { text: content } => text.push_str(content),
            // Reasoning is only sent back when the deployment opts in; the
            // field name (`reasoning_content`) is what DeepSeek-compatible
            // gateways use for it.
            ContentBlock::Reasoning { text: content, .. } => {
                if replay_reasoning && message.role == Role::Assistant {
                    reasoning.push_str(content);
                }
            }
            // The OpenAI wire format wants a `content` array with typed parts
            // as soon as an image is involved. Text stays a plain string when
            // there is no image, which every compatible endpoint accepts.
            ContentBlock::Image {
                mime_type,
                data_base64,
            } => images.push(json!({
                "type": "image_url",
                "image_url": { "url": format!("data:{mime_type};base64,{data_base64}") },
            })),
            ContentBlock::ToolCall {
                call_id,
                name,
                arguments,
            } => tool_calls.push(json!({
                "id": call_id,
                "type": "function",
                "function": { "name": name, "arguments": arguments.to_string() },
            })),
        }
    }

    let role = match message.role {
        Role::User => "user",
        Role::Assistant => "assistant",
        Role::Tool => "tool",
    };
    let content = if images.is_empty() {
        json!(text)
    } else {
        let mut parts = Vec::new();
        if !text.is_empty() {
            parts.push(json!({ "type": "text", "text": text }));
        }
        parts.extend(images);
        Value::Array(parts)
    };
    let mut value = json!({ "role": role, "content": content });
    if let Some(call_id) = &message.tool_call_id {
        value["tool_call_id"] = json!(call_id);
    }
    if !tool_calls.is_empty() {
        value["tool_calls"] = Value::Array(tool_calls);
    }
    if !reasoning.is_empty() {
        value["reasoning_content"] = json!(reasoning);
    }
    Ok(value)
}

fn convert_tool(tool: &ToolSpec) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": tool.name,
            "description": tool.description,
            "parameters": tool.parameters,
        },
    })
}

fn process_event(
    event: &SseEvent,
    state: &mut ChunkState,
) -> Result<Vec<StreamEvent>, ProviderError> {
    let data = event.data.trim();
    if data.is_empty() {
        return Ok(Vec::new());
    }
    if data == "[DONE]" {
        let mut out = Vec::new();
        emit_tool_calls(state, &mut out)?;
        out.push(StreamEvent::Ended {
            stop_reason: stop_reason(state.finish_reason.as_deref()),
        });
        return Ok(out);
    }

    let value: Value = serde_json::from_str(data).map_err(|err| {
        // i18n:keep 线上协议诊断，读者是排障的人（ADR-0105 §5 同类）
        ProviderError::Protocol(format!("invalid chunk: {err}"))
    })?;

    if let Some(error) = value.get("error") {
        return Err(ProviderError::Server(error.to_string()));
    }

    let mut out = Vec::new();

    if let Some(usage) = value.get("usage").filter(|usage| !usage.is_null()) {
        out.push(StreamEvent::Usage(parse_usage(usage)));
    }

    let Some(choice) = value.get("choices").and_then(|choices| choices.get(0)) else {
        return Ok(out);
    };
    let delta = choice.get("delta").cloned().unwrap_or(Value::Null);

    if let Some(text) = delta
        .get("content")
        .and_then(|value| value.as_str())
        .filter(|text| !text.is_empty())
    {
        out.push(StreamEvent::TextDelta(text.to_string()));
    }

    if let Some(text) = delta
        .get("reasoning_content")
        .or_else(|| delta.get("reasoning"))
        .and_then(|value| value.as_str())
        .filter(|text| !text.is_empty())
    {
        out.push(StreamEvent::ReasoningDelta(text.to_string()));
    }

    if let Some(calls) = delta.get("tool_calls").and_then(|value| value.as_array()) {
        for call in calls {
            let index = call
                .get("index")
                .and_then(|value| value.as_u64())
                .unwrap_or(0) as u32;
            let id = call
                .get("id")
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .to_string();
            let name = call
                .get("function")
                .and_then(|function| function.get("name"))
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .to_string();
            let arguments = call
                .get("function")
                .and_then(|function| function.get("arguments"))
                .and_then(|value| value.as_str())
                .unwrap_or_default()
                .to_string();

            let entry = state.tool_calls.entry(index).or_default();
            if !id.is_empty() {
                entry.id = id;
            }
            if !name.is_empty() {
                entry.name = name.clone();
            }
            entry.arguments.push_str(&arguments);

            out.push(StreamEvent::ToolCallDelta {
                call_id: entry.id.clone(),
                name: if name.is_empty() { None } else { Some(name) },
                arguments_delta: arguments,
            });
        }
    }

    if let Some(reason) = choice.get("finish_reason").and_then(|value| value.as_str()) {
        state.finish_reason = Some(reason.to_string());
    }

    Ok(out)
}

fn finish(state: &mut ChunkState) -> Result<Vec<StreamEvent>, ProviderError> {
    let mut out = Vec::new();
    emit_tool_calls(state, &mut out)?;
    out.push(StreamEvent::Ended {
        stop_reason: stop_reason(state.finish_reason.as_deref()),
    });
    Ok(out)
}

fn emit_tool_calls(
    state: &mut ChunkState,
    out: &mut Vec<StreamEvent>,
) -> Result<(), ProviderError> {
    for (_, call) in std::mem::take(&mut state.tool_calls) {
        match parse_tool_arguments(&call.name, &call.arguments) {
            Ok(arguments) => out.push(StreamEvent::ToolCallDone {
                call_id: call.id,
                name: call.name,
                arguments,
            }),
            // 模型写坏参数是它的小失误，不是这一轮的终点：发一个「参数不合法」
            // 的调用让引擎回工具错误，模型自己重发（见 diagnose 模块文档）。
            Err(detail) => out.push(StreamEvent::ToolCallMalformed {
                call_id: call.id,
                name: call.name,
                detail,
            }),
        }
    }
    Ok(())
}

fn stop_reason(finish_reason: Option<&str>) -> StopReason {
    match finish_reason {
        Some("tool_calls") | Some("function_call") => StopReason::ToolUse,
        Some("length") => StopReason::MaxTokens,
        _ => StopReason::EndTurn,
    }
}

fn parse_usage(value: &Value) -> Usage {
    Usage {
        input_tokens: value.get("prompt_tokens").and_then(|v| v.as_u64()),
        output_tokens: value.get("completion_tokens").and_then(|v| v.as_u64()),
        cache_read_tokens: value
            .get("prompt_tokens_details")
            .and_then(|details| details.get("cached_tokens"))
            .and_then(|v| v.as_u64()),
        cache_write_tokens: None,
    }
}

/// The model's context ceiling a gateway names in a rejected `max_tokens`:
/// vLLM answers `max_tokens=393216 cannot be greater than max_model_len=262144`.
fn max_model_len_from_error(body: &str) -> Option<u64> {
    let marker = "max_model_len=";
    let start = body.find(marker)? + marker.len();
    let digits: String = body[start..]
        .chars()
        .take_while(|character| character.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

fn map_status(status: u16, body: &str, retry_after: Option<u64>) -> ProviderError {
    match status {
        401 | 403 => ProviderError::Auth(body.to_string()),
        429 => ProviderError::RateLimit {
            retry_after_secs: retry_after,
            detail: body.to_string(),
        },
        400 if body.contains("context_length")
            || body.contains("context window")
            || body.contains("maximum context") =>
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

    #[test]
    fn an_image_turns_the_message_content_into_typed_parts() {
        let message = Message {
            role: Role::User,
            blocks: vec![
                ContentBlock::Text {
                    text: "what is this?".to_string(),
                },
                ContentBlock::Image {
                    mime_type: "image/png".to_string(),
                    data_base64: "aGk=".to_string(),
                },
            ],
            tool_call_id: None,
        };
        let value = convert_message(&message, false).expect("json");
        let parts = value["content"].as_array().expect("content array");
        assert_eq!(parts.len(), 2, "{value}");
        assert_eq!(parts[0]["type"], "text");
        assert_eq!(parts[0]["text"], "what is this?");
        assert_eq!(parts[1]["type"], "image_url");
        assert_eq!(parts[1]["image_url"]["url"], "data:image/png;base64,aGk=");
    }

    #[test]
    fn a_text_only_message_keeps_the_plain_string_content() {
        let message = Message {
            role: Role::User,
            blocks: vec![ContentBlock::Text {
                text: "plain".to_string(),
            }],
            tool_call_id: None,
        };
        let value = convert_message(&message, false).expect("json");
        assert_eq!(value["content"], "plain");
    }

    #[test]
    fn reasoning_is_replayed_only_when_enabled() {
        let message = Message {
            role: Role::Assistant,
            blocks: vec![
                ContentBlock::Reasoning {
                    text: "thought".to_string(),
                    signature: None,
                },
                ContentBlock::Text {
                    text: "answer".to_string(),
                },
            ],
            tool_call_id: None,
        };
        let without = convert_message(&message, false).expect("json");
        assert!(without.get("reasoning_content").is_none());
        assert_eq!(without["content"], "answer");

        let with = convert_message(&message, true).expect("json");
        assert_eq!(with["reasoning_content"], "thought");
        assert_eq!(with["content"], "answer");
    }

    fn collect(sse: &str) -> Vec<StreamEvent> {
        let mut decoder = SseDecoder::new();
        let mut state = ChunkState::default();
        let mut out = Vec::new();
        for event in decoder.feed(sse.as_bytes()) {
            out.extend(process_event(&event, &mut state).expect("chunk should parse"));
        }
        out
    }

    #[test]
    fn text_stream() {
        let events = collect(include_str!("../tests/fixtures/openai_text.sse"));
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
                input_tokens: Some(10),
                output_tokens: Some(2),
                ..
            })
        )));
    }

    #[test]
    fn tool_call_stream() {
        let events = collect(include_str!("../tests/fixtures/openai_tool_call.sse"));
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

    /// 一条 SSE 流：先给 name，再把 `raw` 整段当作一次 arguments delta 发出去。
    ///
    /// 用 `json!` 拼而不是手写字符串：模型给的参数本身就是 JSON 文本，手写要
    /// 两层转义，写错了测试就在测别的东西。
    fn tool_call_sse(name: &str, raw: &str) -> String {
        let open = json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":name,"arguments":""}}]},"finish_reason":null}]});
        let args = json!({"choices":[{"index":0,"delta":{"tool_calls":[{"index":0,"function":{"arguments": raw}}]},"finish_reason":null}]});
        let end = json!({"choices":[{"index":0,"delta":{},"finish_reason":"tool_calls"}]});
        format!("data: {open}\n\ndata: {args}\n\ndata: {end}\n\ndata: [DONE]\n\n")
    }

    /// 模型把多行脚本原样塞进 JSON 字符串（真的换行而不是 `\n`）：内容没写错，
    /// 只是写法不合法 —— 转义后照常执行，不打断这一轮。
    #[test]
    fn raw_newlines_inside_the_arguments_are_escaped_and_the_call_survives() {
        let script = "cat <<'PY'\nprint(1)\nPY";
        let raw = json!({"command": script, "timeout_secs": 300})
            .to_string()
            .replace(
                // 把合法的 `\n` 换回模型实际发出来的裸换行。
                "\\n", "\n",
            );
        assert!(raw.contains('\n') && !raw.contains("\\n"), "{raw}");

        let events = collect(&tool_call_sse("run_shell", &raw));
        let (name, arguments) = events
            .iter()
            .find_map(|event| match event {
                StreamEvent::ToolCallDone {
                    name, arguments, ..
                } => Some((name.clone(), arguments.clone())),
                _ => None,
            })
            .expect("the call must survive the repair");
        assert_eq!(name, "run_shell");
        assert_eq!(arguments["command"], script);
        assert_eq!(arguments["timeout_secs"], 300);
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, StreamEvent::ToolCallMalformed { .. })),
            "a payload the repair fixed must not be reported as malformed"
        );
    }

    /// 现场抄下来的那一次（2026-12-26 00:12）：字符串没闭合，尾部漏出了模型自己
    /// 的标记。**不能**补全 —— 补出来的 `command` 可能是半条命令。改成发一个
    /// 「参数不合法」的调用，让引擎回工具错误、模型自己重发。
    #[test]
    fn a_truncated_argument_payload_becomes_a_malformed_call_not_a_dead_turn() {
        let raw = r#"{"command": "ls", "timeout_secs": 300, "full_access</｜｜DSML｜｜ parameter>"#;
        let events = collect(&tool_call_sse("run_shell", raw));

        let detail = events
            .iter()
            .find_map(|event| match event {
                StreamEvent::ToolCallMalformed { name, detail, .. } if name == "run_shell" => {
                    Some(detail.clone())
                }
                _ => None,
            })
            .expect("a malformed call must be surfaced, not swallowed");
        assert!(detail.contains("not valid JSON"), "{detail}");
        assert!(
            !events
                .iter()
                .any(|event| matches!(event, StreamEvent::ToolCallDone { .. })),
            "a call with unparseable arguments must not be handed to a tool"
        );
        assert!(matches!(
            events.last(),
            Some(StreamEvent::Ended {
                stop_reason: StopReason::ToolUse
            })
        ));
    }

    #[test]
    fn a_max_model_len_400_reports_the_gateway_ceiling() {
        let text = r#"{"error":{"message":"max_tokens=393216 cannot be greater than max_model_len=262144. Please request fewer output tokens. (parameter=max_tokens, value=393216)","type":"BadRequestError","param":"max_tokens","code":400}}"#;
        assert_eq!(max_model_len_from_error(text), Some(262144));
        assert_eq!(
            max_model_len_from_error("maximum context length exceeded"),
            None
        );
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
            map_status(400, "maximum context length exceeded", None),
            ProviderError::ContextOverflow
        ));
        assert!(matches!(
            map_status(503, "", None),
            ProviderError::Server(_)
        ));
    }

    #[test]
    fn capabilities_carry_the_configured_image_support() {
        let base = |images| OpenAiCompatConfig {
            name: "deepseek".to_string(),
            base_url: "https://api.deepseek.com/v1".to_string(),
            api_key: Some("sk-test".to_string()),
            stream_usage: true,
            proxy_url: None,
            extra_body: Default::default(),
            headers: Default::default(),
            images,
            max_output_tokens: None,
            replay_reasoning: false,
        };
        // The engine asks the adapter, so the adapter has to answer from
        // configuration — a constant here is what made every vision model
        // report itself text-only.
        for images in [true, false] {
            let provider = OpenAiCompatProvider::new(base(images)).expect("provider");
            assert_eq!(provider.capabilities().images, images);
        }
    }

    #[test]
    fn debug_redacts_api_key() {
        let config = OpenAiCompatConfig {
            name: "test".to_string(),
            base_url: "https://example.com/v1".to_string(),
            api_key: Some("sk-secret-value".to_string()),
            stream_usage: true,
            proxy_url: None,
            extra_body: Default::default(),
            headers: Default::default(),
            images: false,
            max_output_tokens: None,
            replay_reasoning: false,
        };
        let debug = format!("{config:?}");
        assert!(!debug.contains("sk-secret-value"));
        assert!(debug.contains("<redacted>"));
    }
}

//! Provider port.
//!
//! `qcode-core` owns this trait; concrete providers live in `qcode-providers`.
//! The port is deliberately small: capabilities in, a stream of deltas out.
//! Approval, retries, budgets and persistence are the caller's job, not the
//! provider's.

use std::pin::Pin;

use async_trait::async_trait;
use futures_util::Stream;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio_util::sync::CancellationToken;

use crate::event::{ContentBlock, Usage};

pub type EventStream = Pin<Box<dyn Stream<Item = Result<StreamEvent, ProviderError>> + Send>>;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Capabilities {
    pub tools: bool,
    pub parallel_tools: bool,
    pub streaming_tool_args: bool,
    pub reasoning: bool,
    pub prompt_cache: bool,
    pub images: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_context: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_output: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct CompletionRequest {
    pub model: String,
    pub system: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolSpec>,
    pub max_output_tokens: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
    Tool,
}

#[derive(Debug, Clone)]
pub struct Message {
    pub role: Role,
    pub blocks: Vec<ContentBlock>,
    /// Set for `Role::Tool`: the tool call this message is answering.
    pub tool_call_id: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    Started,
    TextDelta(String),
    ReasoningDelta(String),
    /// Provider-issued signature for the reasoning block in progress (Anthropic
    /// `signature_delta`). Kept in the event log so a later request can replay
    /// the thinking block verbatim; providers without signatures never emit it.
    ReasoningSignature(String),
    ToolCallDelta {
        call_id: String,
        name: Option<String>,
        arguments_delta: String,
    },
    ToolCallDone {
        call_id: String,
        name: String,
        arguments: Value,
    },
    /// 模型给的 `arguments` 不是合法 JSON，连「把裸控制字符转义」这种自愈都救不
    /// 回来（典型：流在半条命令处断了，还漏出了模型自己的标记）。
    ///
    /// 这不是 `ProviderError`：模型写坏参数是它的小失误，整轮不该因此结束。引擎
    /// 把它记成一次工具调用并回一条工具错误，模型看到后自己重发。
    ToolCallMalformed {
        call_id: String,
        name: String,
        /// 解析失败的位置与原文片段，回给模型的那条错误里带上它。
        detail: String,
    },
    Usage(Usage),
    Ended {
        stop_reason: StopReason,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StopReason {
    EndTurn,
    ToolUse,
    MaxTokens,
    StopSequence,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProviderError {
    #[error("{}", qcode_i18n::trp("core.err.provider.auth", &[.0.as_str()]))]
    Auth(String),
    #[error("{}", qcode_i18n::trp("core.err.provider.rate_limit", &[.detail.as_str()]))]
    RateLimit {
        #[allow(dead_code)]
        retry_after_secs: Option<u64>,
        /// 服务端返回的原始内容（如「5 小时额度已用尽」），保留给界面展示
        /// 完整原因，光靠 "rate limited" 不说明问题。
        detail: String,
    },
    #[error("{}", qcode_i18n::tr("core.err.provider.context_overflow"))]
    ContextOverflow,
    #[error("{}", qcode_i18n::trp("core.err.provider.invalid_request", &[.0.as_str()]))]
    InvalidRequest(String),
    #[error("{}", qcode_i18n::trp("core.err.provider.server", &[.0.as_str()]))]
    Server(String),
    #[error("{}", qcode_i18n::trp("core.err.provider.network", &[.0.as_str()]))]
    Network(String),
    #[error("{}", qcode_i18n::tr("core.err.provider.cancelled"))]
    Cancelled,
    #[error("{}", qcode_i18n::trp("core.err.provider.protocol", &[.0.as_str()]))]
    Protocol(String),
}

#[async_trait]
pub trait Provider: Send + Sync {
    fn name(&self) -> &str;

    fn capabilities(&self) -> Capabilities;

    async fn stream(
        &self,
        request: CompletionRequest,
        cancel: CancellationToken,
    ) -> Result<EventStream, ProviderError>;
}

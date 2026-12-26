use super::*;

pub(crate) struct ToolCallBlock {
    pub(crate) call_id: String,
    pub(crate) name: String,
    pub(crate) arguments: Value,
}

/// 模型给的 `arguments` 不是合法 JSON 时，事件日志里记的参数占位。
///
/// `plan_call` 认这个键：直接回一条工具错误给模型（不审批、不看参数、不执行），
/// 模型看到后自己重发。占位而不是丢弃，是因为「assistant 的 tool_calls 必须各
/// 有一条 tool 结果跟着」——少一条，provider 会在之后每次请求都拒收这段历史。
pub(crate) const MALFORMED_ARGUMENTS_KEY: &str = "__qcode_invalid_arguments";

/// 把一条参数不合法的调用包成占位参数（值就是诊断串）。
pub(crate) fn malformed_arguments(detail: &str) -> Value {
    serde_json::json!({ MALFORMED_ARGUMENTS_KEY: detail })
}

pub(crate) struct Collected {
    pub(crate) blocks: Vec<ContentBlock>,
    pub(crate) usage: Usage,
    pub(crate) stop_reason: StopReason,
    pub(crate) cancelled: bool,
}

pub(crate) async fn collect_stream(
    provider: &dyn Provider,
    request: CompletionRequest,
    cancel: &CancellationToken,
    on_delta: Option<&DeltaSink>,
) -> Result<Collected, EngineError> {
    // SPEC §10: retry only before the first token. Five attempts with a 1 s
    // start and 8 s cap (≈23 s window) so transient network blips are absorbed
    // before the failure reaches the desktop; the final error still surfaces
    // only when every attempt has failed.
    const MAX_ATTEMPTS: u32 = 5;
    let mut attempt = 0;

    loop {
        attempt += 1;
        // `attempt > 1` marks a retried call: the attempt counter is bumped
        // before every provider call, so the second call onward follows at
        // least one failure.
        match collect_once(provider, request.clone(), cancel, on_delta, attempt > 1).await {
            Ok(collected) => return Ok(collected),
            Err(AttemptFailure::Fatal(error)) => return Err(error),
            Err(AttemptFailure::Provider { error, started }) => {
                if started || attempt >= MAX_ATTEMPTS || !is_retryable(&error) {
                    return Err(error.into());
                }

                let delay = retry_delay(attempt, &error);
                tracing::warn!(
                    attempt,
                    error = %error,
                    delay_ms = delay.as_millis(),
                    "provider failed before the first token; retrying"
                );
                // Transient UI signal only: the frontend shows the retry and a
                // countdown. Never enters the event log.
                if let Some(sink) = on_delta {
                    sink.emit(Delta::Retry {
                        attempt,
                        max_attempts: MAX_ATTEMPTS,
                        delay_ms: delay.as_millis() as u64,
                    });
                }
                tokio::select! {
                    biased;
                    _ = cancel.cancelled() => {
                        return Ok(Collected {
                            blocks: Vec::new(),
                            usage: Usage::default(),
                            stop_reason: StopReason::EndTurn,
                            cancelled: true,
                        });
                    }
                    _ = tokio::time::sleep(delay) => {}
                }
            }
        }
    }
}

pub(crate) enum AttemptFailure {
    /// The stream failed; `started` records whether any token was emitted.
    Provider { error: ProviderError, started: bool },
    /// Not retryable at this layer (e.g. a truncated stream).
    Fatal(EngineError),
}

pub(crate) fn is_retryable(error: &ProviderError) -> bool {
    matches!(
        error,
        ProviderError::RateLimit { .. } | ProviderError::Server(_) | ProviderError::Network(_)
    )
}

/// Exponential backoff with jitter, starting at 1 s and doubling up to an 8 s
/// cap: a first retry waits a full second (transient blips usually clear within
/// it), and the ~23 s total window across five attempts absorbs longer hiccups
/// before the failure reaches the desktop. `Retry-After` wins when the server
/// sent it (tests use zero to stay fast).
pub(crate) fn retry_delay(attempt: u32, error: &ProviderError) -> Duration {
    if let ProviderError::RateLimit {
        retry_after_secs: Some(seconds),
        ..
    } = error
    {
        return Duration::from_secs(*seconds);
    }

    let base = 1000u64.saturating_mul(1 << attempt.saturating_sub(1).min(3));
    let jitter = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| u64::from(duration.subsec_millis()))
        .unwrap_or(0)
        % (base / 2 + 1);
    Duration::from_millis(base + jitter)
}

pub(crate) async fn collect_once(
    provider: &dyn Provider,
    request: CompletionRequest,
    cancel: &CancellationToken,
    on_delta: Option<&DeltaSink>,
    retried: bool,
) -> Result<Collected, AttemptFailure> {
    let mut stream = match provider.stream(request, cancel.clone()).await {
        Ok(stream) => stream,
        // Providers check the token while opening the connection (DNS, TLS,
        // waiting for response headers), so cancellation can surface here
        // before a stream ever exists.
        Err(ProviderError::Cancelled) if cancel.is_cancelled() => {
            return Ok(Collected {
                blocks: Vec::new(),
                usage: Usage::default(),
                stop_reason: StopReason::EndTurn,
                cancelled: true,
            });
        }
        Err(error) => {
            return Err(AttemptFailure::Provider {
                error,
                started: false,
            });
        }
    };

    let mut text = String::new();
    let mut reasoning = String::new();
    let mut reasoning_signature = String::new();
    let mut tool_blocks = Vec::new();
    let mut usage = Usage::default();
    let mut stop_reason = StopReason::EndTurn;
    let mut ended = false;
    let mut cancelled = false;
    let mut started = false;

    loop {
        // `biased` makes cancellation win over a stream item that is ready in
        // the same poll, so Ctrl-C is never swallowed by a busy stream.
        let item = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                cancelled = true;
                break;
            }
            item = stream.next() => item,
        };

        let Some(item) = item else {
            break;
        };

        let was_started = started;
        match item {
            Ok(StreamEvent::TextDelta(delta)) => {
                started = true;
                if let Some(sink) = on_delta {
                    sink.emit(Delta::Text(delta.clone()));
                }
                text.push_str(&delta);
            }
            Ok(StreamEvent::ReasoningDelta(delta)) => {
                started = true;
                if let Some(sink) = on_delta {
                    sink.emit(Delta::Reasoning(delta.clone()));
                }
                reasoning.push_str(&delta);
            }
            Ok(StreamEvent::ReasoningSignature(signature)) => {
                started = true;
                reasoning_signature.push_str(&signature);
            }
            Ok(StreamEvent::ToolCallDelta { .. }) => {
                started = true;
            }
            Ok(StreamEvent::ToolCallDone {
                call_id,
                name,
                arguments,
            }) => {
                started = true;
                tool_blocks.push(ContentBlock::ToolCall {
                    call_id,
                    name,
                    arguments,
                });
            }
            // 模型写坏了参数：照样记成一次调用（占位参数），由 `plan_call` 回一条
            // 工具错误让模型自己重发。这里不能当 provider 错误 —— 那会把整轮结束掉。
            Ok(StreamEvent::ToolCallMalformed {
                call_id,
                name,
                detail,
            }) => {
                started = true;
                tool_blocks.push(ContentBlock::ToolCall {
                    call_id,
                    name,
                    arguments: malformed_arguments(&detail),
                });
            }
            Ok(StreamEvent::Usage(reported)) => usage = reported,
            Ok(StreamEvent::Ended {
                stop_reason: reason,
            }) => {
                stop_reason = reason;
                ended = true;
                break;
            }
            Ok(StreamEvent::Started) => {}
            // A provider that notices the token before we do reports Cancelled
            // instead of ending the stream; that is a cancellation, not a bug.
            Err(ProviderError::Cancelled) => {
                cancelled = true;
                break;
            }
            Err(error) => {
                return Err(AttemptFailure::Provider { error, started });
            }
        }

        // The retried call is alive: its first output arrived, so the retry
        // indicator no longer holds. A response that carries only tool calls or
        // a reasoning signature emits no `Text`/`Reasoning` delta, so the clear
        // cannot piggyback on one of those.
        if retried
            && !was_started
            && started
            && let Some(sink) = on_delta
        {
            sink.emit(Delta::RetryCleared);
        }
    }

    let mut blocks = Vec::new();
    if !reasoning.is_empty() {
        blocks.push(ContentBlock::Reasoning {
            text: reasoning,
            signature: (!reasoning_signature.is_empty()).then_some(reasoning_signature),
        });
    }
    if !text.is_empty() {
        blocks.push(ContentBlock::Text { text });
    }

    if cancelled {
        // Never surface half-streamed tool calls: their arguments may be
        // truncated, and executing them after a cancel is exactly wrong.
        return Ok(Collected {
            blocks,
            usage,
            stop_reason: StopReason::EndTurn,
            cancelled: true,
        });
    }

    if !ended {
        return Err(AttemptFailure::Fatal(EngineError::IncompleteStream));
    }

    blocks.extend(tool_blocks);
    Ok(Collected {
        blocks,
        usage,
        stop_reason,
        cancelled: false,
    })
}

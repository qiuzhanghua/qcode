use super::*;

/// A rootless task's turn-private shell directory, removed on drop.
pub(crate) struct TurnTemp(PathBuf);

impl Drop for TurnTemp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// How many consecutive rounds may repeat the exact same tool call before the
/// turn is stopped. Four catches a real loop before it burns many round trips
/// while still leaving room for deliberate retries.
pub(crate) const MAX_IDENTICAL_ROUNDS: u32 = 4;

/// Consecutive rounds where every call returned no matches, empty output or an
/// error before the engine injects a strategy reminder.
pub(crate) const REMINDER_STALL_ROUNDS: u32 = 3;

/// Consecutive stalled rounds after which the turn is stopped even when each
/// round used different arguments (the `grep` probing loop).
pub(crate) const MAX_STALLED_ROUNDS: u32 = 8;

/// Output budget the summarizer gets. Reasoning models spend this budget on
/// reasoning *first* and then stop with `MaxTokens`, so a small number here
/// produces an empty summary that looks like a broken compactor. 1024 was not
/// enough in practice (deepseek); the summary itself is a few hundred tokens.
pub(crate) const SUMMARY_MAX_OUTPUT_TOKENS: u64 = 4096;

/// 连续「输出被 max_tokens 截断且无正文/无工具调用」的轮数上限。截断续跑
/// 只针对 reasoning 烧光配额的偶发现象；连续多次仍无产出说明模型或配额
/// 有问题，超限即按现状收口，避免无限续跑。
pub(crate) const MAX_TRUNCATED_ROUNDS: u32 = 3;

/// 截断续跑时注入的继续指令（模型可见，不写进事件日志）：说明上次被截断、
/// 要求从断点继续，而不是重复已写的内容。
const TRUNCATED_CONTINUE: &str = "Your previous output was cut off by the output token limit \
                                  before it produced any text or tool call. Continue from where \
                                  you left off: give your answer or take the next action. Do not \
                                  repeat what you already wrote.";

/// What the user's client sends when it continues a paused turn. The marker
/// stays first so a log reader (and the model) can tell it from a real message;
/// the rest is the instruction, because the transcript above it carries the task
/// but not the "don't redo what is done" part.
pub const CONTINUE_PROMPT: &str = "[continue] Carry on with the plan above; do not redo what \
is already done, and do not call the same tools again. If the work is finished, state the \
conclusion directly.";

/// The instruction a paused turn's wrap-up sends: stop working, write the note.
/// The frontends all send this text, so the wording lives next to
/// [`CONTINUE_PROMPT`] instead of being retyped per UI (ADR-0060 §2.5).
pub const WRAP_UP_PROMPT: &str = "[wrap-up] Wrap up now: call no more tools, and summarise in \
at most 15 lines what this turn did, what it did not do, and what still needs a human.";

/// Fraction of a cost budget the loop may spend before it stops. The budget is
/// a wall, but a call that costs $0.40 cannot be un-placed once it is sent, so
/// the brake fires slightly early (ADR-0060 §2.2).
pub(crate) const COST_BRAKE_RATIO: f64 = 0.95;

/// Fraction of a cost budget at which the "close to the limit" hint fires.
///
/// The round-limit side is handled by the frontend's own alert card, so the
/// engine's hint is cost-only (ADR-0060 §2.3).
pub(crate) const BUDGET_HINT_RATIO: f64 = 0.75;

/// The instruction for the hand-off call: one tool-less response that says where
/// the turn stopped, so the next turn (or the user) can pick it up.
pub(crate) const HAND_OFF_PROMPT: &str = "You are about to stop: you have no budget left for \
     another step. Do not call tools. In at most 12 lines, write the hand-off for whoever \
     continues this task: done (what is done), left (what is left), next (the next \
     concrete action). Plain text, no preamble.";

/// Appended to the system prompt of a scheduled (unattended) turn. Mirrors dsh's
/// `never` approval-policy sentence: tell the model up front that no human is
/// watching and that anything needing approval is rejected, so it plans around
/// that instead of requesting escalation and stalling.
pub(crate) const SCHEDULED_HEADLESS_NOTICE: &str = "\n\n# Unattended scheduled run\n\n\
This turn was started by a scheduled task and no human is watching it. \
Approval prompts are unavailable: any action that would require approval is \
rejected automatically. Do not request sandbox escalation (do not set \
`sandbox_permissions`), do not ask the user questions, and complete the task \
using only actions that are allowed without approval. If you cannot proceed \
without approval, state exactly what needs a human instead of retrying.";

/// What the progress tracker wants the loop to do after a batch's results.
pub(crate) enum ProgressAction {
    Continue,
    /// Inject an ephemeral reminder into the next request (never logged).
    Remind(String),
    /// Stalled with no new information; stop the turn.
    Stop {
        tool: String,
        rounds: u32,
    },
}

/// Guards against a model that keeps asking for the same call or keeps probing
/// with different arguments that all fail to produce a result.
///
/// Two independent signals:
/// - consecutive identical round signatures, caught before the calls run;
/// - consecutive rounds where every call returned no matches, empty output or
///   an error, tracked from the results. Three such rounds add a reminder, and
///   eight stop the turn.
pub(crate) struct ProgressGuard {
    signature: Option<String>,
    repeats: u32,
    stalled_tool: Option<String>,
    stalled_rounds: u32,
    reminder_fired: bool,
}

impl ProgressGuard {
    pub(crate) fn new() -> Self {
        Self {
            signature: None,
            repeats: 0,
            stalled_tool: None,
            stalled_rounds: 0,
            reminder_fired: false,
        }
    }

    /// Returns the number of identical rounds if the limit was reached.
    pub(crate) fn observe(&mut self, signature: &str) -> Option<u32> {
        if self.signature.as_deref() == Some(signature) {
            self.repeats += 1;
            if self.repeats + 1 >= MAX_IDENTICAL_ROUNDS {
                return Some(self.repeats + 1);
            }
        } else {
            self.signature = Some(signature.to_string());
            self.repeats = 0;
        }
        None
    }

    /// Observes one executed batch. Any useful result resets the stall streak;
    /// a batch where every call was a zero-match/empty/failure counts toward it.
    pub(crate) fn observe_results(&mut self, outcomes: &[ToolOutcome]) -> ProgressAction {
        if outcomes.is_empty() {
            return ProgressAction::Continue;
        }
        if outcomes
            .iter()
            .any(|outcome| outcome.kind == ToolOutcomeKind::Ok)
        {
            self.stalled_tool = None;
            self.stalled_rounds = 0;
            self.reminder_fired = false;
            return ProgressAction::Continue;
        }
        let mut names: Vec<&str> = outcomes
            .iter()
            .map(|outcome| outcome.tool.as_str())
            .collect();
        names.sort_unstable();
        names.dedup();
        let tool = names.join("+");
        if self.stalled_tool.as_deref() == Some(tool.as_str()) {
            self.stalled_rounds += 1;
        } else {
            self.stalled_tool = Some(tool.clone());
            self.stalled_rounds = 1;
            self.reminder_fired = false;
        }
        if self.stalled_rounds >= MAX_STALLED_ROUNDS {
            return ProgressAction::Stop {
                tool,
                rounds: self.stalled_rounds,
            };
        }
        if self.stalled_rounds >= REMINDER_STALL_ROUNDS && !self.reminder_fired {
            self.reminder_fired = true;
            return ProgressAction::Remind(stall_reminder(&tool));
        }
        ProgressAction::Continue
    }
}

fn stall_reminder(tool: &str) -> String {
    if tool.split('+').all(|name| name == "grep" || name == "glob") {
        format!(
            "The last several `{tool}` calls returned no matches with different patterns. \
             Before retrying, verify the search root and ignore rules, simplify to a shorter \
             literal, or inspect the enclosing file/directory directly."
        )
    } else {
        format!(
            "The last several `{tool}` calls failed or returned no results. Stop retrying \
             the same approach: check the errors and paths, and switch to a different tool \
             or strategy."
        )
    }
}

/// One round's calls as a single comparable string.
pub(crate) fn call_signature(calls: &[ToolCallBlock]) -> String {
    let mut signature = String::new();
    for call in calls {
        signature.push_str(&call.name);
        signature.push(' ');
        signature.push_str(&call.arguments.to_string());
        signature.push('\n');
    }
    signature
}

/// 把运行中切换的权限预设写进事件日志，并同步内存里的任务快照（与
/// `SessionStore::set_access_preset` 的写穿规则一致）。调用方再把
/// `ToolContext` 对齐到更新后的 `task`。
fn apply_access_preset<F: FnMut(&Event)>(
    task: &mut crate::task::Task,
    writer: &mut SessionWriter<'_>,
    preset: crate::task::AccessPreset,
    on_event: &mut F,
) -> Result<(), StoreError> {
    if task.preset == preset {
        return Ok(());
    }
    let step = writer.step;
    writer.set_step(0);
    writer.append(
        EventKind::AccessPresetChanged(crate::event::AccessPresetChanged { preset }),
        on_event,
    )?;
    task.preset = preset;

    let mode = preset.approval_mode();
    if task.approval_mode != mode {
        task.approval_mode = mode;
        writer.append(
            EventKind::ApprovalModeChanged(crate::event::ApprovalModeChanged { mode }),
            on_event,
        )?;
    }
    if let Some(access) = preset.root_access()
        && !task.roots.is_empty()
        && task.roots.iter().any(|root| root.access != access)
    {
        for root in &mut task.roots {
            root.access = access;
        }
        writer.append(
            EventKind::RootsChanged(crate::event::RootsChanged {
                roots: task.roots.clone(),
            }),
            on_event,
        )?;
    }
    writer.set_step(step);
    Ok(())
}

pub async fn run_turn<F>(
    ctx: TurnContext<'_>,
    options: RunOptions<'_>,
    mut on_event: F,
) -> Result<RunOutcome, EngineError>
where
    F: FnMut(&Event),
{
    if options.max_cost_usd.is_some() && options.pricing.is_none() {
        return Err(EngineError::MissingPricing {
            model: options.model.to_string(),
        });
    }

    // The window number and the paused turn it continues are the engine's to
    // decide, from the log: a frontend that sends a stale or forged value must
    // not be able to claim a fresh budget (ADR-0060 §2.11).
    let mut events = ctx.store.load(options.session_id)?;
    let window_no = budget_window(&events);
    let continuation = options.continuation.clone().map(|mut continuation| {
        continuation.window = window_no + 1;
        continuation.turn = events.last().map(|event| event.turn).unwrap_or(0);
        continuation
    });

    // Bytes go to the store first, so the log entry below can name them and a
    // resumed turn can read them back (ADR-0061 §3).
    let attachment_store = qcode_attachments::AttachmentStore::open(ctx.store.root())?;
    let attachments = super::attachments::store_sources(&attachment_store, &options.attachments)?;

    let mut writer = SessionWriter::resume(ctx.store, options.session_id)?;
    writer.begin_turn(
        &options.input,
        continuation,
        &attachments,
        options.scheduled.clone(),
        options.goal_round,
        &mut on_event,
    )?;

    // ADR-0067 §5: the MCP tool table is re-read here, at the turn boundary, and
    // whatever comes back is used for the whole turn. Two reasons it is a
    // snapshot rather than a live view:
    //
    // * a table that moved between the request the model saw and the calls that
    //   request produced would let it name a tool it was shown and have the call
    //   arrive after the tool is gone;
    // * `ttlMs = 0` is a server saying "assume this is stale" — acting on that
    //   per round would mean a round trip before every model call.
    //
    // Sources that are still fresh answer from their own cache, so a session
    // with a `ttlMs = 5000` server makes one extra call per turn at most.
    let (tools, changed) = ctx.tools.refreshed().await;
    for diff in changed {
        writer.append(
            EventKind::McpToolsRefreshed(crate::event::McpToolsRefreshed {
                server: diff.server.clone(),
                added: diff.added.clone(),
                removed: diff.removed.clone(),
            }),
            &mut on_event,
        )?;
    }
    // Read before the shadowing below: the snapshot deliberately carries no
    // sources (so a refresh cannot recurse), which means it also carries no
    // `instructions`. Those come from the handshake and never change, so reading
    // them once per turn from the live registry is both correct and cheap.
    let mcp_prompts = ctx.tools.server_prompts();
    // Shadowing keeps the rest of the function reading the same way; the
    // snapshot lives as long as this borrow scope, which is the whole turn.
    let ctx = TurnContext {
        tools: &tools,
        ..ctx
    };
    events = ctx.store.load(options.session_id)?;
    let mut messages = history::messages_from_events_with(
        &events,
        |image| attachment_store.read_image(image).ok(),
        |file| super::attachments::file_handle_text(&attachment_store, file),
    );
    // A model without image input still gets a usable turn: the picture becomes
    // a line of text naming what was attached (ADR-0061 §8).
    if !ctx.provider.capabilities().images {
        super::attachments::omit_images(&mut messages);
    } else {
        // Even a vision model has a request budget: past a few pictures, the
        // oldest ones become placeholders and the newest still gets through.
        super::attachments::offload_images(
            &mut messages,
            super::attachments::ImageBudget::default(),
        );
    }
    // The todo list is session state rebuilt from the log, so a resumed or
    // forked session starts with the list the model last saw.
    let mut todos = todo::current(&events);
    let mut task = ctx.store.task_from_events(options.session_id, &events)?;
    let turn_no = events.last().map(|event| event.turn).unwrap_or(0);
    let turn_temp = if task.roots.is_empty() {
        let path = ctx
            .store
            .root()
            .join("tasks")
            .join(options.session_id)
            .join("tmp")
            .join(format!("turn-{turn_no}"));
        std::fs::create_dir_all(&path)?;
        Some(TurnTemp(path))
    } else {
        None
    };
    let mut compaction_disabled = false;
    // provider 已经拒过上下文之后的一次强制压缩：跳过阈值判断（估算低估时它就
    // 是唯一的信号），也跳过上面的「本轮已放弃」。
    let mut compact_on_overflow = false;
    // 强制压缩只给一次机会：压缩完还被拒，说明这条会话确实放不下了。
    let mut overflow_recovered = false;
    let mut tool_context =
        ToolContext::for_roots(task.roots.clone()).with_cancel(options.cancel.clone());
    // 自动审批：把任务级审批策略与当前模型注入上下文，`plan_call` 据此决定
    // Ask 决策是先交给 LLM 预审还是直接弹窗。
    tool_context = tool_context
        .with_approval_mode(task.approval_mode)
        .with_preset(task.preset)
        .with_model(options.model.to_string());
    // Steering submissions trip this token (via the inbox); `run_shell` observes
    // it and kills the running command, and the turn keeps going so the steered
    // message is answered next. Refreshed at every step boundary below.
    if let Some(inbox) = &options.inbox {
        tool_context = tool_context.with_interrupt(inbox.interrupt_token());
    }
    tool_context = tool_context.with_session_id(options.session_id);
    if let Some(temp) = &turn_temp {
        tool_context = tool_context.with_temp_dir(temp.0.clone());
    }
    if let Some(network) = &options.network {
        tool_context = tool_context.with_network(network.clone());
    }
    if ctx.scheduler.is_some() {
        tool_context = tool_context.with_scheduler(ctx.scheduler.clone());
    }
    // 与 `scheduler` 分开传：能不能登记（上面那个 Option）和能不能触发（这里）
    // 是两件事，工具要把后者写进结果里（ADR-0088 §1/§3）。
    tool_context.driver = ctx.driver;
    if ctx.questioner.is_some() {
        tool_context = tool_context.with_questioner(ctx.questioner.clone());
    }

    let mut turns = 0;
    let mut progress = ProgressGuard::new();
    let mut batch_hints = super::tools::BatchHints::new();
    let mut total_usage = Usage::default();
    let mut total_cost = 0.0;
    let mut hint_sent = false;
    let mut last_text = String::new();
    // 连续「输出被截断且无产出」的轮数：超限才收口，避免截断续跑死循环。
    let mut truncated_rounds = 0u32;
    loop {
        if options.cancel.is_cancelled() {
            return finish(
                &mut writer,
                TurnStatus::Cancelled,
                total_usage,
                total_cost,
                String::new(),
                StopReason::EndTurn,
                options.session_id,
                turns,
                options.inbox.as_deref(),
                None,
                &mut on_event,
            );
        }

        // 运行中切换的权限预设：在 step 边界生效，从下一次模型请求与后续工具
        // 调用起按新预设判定（已执行中的调用保持旧策略）。
        if let Some(inbox) = &options.inbox
            && let Some(preset) = inbox.take_preset_override()
        {
            apply_access_preset(&mut task, &mut writer, preset, &mut on_event)?;
            tool_context.preset = task.preset;
            tool_context.approval_mode = task.approval_mode;
            tool_context.roots = task.roots.clone();
        }

        turns += 1;
        // 这一轮（一次模型调用）的 step 号：本轮内所有 `writer.append` 写出的事件
        // （assistant_message / tool_call / tool_result）都继承它。`context_overflow`
        // 分支会 `turns -= 1` 再重来，因此压缩重试不会产生重复的 step 号。
        writer.set_step(turns);
        if turns > options.max_turns && options.scheduled.is_none() {
            // 自动化回合（定时任务投递、无人值守）不受轮数墙限制：不暂停、不
            // 弹卡——用户没法过来点按钮（会话标题自动生成设计同款「无人值守
            // 无交互」的边界）。手动回合照常受限，与会话归属无关。
            // 会话级豁免：用户在本会话点过「忽略」轮数墙（持久化在
            // `sessions/<id>/state.json` 的 `dismissed_turn_limit`），引擎
            // 不再因 max_turns 暂停，而是重置计数继续跑。`no_progress`
            // （连续同参调用）与 `max_cost_usd` 仍是兜底，不受影响。
            if ctx
                .store
                .read_session_state(options.session_id)
                .dismissed_turn_limit
            {
                turns = 0;
                continue;
            }
            let pause = PauseInfo {
                reason: PauseReason::MaxTurns,
                limit: PauseLimit::Turns(options.max_turns),
                used: PauseUsage {
                    turns: options.max_turns,
                    cost_usd: total_cost,
                },
                window: window_no,
                summary: None,
            };
            let (pause, usage, cost) =
                hand_off(ctx, &options, &messages, &mut writer, pause, &mut on_event).await;
            total_usage.merge(&usage);
            total_cost += cost;
            return finish(
                &mut writer,
                TurnStatus::Paused,
                total_usage,
                total_cost,
                last_text,
                StopReason::EndTurn,
                options.session_id,
                turns,
                options.inbox.as_deref(),
                Some(pause),
                &mut on_event,
            );
        }

        // 成本预算的 75% 预告：跨线时发一次，且不在会暂停的那一轮发（暂停
        // 卡随后出现，重复提示没有意义）。轮次侧的提醒由前端自己的超限卡承担，
        // 引擎不在这里预告。
        if !hint_sent
            && let Some(hint) = budget_hint(
                turns,
                options.max_turns,
                total_cost,
                options.max_cost_usd,
                window_no,
            )
        {
            writer.append(EventKind::BudgetHint(hint), &mut on_event)?;
            hint_sent = true;
        }

        // 两条进入路径：估算跨过阈值，或者 provider 直接拒了这段上下文
        // （`compact_on_overflow`，见下面请求处的 `ContextOverflow` 分支）。
        let over_threshold = options.context_window.is_some_and(|window| {
            compact::estimate_tokens(&messages) >= compact::threshold(window)
        });
        if options.context_window.is_some()
            && (compact_on_overflow || (over_threshold && !compaction_disabled))
        {
            let forced = std::mem::take(&mut compact_on_overflow);
            events = ctx.store.load(options.session_id)?;
            // 保留轮数不是常量而是个预算：两轮放不下就留一轮，一轮还放不下就只
            // 剩摘要。按固定两轮切，一个长回合（上百次工具调用）就能把边界钉死，
            // 压缩变成拿同一区间的摘要换旧摘要 —— 上下文一路涨到 provider 拒收
            // （2026-12-10 现场，见 `compact::KEEP_LADDER`）。
            let budget = options.context_window.map(compact::threshold).unwrap_or(0);
            let plan = compact::plan(&events, budget);
            if let Some(plan) = plan {
                let boundary = plan.boundary;
                let transcript = compact::summary_input(&events, boundary);
                let summary_request = CompletionRequest {
                    model: options.model.to_string(),
                    system: compact::SUMMARY_SYSTEM.to_string(),
                    messages: vec![Message {
                        role: Role::User,
                        blocks: vec![ContentBlock::Text { text: transcript }],
                        tool_call_id: None,
                    }],
                    tools: Vec::new(),
                    max_output_tokens: Some(SUMMARY_MAX_OUTPUT_TOKENS),
                };

                let summary = match collect_stream(
                    ctx.provider,
                    summary_request,
                    &options.cancel,
                    None,
                )
                .await
                {
                    Ok(summarized) => {
                        total_usage.merge(&summarized.usage);
                        if let Some(pricing) = &options.pricing {
                            total_cost += pricing.cost_usd(&summarized.usage);
                        }
                        if summarized.cancelled {
                            return finish(
                                &mut writer,
                                TurnStatus::Cancelled,
                                total_usage,
                                total_cost,
                                String::new(),
                                StopReason::EndTurn,
                                options.session_id,
                                turns,
                                options.inbox.as_deref(),
                                None,
                                &mut on_event,
                            );
                        }

                        // `blocks_text` 只取正文块：推理型模型把预算烧在 reasoning
                        // 上、正文为空时，这里就是空串（`stop_reason` 是 MaxTokens，
                        // 不是失败）。摘要预算已放宽，剩下的是真没写。
                        let summary = blocks_text(&summarized.blocks).trim().to_string();
                        if summary.is_empty() {
                            tracing::warn!(
                                "compaction summarizer returned no text; \
                                 keeping full context or falling back to elision"
                            );
                            None
                        } else {
                            Some(summary)
                        }
                    }
                    Err(err) => {
                        tracing::warn!(%err, "compaction summary call failed");
                        None
                    }
                };

                // 摘要取不到时分两种处理：主动（阈值）压缩失败就本轮放弃压缩，
                // 免得每一圈都白花一次模型调用；被 provider 拒过之后的强制压缩
                // 没有退路——退化成确定性省略。内容确实会丢，但比整轮失败强，而且
                // 省略说明本身会告诉模型「别假设早期上下文还在」。
                let summary = match (summary, forced) {
                    (Some(summary), _) => Some(summary),
                    (None, true) => Some(compact::ELIDED_SUMMARY.to_string()),
                    (None, false) => None,
                };
                if summary.is_none() {
                    compaction_disabled = true;
                }

                if let Some(summary) = summary {
                    let kept: Vec<Event> = events
                        .iter()
                        .filter(|event| event.seq >= boundary)
                        .cloned()
                        .collect();
                    let mut kept_messages = vec![Message {
                        role: Role::User,
                        blocks: vec![ContentBlock::Text {
                            text: history::summary_text(&summary),
                        }],
                        tool_call_id: None,
                    }];
                    kept_messages.extend(history::messages_from_events(&kept));
                    let tokens_after = compact::estimate_tokens(&kept_messages);
                    let replaced_from =
                        compact::first_message_seq_before(&events, boundary).unwrap_or(1);

                    writer.append(
                        EventKind::Compaction(Compaction {
                            trigger: if forced {
                                compact::TRIGGER_OVERFLOW.to_string()
                            } else {
                                compact::TRIGGER.to_string()
                            },
                            summary,
                            replaced_from: replaced_from as u32,
                            replaced_to: (boundary - 1) as u32,
                            tokens_before: compact::estimate_tokens(&messages),
                            tokens_after,
                        }),
                        &mut on_event,
                    )?;

                    messages = kept_messages;
                }
            }
            // 压完仍然放不下：不做「同一件事再干一遍」。最小档位已经只剩最后一步，
            // 下一轮边界最多前移一步，而每压一次要花一次模型调用、写一个 compaction
            // 事件。2026-12-10 的现场就是这么转的：一轮里压了 64 次，上下文反而从 20
            // 万涨到 24 万，最后 provider 拒收。选档已经知道「压不动」时直接关掉本轮
            // 剩余的压缩；估算与实际不符时，上面那次「强制压缩 + 重试一次」仍是兜底。
            if plan.is_none_or(|plan| plan.over_budget)
                || options.context_window.is_some_and(|window| {
                    compact::estimate_tokens(&messages) >= compact::threshold(window)
                })
            {
                let tokens = compact::estimate_tokens(&messages);
                let window = options.context_window.unwrap_or(0);
                tracing::warn!(
                    tokens,
                    window,
                    threshold = compact::THRESHOLD_PERCENT,
                    "compaction kept too many tokens; not compacting again this turn"
                );
                compaction_disabled = true;
            }
        }

        // Steering input lands at the next step boundary: claim every pending
        // message and append it as a user message before the next request, so
        // the running turn answers it next instead of closing. The message is
        // persisted so the transcript and a later replay see it; attached
        // images ride only on this request's blocks (like the initial input).
        if let Some(inbox) = &options.inbox {
            let claimed = inbox.claim_next_step();
            // claim_next_step re-arms the inbox token; mirror that here so the
            // next batch of tool calls starts with a fresh interrupt, and a
            // steer arriving mid-batch can still interrupt the next command.
            tool_context.interrupt = inbox.interrupt_token();
            for message in claimed {
                // The refs go into the log too, so a resumed turn still sees
                // the picture the user sent mid-turn.
                let refs =
                    super::attachments::store_sources(&attachment_store, &message.attachments)?;
                writer.append(
                    EventKind::UserMessage(UserMessage {
                        starts_segment: true,
                        queued_id: Some(message.id.clone()),
                        text: message.text.clone(),
                        attachments: refs.clone(),
                        // Steering is the user talking, not a continuation.
                        continuation: None,
                        question_reply: message.question_reply.clone(),
                        scheduled: None,
                        goal_round: None,
                    }),
                    &mut on_event,
                )?;
                let mut blocks = history::blocks_for_message(
                    &message.text,
                    &refs,
                    |image| attachment_store.read_image(image).ok(),
                    |file| super::attachments::file_handle_text(&attachment_store, file),
                );
                if !ctx.provider.capabilities().images {
                    super::attachments::omit_images_in(&mut blocks);
                }
                messages.push(Message {
                    role: Role::User,
                    blocks,
                    tool_call_id: None,
                });
            }
        }

        // ADR-0068 §3: third-party `instructions` from the connected servers.
        // Read from the registry rather than from `RunOptions` so every
        // frontend and every sub-agent gets them without extra wiring.
        let mut system = system_prompt(
            options.skills.as_deref(),
            &mcp_prompts,
            todos.as_deref().unwrap_or(&[]),
        );
        system.push_str(&roots_prompt_for(&task.roots, task.preset));
        // 当前 goal 状态注入：模型始终知道 objective / phase / 进度，无需单独
        // 的 goal_read 工具。空 goal 返回空串，会话字节与无 goal 时一致。
        system.push_str(&crate::goal::prompt_section(
            crate::goal::projection(&events).as_ref(),
        ));
        // 定时回合无人值守：明确告诉模型没有人在看、需要授权的动作会被自动拒绝，
        // 让它别请求提权 / 提问，从而自发跑完（对应 dsh 的 `never` 政策语义）。
        if options.scheduled.is_some() {
            system.push_str(SCHEDULED_HEADLESS_NOTICE);
        }
        // Measured before the request takes ownership of the string.
        let mut system_tokens = compact::estimate_text_tokens(&system);

        // 工作区指令（AGENTS.md）以指导性 user 消息注入，每次请求现注入：
        // 压缩与续轮重建的 messages 不受影响，也不污染消息本体（否则下一轮
        // 会再插一条、越积越多）。它排在对话最前，但声明不覆盖用户指令；
        // 注入成本与 MCP `instructions` 一样计入状态栏。
        let mut request_messages = messages.clone();
        if let Some(text) = options.agents_md.as_deref() {
            let section = super::agents_section(text);
            system_tokens += compact::estimate_text_tokens(&section);
            request_messages.insert(
                0,
                Message {
                    role: Role::User,
                    blocks: vec![ContentBlock::Text { text: section }],
                    tool_call_id: None,
                },
            );
        }
        let request = CompletionRequest {
            model: options.model.to_string(),
            system,
            messages: request_messages,
            tools: ctx.tools.specs(),
            max_output_tokens: None,
        };

        // Transient UI signal only: the estimate is recomputed on every call,
        // after compaction, and never enters the event log.
        if let Some(window) = options.context_window
            && let Some(sink) = &options.on_delta
        {
            // The system prompt counts too. ADR-0068 后果 flags this
            // explicitly: `estimate_tokens` only walks `messages`, so without
            // this the MCP `instructions` sections are a silent budget cost the
            // status bar cannot show.
            sink.emit(Delta::Context {
                tokens: compact::estimate_tokens(&messages) + system_tokens,
                window,
            });
        }

        let collected = match collect_stream(
            ctx.provider,
            request,
            &options.cancel,
            options.on_delta.as_ref(),
        )
        .await
        {
            Ok(collected) => collected,
            // provider 说这段上下文放不下，而我们的估算还没到阈值——中文按
            // 「四字符一 token」估会低估到离谱（见 `compact::estimate_tokens`），
            // 估算靠不住时它的拒绝就是唯一可信的信号。这不是「这一轮失败」，是
            // 「该压缩了」：强制压缩一次再发，只给一次机会。
            Err(EngineError::Provider(ProviderError::ContextOverflow)) if !overflow_recovered => {
                overflow_recovered = true;
                compact_on_overflow = true;
                // 被拒的请求不产生 token，这次不算一次模型调用。
                turns -= 1;
                // 这是引擎能自行恢复的信号，不写 error 事件：否则前端会弹错误
                // 提示框，把一次内部压缩重试误报给用户。紧随其后的 compaction
                // 事件带 trigger = "context_overflow"，日志仍能看出压缩原因。
                continue;
            }
            Err(error) => return Err(error),
        };
        total_usage.merge(&collected.usage);
        if let Some(pricing) = &options.pricing {
            total_cost += pricing.cost_usd(&collected.usage);
        }

        // Partial output survives cancellation: the model may already have
        // said something useful before Ctrl-C.
        let step_text = blocks_text(&collected.blocks);
        if !step_text.trim().is_empty() {
            last_text = step_text;
        }

        let calls: Vec<ToolCallBlock> = collected
            .blocks
            .iter()
            .filter_map(|block| match block {
                ContentBlock::ToolCall {
                    call_id,
                    name,
                    arguments,
                } => Some(ToolCallBlock {
                    call_id: call_id.clone(),
                    name: name.clone(),
                    arguments: arguments.clone(),
                }),
                _ => None,
            })
            .collect();

        // Whether this round's calls will run decides what may reach the log.
        // A round that stops here — cancelled, a spent budget, a repeated call —
        // must not leave an assistant message whose `tool_calls` have no results
        // behind them: the provider answers that shape with "insufficient tool
        // messages following tool_calls message" on *every* later request of the
        // session. Deciding before the append is what keeps the log legal even
        // for an instant.
        let cost_brake = options
            .max_cost_usd
            .is_some_and(|limit| total_cost > limit * COST_BRAKE_RATIO);
        let no_progress_rounds = if collected.cancelled || cost_brake || calls.is_empty() {
            None
        } else {
            progress.observe(&call_signature(&calls))
        };
        let calls_will_run = !collected.cancelled && !cost_brake && no_progress_rounds.is_none();

        let stored_blocks = if calls_will_run {
            collected.blocks.clone()
        } else {
            without_tool_calls(&collected.blocks)
        };
        if !stored_blocks.is_empty() {
            writer.append(
                EventKind::AssistantMessage(AssistantMessage {
                    blocks: stored_blocks.clone(),
                    provider_raw: json!({ "provider": ctx.provider.name() }),
                    usage: collected.usage.clone(),
                }),
                &mut on_event,
            )?;
            messages.push(Message {
                role: Role::Assistant,
                blocks: stored_blocks,
                tool_call_id: None,
            });
        }

        if collected.cancelled {
            return finish(
                &mut writer,
                TurnStatus::Cancelled,
                total_usage,
                total_cost,
                blocks_text(&collected.blocks),
                StopReason::EndTurn,
                options.session_id,
                turns,
                options.inbox.as_deref(),
                None,
                &mut on_event,
            );
        }

        if let Some(limit) = options.max_cost_usd
            && cost_brake
        {
            let pause = PauseInfo {
                reason: PauseReason::MaxCost,
                limit: PauseLimit::Usd(limit),
                used: PauseUsage {
                    turns,
                    cost_usd: total_cost,
                },
                window: window_no,
                summary: None,
            };
            // A spent cost budget buys no more calls, so the hand-off is built
            // from what the log already knows instead of asking the model.
            let pause = with_local_summary(ctx, &options, &events, pause);
            return finish(
                &mut writer,
                TurnStatus::Paused,
                total_usage,
                total_cost,
                last_text,
                StopReason::EndTurn,
                options.session_id,
                turns,
                options.inbox.as_deref(),
                Some(pause),
                &mut on_event,
            );
        }

        // 截断续跑：reasoning 模型常把 max_tokens 配额烧完在思考上，正文和
        // 工具调用一个都没产出——静默收口会让回合"卡在中间"。这里追加一条
        // 继续指令再发一次请求（摘要与 turn 循环照常），连续截断超限才收口。
        if collected.stop_reason == StopReason::MaxTokens
            && calls.is_empty()
            && blocks_text(&collected.blocks).trim().is_empty()
        {
            truncated_rounds += 1;
            if truncated_rounds > MAX_TRUNCATED_ROUNDS {
                writer.append(
                    EventKind::Error(ErrorEvent {
                        kind: "truncated_rounds".to_string(),
                        message: format!(
                            "output was truncated {truncated_rounds} rounds in a row without \
                             any text or tool call; stopping. Raise the model's max output \
                             tokens or change the instruction"
                        ),
                        retryable: false,
                    }),
                    &mut on_event,
                )?;
                let text = blocks_text(&collected.blocks);
                return finish(
                    &mut writer,
                    TurnStatus::Completed,
                    total_usage,
                    total_cost,
                    text,
                    collected.stop_reason,
                    options.session_id,
                    turns,
                    options.inbox.as_deref(),
                    None,
                    &mut on_event,
                );
            }
            messages.push(Message {
                role: Role::User,
                blocks: vec![ContentBlock::Text {
                    text: TRUNCATED_CONTINUE.to_string(),
                }],
                tool_call_id: None,
            });
            continue;
        }

        if calls.is_empty() {
            let text = blocks_text(&collected.blocks);
            return finish(
                &mut writer,
                TurnStatus::Completed,
                total_usage,
                total_cost,
                text,
                collected.stop_reason,
                options.session_id,
                turns,
                options.inbox.as_deref(),
                None,
                &mut on_event,
            );
        }

        // The model repeating itself is not progress; stop before the turn
        // budget is spent on identical calls.
        if let Some(rounds) = no_progress_rounds {
            let tool = calls
                .first()
                .map(|call| call.name.clone())
                .unwrap_or_default();
            let message = format!(
                "no progress: `{tool}` was called with identical arguments {rounds} rounds \
                 in a row; stopping. Change the approach, raise [agent] max_turns, or \
                 send a different instruction"
            );
            writer.append(
                EventKind::Error(ErrorEvent {
                    kind: "no_progress".to_string(),
                    message,
                    retryable: false,
                }),
                &mut on_event,
            )?;
            writer.append(
                EventKind::TurnEnded(TurnEnded {
                    status: TurnStatus::Failed,
                    usage: total_usage.clone(),
                    cost_usd: total_cost,
                    pause: None,
                }),
                &mut on_event,
            )?;
            return Err(EngineError::NoProgress { tool, rounds });
        }

        // Capture the pre-image of everything these writers are about to touch,
        // before they touch it. A snapshot failure must not fail the turn: the
        // write still has to happen.
        let mut shell_snapshot = None;
        if let Some(snapshots) = ctx.snapshots {
            // Snapshots are `<relative path>` keyed, so the base must be the one
            // `restore` writes back into: the session's primary root. Using
            // `options.cwd` here instead keys pre-images against a directory the
            // session may not even live in — a frontend started in `$HOME` and
            // then pointed at a checkout recorded the home directory tree (90.9%
            // of one measured 22.3 GB of snapshots) while the checkout itself
            // never got a pre-image. `cwd` is still the fallback for a session
            // that has no roots yet.
            let snapshot_root: &Path = task
                .primary_root()
                .map(|root| root.path.as_path())
                .unwrap_or(options.cwd.as_path());
            for call in &calls {
                let paths = crate::snapshot::write_hints(&call.name, &call.arguments);
                if paths.is_empty() {
                    continue;
                }
                if let Err(error) =
                    snapshots.record(options.session_id, turns, snapshot_root, &paths)
                {
                    tracing::warn!(
                        %error,
                        tool = %call.name,
                        "cannot record a checkpoint pre-image"
                    );
                }
            }
            // A shell command can write anywhere, so guessing paths from the
            // command line would lose files. When enabled, copy the tree in the
            // background: read-only calls in this batch run while the walk is in
            // progress, and `run_shell` waits for it right before it starts.
            if snapshots.shell_enabled() && calls.iter().any(|call| call.name == "run_shell") {
                shell_snapshot = Some(super::tools::ShellSnapshot::start(
                    snapshots.clone(),
                    options.session_id.to_string(),
                    turns,
                    snapshot_root.to_path_buf(),
                ));
            }
        }

        let (cancelled, outcomes) = execute_calls(
            &ctx,
            &tool_context,
            &mut writer,
            calls,
            &mut messages,
            &mut todos,
            &mut total_usage,
            &mut total_cost,
            &mut batch_hints,
            shell_snapshot,
            &mut on_event,
        )
        .await?;
        if cancelled {
            return finish(
                &mut writer,
                TurnStatus::Cancelled,
                total_usage,
                total_cost,
                String::new(),
                StopReason::EndTurn,
                options.session_id,
                turns,
                options.inbox.as_deref(),
                None,
                &mut on_event,
            );
        }
        match progress.observe_results(&outcomes) {
            ProgressAction::Continue => {}
            ProgressAction::Remind(text) => {
                // Context only: sits after the tool messages so it cannot split
                // the batch, and is never written to the event log.
                messages.push(Message {
                    role: Role::User,
                    blocks: vec![ContentBlock::Text { text }],
                    tool_call_id: None,
                });
            }
            ProgressAction::Stop { tool, rounds } => {
                let message = format!(
                    "no progress: `{tool}` returned no matches or failed {rounds} rounds in a \
                     row without a successful result; stopping. Change the approach, raise \
                     [agent] max_turns, or send a different instruction"
                );
                writer.append(
                    EventKind::Error(ErrorEvent {
                        kind: "no_progress".to_string(),
                        message,
                        retryable: false,
                    }),
                    &mut on_event,
                )?;
                writer.append(
                    EventKind::TurnEnded(TurnEnded {
                        status: TurnStatus::Failed,
                        usage: total_usage.clone(),
                        cost_usd: total_cost,
                        pause: None,
                    }),
                    &mut on_event,
                )?;
                return Err(EngineError::NoProgress { tool, rounds });
            }
        }
    }
}

pub(crate) fn blocks_text(blocks: &[ContentBlock]) -> String {
    blocks
        .iter()
        .filter_map(|block| match block {
            ContentBlock::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// The blocks a round may keep when its calls will never run.
///
/// Dropping the calls is the point: an assistant `tool_calls` message with no
/// tool results behind it makes every later request of the session invalid, and
/// a call that never started has no result to write. The text and the reasoning
/// stay — that is what the model actually said, and a paused round still wants
/// its last words in the transcript.
pub(crate) fn without_tool_calls(blocks: &[ContentBlock]) -> Vec<ContentBlock> {
    blocks
        .iter()
        .filter(|block| !matches!(block, ContentBlock::ToolCall { .. }))
        .cloned()
        .collect()
}

/// Budget window for this turn: 1 unless the turn's user message is a
/// continuation, in which case it is that continuation's window.
fn budget_window(events: &[Event]) -> u32 {
    events
        .iter()
        .rev()
        .find_map(|event| match &event.kind {
            EventKind::UserMessage(message) => Some(
                message
                    .continuation
                    .as_ref()
                    .map(|continuation| continuation.window.max(1))
                    .unwrap_or(1),
            ),
            _ => None,
        })
        .unwrap_or(1)
}

/// The one-off 75% cost notice, or `None` while the turn is still comfortable.
///
/// Cost-only: the round limit is the frontend's alert card, so this never
/// fires on turns alone. A budget too small to have a comfortable quarter
/// never warns at all (the pause card is two rounds away and says more).
fn budget_hint(
    turns: u32,
    max_turns: u32,
    cost_usd: f64,
    max_cost_usd: Option<f64>,
    window: u32,
) -> Option<BudgetHint> {
    let near_cost =
        max_cost_usd.is_some_and(|limit| limit > 0.0 && cost_usd >= limit * BUDGET_HINT_RATIO);
    if !near_cost {
        return None;
    }
    // A hint on the round that pauses anyway is noise: the pause card is
    // about to say the same thing with more detail.
    if max_cost_usd.is_some_and(|limit| cost_usd >= limit * COST_BRAKE_RATIO) {
        return None;
    }
    Some(BudgetHint {
        turns,
        max_turns,
        cost_usd,
        max_cost_usd,
        window,
    })
}

/// Ask the model for the hand-off summary, then return the pause with it.
///
/// The call is tool-less and one-shot: if it fails or the user cancels, the
/// pause still happens and the locally derived summary stands in. Running out
/// of budget must never turn into an error (ADR-0060 §2.2).
async fn hand_off<F>(
    ctx: TurnContext<'_>,
    options: &RunOptions<'_>,
    messages: &[Message],
    writer: &mut SessionWriter<'_>,
    pause: PauseInfo,
    on_event: &mut F,
) -> (PauseInfo, Usage, f64)
where
    F: FnMut(&Event),
{
    let mut messages = messages.to_vec();
    messages.push(Message {
        role: Role::User,
        blocks: vec![ContentBlock::Text {
            text: HAND_OFF_PROMPT.to_string(),
        }],
        tool_call_id: None,
    });
    let request = CompletionRequest {
        model: options.model.to_string(),
        system: SYSTEM_PROMPT.to_string(),
        messages,
        tools: Vec::new(),
        max_output_tokens: Some(1024),
    };
    match collect_stream(ctx.provider, request, &options.cancel, None).await {
        Ok(collected) => {
            let usage = collected.usage.clone();
            let cost = options
                .pricing
                .as_ref()
                .map(|pricing| pricing.cost_usd(&usage))
                .unwrap_or(0.0);
            let text = blocks_text(&collected.blocks);
            let text = text.trim();
            // The summary is what the next turn reads; persist it as an
            // assistant message so a replay shows the same hand-off.
            if !text.is_empty() {
                let stored = writer.append(
                    EventKind::AssistantMessage(AssistantMessage {
                        blocks: vec![ContentBlock::Text {
                            text: text.to_string(),
                        }],
                        provider_raw: serde_json::Value::Null,
                        usage: usage.clone(),
                    }),
                    on_event,
                );
                if stored.is_err() {
                    tracing::warn!("cannot persist the hand-off summary");
                }
            }
            let pause = PauseInfo {
                summary: (!text.is_empty()).then(|| text.to_string()),
                ..pause
            };
            (pause, usage, cost)
        }
        Err(error) => {
            tracing::warn!(%error, "hand-off summary failed; pausing without it");
            (pause, Usage::default(), 0.0)
        }
    }
}

/// Fill in a hand-off from the log when no call can be made (the cost budget is
/// already spent). Never empty, so the card always says something true.
fn with_local_summary(
    ctx: TurnContext<'_>,
    options: &RunOptions<'_>,
    _events: &[Event],
    pause: PauseInfo,
) -> PauseInfo {
    let events = ctx.store.load(options.session_id).unwrap_or_default();
    let report = crate::progress::report(&events, Some(pause.used.turns.max(1)));
    let report = if report.is_empty() {
        crate::progress::report(&events, None)
    } else {
        report
    };
    let mut summary = String::new();
    match report.files_summary().as_deref() {
        Some(files) => summary.push_str(files),
        None => summary.push_str(&qcode_i18n::tr("core.run.no_file_changes")),
    }
    if report.tool_calls > 0 {
        summary.push_str(&qcode_i18n::trp(
            "core.run.tool_calls",
            &[report.tool_calls.to_string()],
        ));
    }
    if !report.failures.is_empty() {
        summary.push_str(&qcode_i18n::trp(
            "core.run.tool_failures",
            &[report.failures.len().to_string()],
        ));
    }
    if !report.last_text.is_empty() {
        summary.push_str(&qcode_i18n::trp(
            "core.run.last_words",
            &[report.last_text.as_str()],
        ));
    }
    PauseInfo {
        summary: Some(summary),
        ..pause
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn finish<F>(
    writer: &mut SessionWriter<'_>,
    status: TurnStatus,
    usage: Usage,
    cost_usd: f64,
    text: String,
    stop_reason: StopReason,
    session_id: &str,
    turns: u32,
    inbox: Option<&Inbox>,
    pause: Option<PauseInfo>,
    on_event: &mut F,
) -> Result<RunOutcome, EngineError>
where
    F: FnMut(&Event),
{
    // 回合收尾前到达的权限预设切换：即使没赶上下一个 step 边界，也要在释放锁前
    // 落盘，不能让这次切换随 Turn 结束而丢失。
    if let Some(inbox) = inbox
        && let Some(preset) = inbox.take_preset_override()
    {
        let mut task = writer.store.task(writer.session_id())?;
        apply_access_preset(&mut task, &mut *writer, preset, on_event)?;
    }

    // Steering that arrived after the last step boundary never got claimed.
    // Promote it to the follow-up queue so it becomes its own turn instead of
    // riding along in the next run's first request.
    if let Some(inbox) = inbox {
        inbox.promote_pending_steering();
    }

    writer.append(
        EventKind::TurnEnded(TurnEnded {
            status,
            usage: usage.clone(),
            cost_usd,
            pause: pause.clone(),
        }),
        on_event,
    )?;
    Ok(RunOutcome {
        session_id: session_id.to_string(),
        turns,
        text,
        stop_reason,
        cancelled: status == TurnStatus::Cancelled,
        usage,
        cost_usd,
        pause,
    })
}

use crate::*;
use serde_json::Value;

impl App {
    /// Project a persisted event into the transcript and status line.
    pub fn apply(&mut self, event: &Event) {
        self.last_ts = Some(event.ts);
        self.current_step = event.step;
        match &event.kind {
            EventKind::SessionStarted(started) => {
                self.status.provider = started.provider.clone();
                self.status.model = started.model.clone();
            }
            // ADR-0064: a diagnostic for the log and `qc shell-env`; the
            // transcript has no row for it (it would be noise on every turn).
            EventKind::ShellEnvSampled(_) => {}
            EventKind::TurnStarted(_) => {
                self.status.turn = event.turn;
                self.status.running = true;
                self.status.last = None;
                self.streaming.clear();
                self.streaming_turn = None;
                self.reasoning_streaming.clear();
                self.streaming_reasoning_block = None;
                // 一条 `budget_hint` 只属于发出它的那一轮：新回合开始时清掉上
                // 一轮留下的（ADR-0060 §2.3 的预告是「这一轮快用完了」，不是
                // 会话级状态）。清在这里而不是 `turn_ended`，是因为暂停卡要在
                // 回合结束后仍读它显示用量。
                self.budget_hint = None;
                self.start_turn(event);
            }
            EventKind::UserMessage(message) => {
                // v4 marks injected steering explicitly (`starts_segment`), so
                // the projection no longer has to guess. v3 logs lack the flag;
                // there, a user message that arrives while the current turn
                // already has input is the steered follow-up, split into its own
                // turn (A and B each keep their process and rail dot).
                let v3_heuristic = event.v < 4
                    && self
                        .current_turn
                        .and_then(|index| self.turns.get(index))
                        .is_some_and(|turn| turn.input_block.is_some());
                if message.starts_segment || v3_heuristic {
                    self.split_turn(event);
                }
                let turn = self.ensure_turn(event);
                self.turns[turn].continuation = message.continuation.clone();
                // goal 续跑消息推进 `rounds_started`（同引擎投影的统计口径）。
                if let Some(round) = &message.goal_round
                    && let Some(goal) = self.goal.as_mut()
                {
                    goal.rounds_started = goal.rounds_started.max(round.round);
                }
                if let Some(name) = activated_skill(&message.text) {
                    self.push_input(Block::Skill(format!("activated skill {name}")));
                } else if message.continuation.is_some() {
                    // "继续" is the engine's instruction, not something the user
                    // typed: a continuation row reads as a strip, not a question.
                    self.push_input(Block::Notice(
                        qcode_i18n::tr("ui.pause.resume_notice").to_string(),
                    ));
                } else {
                    self.push_input(Block::User {
                        text: message.text.clone(),
                        scheduled: message.scheduled.clone(),
                        question_reply: message.question_reply.clone(),
                        images: message
                            .attachments
                            .iter()
                            .filter_map(|attachment| match attachment {
                                qcode_attachments::AttachmentRef::Image(image) => {
                                    Some(crate::ImageBlock {
                                        id: image.id.to_hex(),
                                        mime: image.mime.as_str().to_string(),
                                        width: image.width,
                                        height: image.height,
                                        label: image
                                            .name
                                            .clone()
                                            .unwrap_or_else(|| "pasted image".to_string()),
                                    })
                                }
                                _ => None,
                            })
                            .collect(),
                        files: message
                            .attachments
                            .iter()
                            .filter_map(|attachment| match attachment {
                                qcode_attachments::AttachmentRef::File(file) => {
                                    Some(crate::FileBlock {
                                        id: file.id.to_hex(),
                                        name: file.name.clone(),
                                        bytes: file.bytes,
                                    })
                                }
                                _ => None,
                            })
                            .collect(),
                    });
                }
            }
            EventKind::AssistantMessage(message) => {
                // The completed message supersedes the streamed previews, which
                // may have been cut short by cancellation.
                self.streaming.clear();
                self.streaming_turn = None;
                self.reasoning_streaming.clear();
                self.ensure_turn(event);
                let turn = self.current_turn.expect("ensured turn");
                let mut live_reasoning = self.streaming_reasoning_block.take();
                let mut answer = String::new();
                for block in &message.blocks {
                    match block {
                        ContentBlock::Reasoning { text, .. } => {
                            let elapsed =
                                (event.ts - self.turns[turn].started_at).max(Duration::ZERO);
                            let reused = live_reasoning.take().and_then(|index| {
                                match self.blocks.get_mut(index) {
                                    Some(Block::Reasoning(entry)) => {
                                        entry.text = text.clone();
                                        entry.started_at = self.turns[turn].started_at;
                                        entry.elapsed = Some(elapsed);
                                        Some(index)
                                    }
                                    _ => None,
                                }
                            });
                            if let Some(index) = reused {
                                // 流式思考块在 delta 阶段用「上一个事件的 step」仓促
                                // 归组，此刻真相（`event.step`）才到：把它挪回所属
                                // step，否则思考与它本轮的 tool 会被拆到两个折叠单元。
                                self.move_process_to_current_step(turn, index);
                            } else {
                                self.push_process(Block::Reasoning(ReasoningEntry {
                                    text: text.clone(),
                                    started_at: self.turns[turn].started_at,
                                    elapsed: Some(elapsed),
                                }));
                            }
                        }
                        ContentBlock::Text { text } => {
                            if !answer.is_empty() {
                                answer.push_str("\n\n");
                            }
                            answer.push_str(text);
                        }
                        _ => {}
                    }
                }
                if !answer.is_empty() {
                    // 每个定稿的 assistant 消息都是独立答案块：持续运行时模型会
                    // 多次输出文本（工具批次之间），全部按顺序线性展示，而不是
                    // 只保留最后一条（否则后一个答案会盖掉前一个）。
                    let index = self.append_block(Block::Assistant(answer));
                    self.turns[turn].answer_blocks.push(index);
                }
            }
            EventKind::ToolCall(call) => {
                self.ensure_turn(event);
                // goal 工具：把调用暂存，等成功的 `tool_result` 才落投影
                // （与引擎 `goal::projection` 同构：失败/被拒的调用不算数）。
                if call.name == "create_goal" || call.name == "goal_update" {
                    self.pending_goal = Some((call.call_id.clone(), call.arguments.clone()));
                }
                self.push_process(Block::Tool(Box::new(ToolEntry {
                    call_id: call.call_id.clone(),
                    name: call.name.clone(),
                    summary: summarize_call(&call.name, &call.arguments),
                    arguments: call.arguments.clone(),
                    status: None,
                    output: String::new(),
                    expanded: false,
                    source: None,
                    started: event.ts,
                    elapsed: None,
                    child: false,
                    group: None,
                    diff: None,
                })));
            }
            EventKind::ToolResult(result) => {
                // 成功的 goal 调用才更新投影；`pending_goal` 按 call_id 配对。
                if result.status == ToolStatus::Ok
                    && let Some((call_id, arguments)) = self.pending_goal.take()
                    && call_id == result.call_id
                {
                    let is_update = arguments.get("action").and_then(Value::as_str).is_some();
                    match (is_update, self.goal.as_mut()) {
                        (false, None) => {
                            if let Ok(created) = qcode_core::goal::create_from_arguments(&arguments)
                            {
                                self.goal = Some(created);
                            }
                        }
                        (true, Some(goal)) => {
                            let _ = qcode_core::goal::apply_update(goal, &arguments);
                        }
                        _ => {}
                    }
                } else if result.status != ToolStatus::Ok {
                    self.pending_goal = None;
                }
                let todo_update = self.tool_mut(&result.call_id).and_then(|tool| {
                    tool.status = Some(result.status);
                    tool.output = result.output.clone();
                    tool.source = result.metadata.source.clone();
                    tool.elapsed = Some((event.ts - tool.started).max(Duration::ZERO));
                    // v5 records the diff with the result; older logs only have
                    // the arguments, so rebuild what we can from those.
                    tool.diff = result.diff.clone().or_else(|| {
                        (event.v < 5)
                            .then(|| crate::tool_diff::fallback(&tool.name, &tool.arguments))?
                    });
                    if result.status != ToolStatus::Ok {
                        tool.expanded = true;
                    }
                    if tool.name == "todo_write" && result.status == ToolStatus::Ok {
                        todo::from_arguments(&tool.arguments).ok()
                    } else {
                        None
                    }
                });
                if let Some(items) = todo_update {
                    if items.is_empty() {
                        self.push_process(Block::Notice("todo list cleared".to_string()));
                    } else {
                        self.push_process(Block::Todo(items));
                    }
                }
            }
            EventKind::ApprovalRequested(request) => {
                let (tool, summary) = self
                    .tool_mut(&request.call_id)
                    .map(|tool| (tool.name.clone(), tool.summary.clone()))
                    .unwrap_or_else(|| (request.call_id.clone(), String::new()));
                self.approval = Some(ApprovalPrompt {
                    call_id: request.call_id.clone(),
                    tool,
                    summary,
                    reason: request.reason.clone(),
                    rule: request.rule_id.clone(),
                    argv: None,
                    cwd: None,
                });
            }
            EventKind::ApprovalDecided(_) => {
                self.approval = None;
                self.restoring = false;
            }
            EventKind::ApprovalAutoAllowed(_) => {
                // 自动审批：LLM 直接放行，不渲染进对话流，只累加状态栏计数。
                self.ai_allowed += 1;
            }
            EventKind::AccessPresetAllowed(_) => {
                // 完全访问：预设直接放行 Ask，同样不渲染，单独计数。
                self.preset_allowed += 1;
            }
            EventKind::ApprovalModeChanged(_) | EventKind::AccessPresetChanged(_) => {}
            EventKind::TurnEnded(ended) => {
                self.restoring = false;
                self.streaming.clear();
                self.streaming_turn = None;
                self.reasoning_streaming.clear();
                self.streaming_reasoning_block = None;
                self.status.running = false;
                self.status.last = Some(ended.status);
                self.status.cost_usd = ended.cost_usd;
                if let Some(pause) = &ended.pause {
                    // The engine counts windows; the UI only shows them.
                    self.status.window = pause.window;
                }
                self.close_turn(
                    event,
                    ended.status,
                    ended.usage.clone(),
                    ended.cost_usd,
                    ended.pause.clone(),
                );
            }
            EventKind::McpToolsRefreshed(refreshed) => {
                // A notice, not a tool row: the model did not call anything, an
                // MCP server changed its tool table between turns (ADR-0067
                // §5). Silence would leave the next call to a vanished tool
                // looking like the model's mistake.
                let mut parts = Vec::new();
                if !refreshed.added.is_empty() {
                    parts.push(format!("+{}", refreshed.added.len()));
                }
                if !refreshed.removed.is_empty() {
                    parts.push(format!("-{}", refreshed.removed.len()));
                }
                self.blocks.push(Block::Notice(format!(
                    "MCP server '{}' changed its tools ({})",
                    refreshed.server,
                    parts.join(" ")
                )));
            }
            EventKind::BudgetHint(hint) => {
                // A warning, not a transcript row: it belongs to the turn that
                // is running out of budget (ADR-0060 §2.3).
                self.budget_hint = Some(hint.clone());
            }
            EventKind::Error(error) => {
                self.push_process(Block::Notice(format!("{}: {}", error.kind, error.message)));
            }
            EventKind::Compaction(_) => {
                self.push_process(Block::Notice("context compacted".to_string()));
            }
            // Task/root configuration is not rendered in the transcript yet.
            EventKind::TaskConfigured(_)
            | EventKind::TaskRenamed(_)
            | EventKind::RootsChanged(_)
            | EventKind::TitleGenerated(_) => {}
        }
        // 维护 step 的起止时间（事件处理完、group 已创建后再更新）：第一个
        // 属于该 step 的 process 事件记为开始，之后每个同 step 事件刷新结束。
        // 分步渲染用它显示每步自己的耗时，而不是整个 turn 的时长。
        if event.step > 0
            && let Some(turn) = self.current_turn
            && let Some(group) = self.turns[turn]
                .steps
                .iter_mut()
                .find(|g| g.step == event.step)
        {
            if group.started_at.is_none() {
                group.started_at = Some(event.ts);
            }
            group.ended_at = Some(event.ts);
        }
    }

    /// Project an event from a child agent.
    ///
    /// Child turns must not move the parent status machine, so this only
    /// appends nested transcript rows. Tool call ids are namespaced with the
    /// child session id to avoid clashing with parent calls.
    pub fn apply_child(&mut self, event: &Event) {
        let group = event.session.clone();
        self.current_step = event.step;
        match &event.kind {
            EventKind::ShellEnvSampled(_) => {}
            EventKind::SessionStarted(started) => {
                if !self.child_groups.iter().any(|known| known == &group) {
                    self.child_groups.push(group.clone());
                }
                // Bind the child session to the parent `subagent` row that
                // spawned it. Sub-agent calls are serial, so the newest
                // unbound row is the right one.
                if let Some(tool) = self.blocks.iter_mut().rev().find_map(|block| match block {
                    Block::Tool(tool)
                        if !tool.child && tool.name == "subagent" && tool.group.is_none() =>
                    {
                        Some(tool)
                    }
                    _ => None,
                }) {
                    tool.group = Some(group.clone());
                }
                self.push_process(Block::Subagent {
                    text: format!(
                        "subagent {} started ({}/{})",
                        short_id(&group),
                        started.provider,
                        started.model
                    ),
                    group,
                });
            }
            EventKind::AssistantMessage(message) => {
                for block in &message.blocks {
                    if let ContentBlock::Text { text } = block {
                        self.push_process(Block::Subagent {
                            text: text.clone(),
                            group: group.clone(),
                        });
                    }
                }
            }
            EventKind::ToolCall(call) => {
                self.push_process(Block::Tool(Box::new(ToolEntry {
                    call_id: child_call_id(&group, &call.call_id),
                    name: call.name.clone(),
                    summary: summarize_call(&call.name, &call.arguments),
                    arguments: call.arguments.clone(),
                    status: None,
                    output: String::new(),
                    expanded: false,
                    source: None,
                    started: event.ts,
                    elapsed: None,
                    child: true,
                    group: Some(group),
                    diff: None,
                })));
            }
            EventKind::ToolResult(result) => {
                let call_id = child_call_id(&group, &result.call_id);
                if let Some(tool) = self.tool_mut(&call_id) {
                    tool.status = Some(result.status);
                    tool.output = result.output.clone();
                    tool.source = result.metadata.source.clone();
                    tool.elapsed = Some((event.ts - tool.started).max(Duration::ZERO));
                    tool.diff = result.diff.clone().or_else(|| {
                        (event.v < 5)
                            .then(|| crate::tool_diff::fallback(&tool.name, &tool.arguments))?
                    });
                }
            }
            EventKind::Error(error) => {
                self.push_process(Block::Subagent {
                    text: format!("error: {}: {}", error.kind, error.message),
                    group,
                });
            }
            EventKind::Compaction(_) => {
                self.push_process(Block::Subagent {
                    text: "context compacted".to_string(),
                    group,
                });
            }
            EventKind::TurnEnded(ended) => {
                self.push_process(Block::Subagent {
                    text: format!("finished ({:?})", ended.status),
                    group,
                });
            }
            // Approval prompts come through the approver channel; the child
            // never owns the parent status line.
            EventKind::UserMessage(_)
            | EventKind::TurnStarted(_)
            | EventKind::BudgetHint(_)
            | EventKind::McpToolsRefreshed(_)
            | EventKind::ApprovalRequested(_)
            | EventKind::ApprovalDecided(_)
            | EventKind::ApprovalAutoAllowed(_)
            | EventKind::ApprovalModeChanged(_)
            | EventKind::AccessPresetChanged(_)
            | EventKind::AccessPresetAllowed(_)
            | EventKind::TaskConfigured(_)
            | EventKind::TaskRenamed(_)
            | EventKind::RootsChanged(_)
            | EventKind::TitleGenerated(_) => {}
        }
    }

    /// Append a transient stream delta. Reasoning is kept in its own buffer
    /// so the GUI can show a Thinking row before the authoritative message.
    pub fn apply_delta(&mut self, delta: &Delta) {
        match delta {
            Delta::Text(text) => {
                // First real token: the retry (if any) has succeeded.
                self.retry = None;
                // The streaming belongs to the turn that is running now; a
                // steered follow-up (B) splits into its own turn while A is
                // still open, so each card shows only its own live text.
                self.streaming_turn = self.current_turn;
                self.streaming.push_str(text)
            }
            Delta::Context { tokens, window } => {
                self.context_tokens = *tokens;
                self.context_window = Some(*window);
            }
            Delta::Retry {
                attempt,
                max_attempts,
                delay_ms,
            } => {
                self.retry = Some(RetryInfo {
                    attempt: *attempt,
                    max_attempts: *max_attempts,
                    deadline: OffsetDateTime::now_utc() + Duration::milliseconds(*delay_ms as i64),
                });
            }
            // 重试后的调用已经产出内容（可能只有工具调用、没有正文/思考增量），
            // 引擎补发的清除信号把重试行撤掉。
            Delta::RetryCleared => self.retry = None,
            Delta::Reasoning(text) => {
                // First reasoning token: the retry (if any) has succeeded.
                self.retry = None;
                self.streaming_turn = self.current_turn;
                self.reasoning_streaming.push_str(text);
                let current = self.reasoning_streaming.clone();
                let index = match self.streaming_reasoning_block {
                    Some(index) => index,
                    None => {
                        let index = self.push_process(Block::Reasoning(ReasoningEntry {
                            text: current.clone(),
                            started_at: OffsetDateTime::now_utc(),
                            elapsed: None,
                        }));
                        self.streaming_reasoning_block = Some(index);
                        index
                    }
                };
                if let Some(Block::Reasoning(entry)) = self.blocks.get_mut(index) {
                    entry.text = current;
                }
            }
        }
    }

    pub(crate) fn start_turn(&mut self, event: &Event) {
        // A malformed/truncated log may start a turn without ending the
        // previous one, and an aborted run may leave several split turns open.
        // Close every still-open turn at this timestamp instead of leaving it
        // permanently "running".
        for turn in &mut self.turns {
            if turn.ended_at.is_none() {
                turn.ended_at = Some(event.ts.max(turn.started_at));
            }
        }
        // A retry belongs to the turn that was retrying; a fresh turn starts
        // with a clean slate (a replay never carries retry state anyway).
        self.retry = None;
        let index = self.turns.len();
        self.turns.push(Turn {
            id: event.seq,
            number: event.turn,
            started_at: event.ts,
            ended_at: None,
            status: None,
            input_block: None,
            process: Vec::new(),
            steps: Vec::new(),
            answer_blocks: Vec::new(),
            usage: Usage::default(),
            cost_usd: 0.0,
            pause: None,
            continuation: None,
            superseded: false,
        });
        self.current_turn = Some(index);
    }

    /// A queued follow-up message steered into the running turn: the backend
    /// appends it inside the same turn number without a new `turn_started`, so
    /// the UI splits it into its own question here.
    ///
    /// 旧轮在这里立即封口并标记 `superseded`：新消息插入后它不会再产出过程
    /// 或答案，继续当作 running 会让它保持展开、耗时一路算到新轮结束，直到
    /// 整次 run 的 `turn_ended` 才和新轮一起折叠。封口后旧轮马上按
    /// 「已接收用户新消息」宏观折叠；`turn_ended` 仍会把整次 run 的最终状态
    /// 与用量补写到拆出的各个 turn 上。
    pub(crate) fn split_turn(&mut self, event: &Event) {
        // A 的 thinking/tool 还在流式时被 steer 拆出 B：流式状态必须重置，
        // 否则 B 的第一个 reasoning delta 会复用 streaming_reasoning_block 仍指向的
        // A 的块，把 B 的思考写进 A 的卡片（回归见 steered_turn_reasoning... 测试）。
        self.streaming_reasoning_block = None;
        self.reasoning_streaming.clear();
        self.streaming_turn = None;
        // 还开着的一定是 `turns` 末尾那一段（新 turn 追加在末尾，封口也总是从末尾
        // 那一段收），所以从后往前扫、碰到已封口的就停。**别改成扫全表**：重放一条
        // 长会话时每来一条 steer 都会走这里，扫全表会把投影变成平方级（100k 事件的
        // 投影基准从 <5s 涨到 8s+）。
        for turn in self.turns.iter_mut().rev() {
            if turn.ended_at.is_some() {
                break;
            }
            turn.ended_at = Some(event.ts.max(turn.started_at));
            turn.superseded = true;
        }
        let index = self.turns.len();
        self.turns.push(Turn {
            id: event.seq,
            number: event.turn,
            started_at: event.ts,
            ended_at: None,
            status: None,
            input_block: None,
            process: Vec::new(),
            steps: Vec::new(),
            answer_blocks: Vec::new(),
            usage: Usage::default(),
            cost_usd: 0.0,
            pause: None,
            continuation: None,
            superseded: false,
        });
        self.current_turn = Some(index);
    }

    pub(crate) fn ensure_turn(&mut self, event: &Event) -> usize {
        match self.current_turn {
            Some(index) => index,
            None => {
                self.start_turn(event);
                self.current_turn.expect("just started")
            }
        }
    }

    pub(crate) fn append_block(&mut self, block: Block) -> usize {
        let index = self.blocks.len();
        self.blocks.push(block);
        index
    }

    pub(crate) fn push_process(&mut self, block: Block) -> usize {
        let index = self.append_block(block);
        match self.current_turn {
            Some(turn) => {
                self.turns[turn].process.push(index);
                // 按 step 归组：该字段只为分步折叠提供分组视图，`process` 保留原样。
                let step = self.current_step;
                let steps = &mut self.turns[turn].steps;
                if let Some(group) = steps.iter_mut().find(|g| g.step == step) {
                    group.blocks.push(index);
                } else {
                    steps.push(Step {
                        step,
                        blocks: vec![index],
                        started_at: None,
                        ended_at: None,
                    });
                }
            }
            None => self.loose_blocks.push(index),
        }
        index
    }

    /// 把一个已存在于 `process` 的块改挂到当前 step。流式思考块在 delta 阶段
    /// 用「上一个事件的 step」归组，等它的 `assistant_message` 带着真 step 号
    /// 到达时用这个办法纠正——否则思考会与它本轮的工具拆到两个折叠单元。
    pub(crate) fn move_process_to_current_step(&mut self, turn: usize, index: usize) {
        let step = self.current_step;
        let steps = &mut self.turns[turn].steps;
        for group in steps.iter_mut() {
            group.blocks.retain(|block| *block != index);
        }
        // 移出后可能留下空 group（例如暂挂在 step 0 的），清掉避免渲染空折叠条。
        steps.retain(|group| !group.blocks.is_empty());
        if let Some(group) = steps.iter_mut().find(|group| group.step == step) {
            group.blocks.push(index);
        } else {
            steps.push(Step {
                step,
                blocks: vec![index],
                started_at: None,
                ended_at: None,
            });
        }
    }

    pub(crate) fn push_input(&mut self, block: Block) -> usize {
        let index = self.append_block(block);
        match self.current_turn {
            Some(turn) => {
                if self.turns[turn].input_block.is_none() {
                    self.turns[turn].input_block = Some(index);
                } else {
                    self.turns[turn].process.push(index);
                }
            }
            None => self.loose_blocks.push(index),
        }
        index
    }

    pub(crate) fn close_turn(
        &mut self,
        event: &Event,
        status: TurnStatus,
        usage: Usage,
        cost_usd: f64,
        pause: Option<PauseInfo>,
    ) {
        // 排队追加的消息被拆成独立 turn 后，一次 run 可能同时开着多个 turn
        // （A 和插入其中的 B）；`turn_ended` 属于整个 run，把仍开着的全部收口。
        self.current_turn = None;
        self.retry = None;
        let ts = event.ts;
        for turn in &mut self.turns {
            if turn.ended_at.is_none() {
                turn.ended_at = Some(ts.max(turn.started_at));
                turn.status = Some(status);
                turn.usage = usage.clone();
                turn.cost_usd = cost_usd;
                turn.pause = pause.clone();
            } else if turn.superseded {
                // 被新消息拆出的旧轮在 split 时已封口（保留各自的 ended_at，
                // 耗时算到新消息插入那一刻）；run 的最终状态与用量仍归它，
                // 与未拆分的投影保持一致。
                turn.status = Some(status);
                turn.usage = usage.clone();
                turn.cost_usd = cost_usd;
                turn.pause = pause.clone();
            }
        }
    }

    /// 历史事件重放结束后调用。
    ///
    /// 重放里的 `TurnStarted` 只说明“当时开始过”，不代表这个进程里现在
    /// 还有 turn 在跑。恢复被中断的会话时日志没有对应的 `TurnEnded`，
    /// 不复位就会一直显示“运行中”，还会挡住输入和切换会话。
    pub fn finish_replay(&mut self) {
        self.status.running = false;
        self.restoring = false;
        self.retry = None;
        // 日志可能停在 `turn_started`（进程在 turn 中途退出，没有 TurnEnded）。
        // 用最后一个事件的时间戳把仍开着的 turn（含排队追加拆出的）全部封口，
        // 否则它们会一直显示“running”，耗时持续累加，执行过程也永远打不开。
        let ended = self.last_ts;
        self.current_turn = None;
        for turn in &mut self.turns {
            if turn.ended_at.is_none() {
                turn.ended_at = Some(ended.unwrap_or(turn.started_at).max(turn.started_at));
                turn.status = Some(TurnStatus::Cancelled);
            }
        }
    }

    /// 引擎在发出 `TurnEnded` 之前就结束了（运行失败/被中断）时收口仍开着的
    /// turn（含排队追加拆出的）。
    ///
    /// 没有这一步，`Turn::running()` 会一直是 true：卡片上的耗时不停增长，
    /// 执行过程被强制展开而无法折叠。
    pub fn abort_turn(&mut self, status: TurnStatus) {
        self.restoring = false;
        self.retry = None;
        let ended = OffsetDateTime::now_utc();
        self.current_turn = None;
        for turn in &mut self.turns {
            if turn.ended_at.is_none() {
                turn.ended_at = Some(ended.max(turn.started_at));
                turn.status = Some(status);
            }
        }
        self.status.running = false;
    }

    /// The row for `call_id`, if the call is still in the transcript.
    pub fn tool(&self, call_id: &str) -> Option<&ToolEntry> {
        self.blocks.iter().rev().find_map(|block| match block {
            Block::Tool(tool) if tool.call_id == call_id => Some(tool.as_ref()),
            _ => None,
        })
    }

    pub(crate) fn tool_mut(&mut self, call_id: &str) -> Option<&mut ToolEntry> {
        self.blocks.iter_mut().rev().find_map(|block| match block {
            Block::Tool(tool) if tool.call_id == call_id => Some(tool.as_mut()),
            _ => None,
        })
    }
}

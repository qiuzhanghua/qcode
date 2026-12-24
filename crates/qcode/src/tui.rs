//! Terminal frontend: crossterm setup, the event loop, and the channel-based
//! approver that bridges `run_turn` and the UI.
//!
//! The state machine and renderer live in `qcode-tui`; this module owns the
//! parts that need a real terminal. The engine runs as a future polled by the
//! same select as keyboard input, so no `'static` task or shared ownership is
//! needed: events reach the UI through an unbounded channel, approvals travel
//! back through a one-shot.

use std::future::Future;
use std::io::{self, Stdout};
use std::path::PathBuf;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use qcode_core::approval::{Answer, ApprovalRequest, Approver};
use qcode_core::cost::Pricing;
use qcode_core::engine::{
    Delta, DeltaSink, EngineError, RunOptions, RunOutcome, TurnContext, run_turn,
};
use qcode_core::event::{Event, SessionStarted, TurnStatus};
use qcode_core::inbox::{SessionQueue, Submission};
use qcode_core::policy::Policy;
use qcode_core::provider::Provider;
use qcode_core::store::SessionStore;
use qcode_core::tool::{Tool, ToolRegistry};
use qcode_tools::subagent::SubagentTool;
use qcode_tui::{App, ApprovalPrompt, QuestionPrompt, SkillView, UiAction, render};
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use ratatui::crossterm::event::{
    self, Event as TermEvent, KeyCode, KeyEvent, KeyboardEnhancementFlags,
    PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

pub struct TuiOptions<'a> {
    pub store: &'a SessionStore,
    pub provider: Arc<dyn Provider>,
    pub tools: &'a ToolRegistry,
    pub policy: &'a Policy,
    pub workspace: PathBuf,
    pub provider_name: &'a str,
    pub model: &'a str,
    pub pricing: Option<Pricing>,
    pub max_cost_usd: Option<f64>,
    pub max_turns: u32,
    pub context_window: Option<u64>,
    pub agents_md: Option<String>,
    /// The session's skills. The index is read when a turn is built, not once at
    /// startup: a TTL refresh can add a skill mid-session (ADR-0108 §2).
    pub skill_index: Arc<qcode_tools::skills::SkillIndex>,
    /// Skills for the local `/skills` debug command.
    pub skills: Vec<SkillView>,
    /// Active sandbox backend name, shown in the status bar.
    pub sandbox: String,
    /// The config file this session was assembled from, if any.
    ///
    /// ADR-0103: the TUI never re-assembles, so a change to this file means the
    /// running sandbox and network policy are stale. Watched, not reloaded.
    pub config_path: Option<PathBuf>,
    /// Existing session to resume; `None` creates a new one.
    pub resume: Option<String>,
    /// Also snapshot the workspace before run_shell ([agent] snapshot_shell).
    pub snapshot_shell: bool,
    /// Egress proxy shared with tools and child agents.
    pub network: Option<qcode_core::network::SharedNetwork>,
    /// `[ui] busy_delivery`: queue a follow-up or steer it into the turn.
    pub busy_delivery: qcode_kernel::config::BusyDelivery,
}

enum TuiMsg {
    Event(Event),
    /// Progress from a child agent, rendered nested and not applied to the
    /// parent status machine.
    Child(Event),
    Delta(Delta),
    Key(KeyEvent),
    Approval {
        call_id: String,
        tool: String,
        summary: String,
        reason: String,
        rule: Option<String>,
        argv: Option<String>,
        cwd: Option<String>,
        reply: oneshot::Sender<Answer>,
    },
    Question {
        call_id: String,
        questions: Vec<qcode_core::question::QuestionItem>,
        intent: qcode_core::question::QuestionIntent,
        timeout_secs: Option<i64>,
        reply: oneshot::Sender<qcode_core::question::QuestionAnswer>,
    },
}

/// Bridges the engine's `Approver` port to the UI loop. The engine awaits a
/// one-shot; the UI answers it when the user presses y or n.
pub struct TuiApprover {
    tx: mpsc::UnboundedSender<TuiMsg>,
    /// Tools the user allowed for the rest of the session. A skill run asks for
    /// `run_shell` dozens of times; answering every one is friction, not
    /// safety, because a denial is one keystroke away either way.
    session_allowed: std::sync::Mutex<std::collections::BTreeSet<String>>,
}

impl TuiApprover {
    fn new(tx: mpsc::UnboundedSender<TuiMsg>) -> Self {
        Self {
            tx,
            session_allowed: std::sync::Mutex::new(std::collections::BTreeSet::new()),
        }
    }
}

#[async_trait]
impl Approver for TuiApprover {
    async fn approve(&self, request: &ApprovalRequest, cancel: CancellationToken) -> Answer {
        if self
            .session_allowed
            .lock()
            .map(|allowed| allowed.contains(&request.tool))
            .unwrap_or(false)
        {
            return Answer::Allow;
        }

        let (reply, answer) = oneshot::channel();
        if self
            .tx
            .send(TuiMsg::Approval {
                call_id: request.call_id.clone(),
                tool: request.tool.clone(),
                summary: request.summary.clone(),
                reason: request.reason.clone(),
                rule: request.rule_id.clone(),
                argv: request.argv.clone(),
                cwd: request.cwd.clone(),
                reply,
            })
            .is_err()
        {
            return Answer::Deny;
        }

        let answer = tokio::select! {
            biased;
            _ = cancel.cancelled() => Answer::Deny,
            answer = answer => answer.unwrap_or(Answer::Deny),
        };
        if answer == Answer::AllowSession
            && let Ok(mut allowed) = self.session_allowed.lock()
        {
            allowed.insert(request.tool.clone());
        }
        answer
    }
}

/// Bridges the engine's `Questioner` port to the TUI keyboard. A question owns
/// the input until answered or cancelled; the oneshot returns the batch.
pub struct TuiQuestioner {
    tx: mpsc::UnboundedSender<TuiMsg>,
}

impl TuiQuestioner {
    fn new(tx: mpsc::UnboundedSender<TuiMsg>) -> Self {
        Self { tx }
    }
}

impl std::fmt::Debug for TuiQuestioner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("TuiQuestioner")
    }
}

#[async_trait]
impl qcode_core::question::Questioner for TuiQuestioner {
    async fn ask(
        &self,
        request: &qcode_core::question::QuestionRequest,
        cancel: CancellationToken,
    ) -> qcode_core::question::QuestionAnswer {
        let (reply, answer) = oneshot::channel();
        if self
            .tx
            .send(TuiMsg::Question {
                call_id: request.call_id.clone(),
                questions: request.questions.clone(),
                intent: request.intent,
                timeout_secs: request.timeout,
                reply,
            })
            .is_err()
        {
            return qcode_core::question::QuestionAnswer::Cancelled;
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => qcode_core::question::QuestionAnswer::Cancelled,
            answer = answer => answer.unwrap_or(qcode_core::question::QuestionAnswer::Cancelled),
        }
    }
}

/// A question on screen in the TUI: the batch, the page, the selections so
/// far, and the oneshot the answer goes back through.
struct PendingQuestion {
    questions: Vec<qcode_core::question::QuestionItem>,
    index: usize,
    selected: Vec<Vec<usize>>,
    /// 每题「其他」自由输入模式：`o` 切换，进入后普通按键往 `customs` 里追加，
    /// Enter 确认并进入下一题。
    others: Vec<bool>,
    customs: Vec<String>,
    reply: oneshot::Sender<qcode_core::question::QuestionAnswer>,
}

impl PendingQuestion {
    fn current(&self) -> &qcode_core::question::QuestionItem {
        &self.questions[self.index]
    }

    fn toggle(&mut self, option: usize) {
        let multi = self.current().multi_select;
        let slot = &mut self.selected[self.index];
        if let Some(position) = slot.iter().position(|index| *index == option) {
            slot.remove(position);
        } else if multi {
            slot.push(option);
        } else {
            slot.clear();
            slot.push(option);
            // 单选选中真实选项即离开「其他」模式，并清掉已输入的自由文本。
            self.others[self.index] = false;
            self.customs[self.index].clear();
        }
    }

    fn current_other(&self) -> bool {
        self.others[self.index]
    }

    /// Toggle the current question's 「其他」 free-text mode: in a single-select
    /// question it replaces the picked option, in a multi-select one it
    /// supplements them.
    fn toggle_other(&mut self) {
        let slot = &mut self.others[self.index];
        *slot = !*slot;
        if !*slot {
            self.customs[self.index].clear();
        } else if !self.current().multi_select {
            self.selected[self.index].clear();
        }
    }

    fn push_custom(&mut self, c: char) {
        self.customs[self.index].push(c);
    }

    fn pop_custom(&mut self) {
        self.customs[self.index].pop();
    }

    /// Clear the current question and move on. `false` at the end of the batch.
    fn skip(&mut self) -> bool {
        self.selected[self.index].clear();
        self.customs[self.index].clear();
        self.others[self.index] = false;
        self.next()
    }

    fn next(&mut self) -> bool {
        if self.index + 1 < self.questions.len() {
            self.index += 1;
            true
        } else {
            false
        }
    }

    fn answers(&self) -> Vec<qcode_core::question::AnswerItem> {
        self.questions
            .iter()
            .enumerate()
            .map(|(i, question)| {
                let text = self.customs[i].trim();
                qcode_core::question::AnswerItem {
                    id: question.id.clone(),
                    selected: self.selected[i]
                        .iter()
                        .map(|index| question.options[*index].label.clone())
                        .collect(),
                    custom: if self.others[i] && !text.is_empty() {
                        Some(text.to_string())
                    } else {
                        None
                    },
                }
            })
            .collect()
    }

    fn submit(self) {
        let answers = self.answers();
        let _ = self
            .reply
            .send(qcode_core::question::QuestionAnswer::Answered(answers));
    }
}

/// A question owns the keyboard: digits pick options, `o` switches to the
/// 「其他」 free-text mode (then every printable key types into the buffer,
/// Backspace deletes, Enter confirms and advances), `s` skips, Enter
/// advances / submits the last one, Esc cancels. Returns `true` when the key
/// was consumed (always, while a question is up).
fn handle_question_key(
    pending: &mut Option<PendingQuestion>,
    display: &mut Option<QuestionPrompt>,
    key: &KeyEvent,
) -> bool {
    let Some(question) = pending.as_mut() else {
        return false;
    };
    match key.code {
        KeyCode::Char(c) if question.current_other() => {
            // 在「其他」自由输入模式下，普通按键追加进缓冲；缓冲为空时按 `o`
            // 退出该模式（回到选项）。
            if (c == 'o' || c == 'O') && question.customs[question.index].is_empty() {
                question.toggle_other();
            } else {
                question.push_custom(c);
            }
        }
        KeyCode::Backspace if question.current_other() => question.pop_custom(),
        KeyCode::Char(c) if c.is_ascii_digit() && c != '0' => {
            let option = (c as usize) - ('1' as usize);
            if option < question.current().options.len() {
                question.toggle(option);
            }
        }
        KeyCode::Char('o' | 'O') if !question.current().options.is_empty() => {
            question.toggle_other();
        }
        KeyCode::Char('s' | 'S') if !question.skip() => {
            if let Some(question) = pending.take() {
                question.submit();
            }
        }
        KeyCode::Char('s' | 'S') => {}
        KeyCode::Enter if !question.next() => {
            if let Some(question) = pending.take() {
                question.submit();
            }
        }
        KeyCode::Enter => {}
        KeyCode::Esc => {
            if let Some(question) = pending.take() {
                let _ = question
                    .reply
                    .send(qcode_core::question::QuestionAnswer::Cancelled);
            }
        }
        _ => {}
    }
    // 同步「其他」模式与输入缓冲到展示状态，渲染层据此显示正在输入的内容。
    if let Some(question) = pending.as_ref()
        && let Some(display) = display.as_mut()
    {
        display.others = question.others.clone();
        display.customs = question.customs.clone();
    }
    true
}

pub async fn run(options: TuiOptions<'_>) -> Result<(), Box<dyn std::error::Error>> {
    // 定时任务：TUI 能**登记**（任务定义是 store 里的纯数据），但没有调度时钟
    // ——驱动在 GUI 那边（ADR-0088 §1）。所以这里是「给 handle + 报心跳状态」，
    // 而不是从前那样干脆不给 handle、让工具报"服务不可用"。
    let tui_scheduler =
        std::sync::Arc::new(qcode_core::scheduler::Scheduler::new(options.store.clone()));
    let tui_driver =
        qcode_core::scheduler::DriverStatus::read(options.store, qcode_core::schedule::now_local());
    // Validate the session before touching the terminal.
    let history = options
        .resume
        .as_ref()
        .map(|id| options.store.repair_interrupted(id))
        .transpose()?;
    let session_id = match (&options.resume, &history) {
        (Some(id), Some(_)) => id.clone(),
        _ => {
            options
                .store
                .create_task(&SessionStarted {
                    model: options.model.to_string(),
                    provider: options.provider_name.to_string(),
                    cwd: options.workspace.display().to_string(),
                    version: env!("CARGO_PKG_VERSION").to_string(),
                    parent: None,
                })?
                .id
        }
    };

    let (tx, mut rx) = mpsc::unbounded_channel();
    let approver: Arc<dyn Approver> = Arc::new(TuiApprover::new(tx.clone()));
    let questioner: Arc<dyn qcode_core::question::Questioner> =
        Arc::new(TuiQuestioner::new(tx.clone()));
    let input = InputThread::spawn(tx.clone());
    let mut terminal = TerminalGuard::enter()?;

    // The child registry excludes `subagent`, so nesting stops at depth one;
    // it also drops the schedule tools, whose runtime driver only exists on the
    // GUI side (a sub-agent cannot create or manage scheduled tasks), and
    // `ask_user`, because interaction belongs to the runtime root (a sub-agent
    // reports its unanswered question to the parent model instead).
    let mut tools = options.tools.clone();
    let child_sender = tx.clone();
    let on_child: qcode_kernel::subagent::ChildEventSink = Arc::new(move |event: &Event| {
        let _ = child_sender.send(TuiMsg::Child(event.clone()));
    });
    // Pre-images for `/rollback`: same data dir as the session log.
    let snapshots = qcode_core::snapshot::SnapshotStore::at_data_dir(options.store.root())
        .with_shell(options.snapshot_shell);
    let runner = qcode_kernel::subagent::build(
        options.store,
        options.provider.clone(),
        tools.without(
            &[
                qcode_tools::schedule::SCHEDULE_TOOL_NAMES.as_slice(),
                qcode_tools::ask::ASK_USER_TOOL_NAMES.as_slice(),
                qcode_tools::goal::GOAL_TOOL_NAMES.as_slice(),
            ]
            .concat(),
        ),
        options.policy,
        approver.clone(),
        &options.workspace,
        options.model,
        options.context_window,
        options.pricing,
        options.network.clone(),
        Some(snapshots.clone()),
        options.agents_md.clone(),
        options.skill_index.prompt_section(),
        Some(on_child),
    );
    tools.extend([Arc::new(SubagentTool::new(runner)) as Arc<dyn Tool>]);

    let mut app = App::new(options.provider_name, options.model);
    app.steer_on_send = options.busy_delivery == qcode_kernel::config::BusyDelivery::Steer;
    app.skills = options.skills.clone();
    app.sandbox = options.sandbox.clone();
    app.context_window = options.context_window;
    if let Some(events) = &history {
        for event in events {
            app.apply(event);
        }
        // A resumed session is idle even if its last turn was interrupted.
        app.streaming.clear();
        app.status.running = false;
        app.status.provider = options.provider_name.to_string();
        app.status.model = options.model.to_string();
        app.push_notice(qcode_i18n::trp(
            "cli.tui.resumed_hint",
            &[session_id.as_str(), events.len().to_string().as_str()],
        ));
    } else {
        app.push_notice(qcode_i18n::trp(
            "cli.tui.new_session_hint",
            &[session_id.as_str()],
        ));
    }

    if app.steer_on_send {
        app.push_notice(
            "[ui] busy_delivery = steer: Enter while a turn runs pushes into it".to_string(),
        );
    }

    // Pasted images wait here until the next submit.
    let mut pending_images: Vec<qcode_core::engine::AttachmentSource> = Vec::new();
    let mut cancel = CancellationToken::new();
    let mut pending_approval: Option<(String, oneshot::Sender<Answer>)> = None;
    let mut pending_question: Option<PendingQuestion> = None;
    let mut engine_running = false;
    let mut engine: Pin<Box<dyn Future<Output = Result<RunOutcome, EngineError>> + '_>> =
        Box::pin(std::future::pending());

    // Coalesce stream deltas into at most one draw per frame (60Hz).
    let mut ticker = tokio::time::interval(Duration::from_millis(16));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut dirty = true;

    // ADR-0103: this process cannot re-assemble its kernel, so a config edit
    // would silently leave the old `[sandbox]`/`[network]` in force. Watch the
    // file and say so once. Checked against the ticker rather than every frame:
    // a `stat` at 60Hz is pointless I/O for something a human just saved.
    let mut config_watch =
        qcode_kernel::config_watch::ConfigWatch::new(options.config_path.clone());
    let mut config_watch_ticks: u32 = 0;

    // Follow-up queue shared with the engine: a message sent while a turn runs
    // waits here (or is steered into the running turn's next step).
    let queue = SessionQueue::new();

    // Start one turn on the engine task. Steering is claimed by the engine at
    // every step boundary; a follow-up is claimed after the turn ends.
    macro_rules! start_turn {
        ($text:expr, $attachments:expr) => {{ start_turn!($text, $attachments, None, None) }};
        ($text:expr, $attachments:expr, $continuation:expr) => {{ start_turn!($text, $attachments, $continuation, None) }};
        ($text:expr, $attachments:expr, $continuation:expr, $goal_round:expr) => {{
            // A fresh token per turn: cancelling one turn must not poison the
            // next one.
            cancel = CancellationToken::new();
            pending_approval = None;
            pending_question = None;
            engine_running = true;
            let input: String = $text;
            let attachments = $attachments;
            let turn_cancel = cancel.clone();
            let sender = tx.clone();
            let delta_sender = tx.clone();
            let task_inbox = queue.inbox();
            engine = Box::pin(run_turn(
                TurnContext {
                    store: options.store,
                    provider: options.provider.as_ref(),
                    tools: &tools,
                    policy: options.policy,
                    approver: approver.as_ref(),
                    snapshots: Some(&snapshots),
                    scheduler: Some(tui_scheduler.clone()),
                    // TUI 没有调度时钟：登记由 `tui_scheduler` 完成，触发要
                    // 看心跳里有没有 GUI 在跑（ADR-0088 §2）。
                    driver: tui_driver,
                    questioner: Some(questioner.clone()),
                },
                RunOptions {
                    session_id: &session_id,
                    model: options.model,
                    input,
                    cwd: options.workspace.clone(),
                    max_turns: options.max_turns,
                    cancel: turn_cancel,
                    pricing: options.pricing,
                    max_cost_usd: options.max_cost_usd,
                    on_delta: Some(DeltaSink::new(move |delta| {
                        let _ = delta_sender.send(TuiMsg::Delta(delta));
                    })),
                    context_window: options.context_window,
                    agents_md: options.agents_md.clone(),
                    skills: options.skill_index.prompt_section(),
                    network: options.network.clone(),
                    attachments,
                    inbox: Some(task_inbox),
                    continuation: $continuation,
                    scheduled: None,
                    goal_round: $goal_round,
                },
                move |event| {
                    let _ = sender.send(TuiMsg::Event(event.clone()));
                },
            ));
        }};
    }

    let loop_result: Result<(), Box<dyn std::error::Error>> = loop {
        tokio::select! {
            biased;
            _ = ticker.tick() => {
                // ADR-0103: every ~60th frame (≈1s) ask whether the config file
                // moved. `changed` reports once, so the warning cannot repeat.
                config_watch_ticks += 1;
                if config_watch_ticks >= 60 {
                    config_watch_ticks = 0;
                    if let Some(path) = config_watch.changed() {
                        let warning = qcode_kernel::config_watch::ConfigWatch::warning(path);
                        tracing::warn!("{warning}");
                        app.notice(warning);
                        dirty = true;
                    }
                }
                if dirty {
                    if let Err(err) = terminal.terminal.draw(|frame| render(frame, &app)) {
                        break Err(err.into());
                    }
                    dirty = false;
                }
            }
            message = rx.recv() => {
                dirty = true;
                let Some(message) = message else { break Ok(()) };
                match message {
                    TuiMsg::Event(event) => app.apply(&event),
                    TuiMsg::Child(event) => app.apply_child(&event),
                    TuiMsg::Key(key) => {
                        // A pending question owns the keyboard until answered.
                        if pending_question.is_some() {
                            handle_question_key(&mut pending_question, &mut app.question, &key);
                            if pending_question.is_none() {
                                app.question = None;
                            }
                            continue;
                        }
                        let Some(press) = qcode_tui::translate(key) else {
                            continue;
                        };
                        let action = match press {
                            qcode_tui::KeyPress::Input(event) => app.handle_input(event),
                            qcode_tui::KeyPress::Action(action) => app.handle_action(action),
                        };
                        let Some(action) = action else { continue };
                        match action {
                            UiAction::Submit(text) => match queue.submit(
                                text,
                                std::mem::take(&mut pending_images),
                                engine_running,
                            ) {
                                Submission::Start(message) => {
                                    start_turn!(message.text, message.attachments)
                                }
                                Submission::Queued => {}
                            },
                            UiAction::Queue(text) => {
                                // Sent while a turn was running: it becomes its
                                // own turn once the current one ends.
                                queue.submit(text, std::mem::take(&mut pending_images), true);
                                app.status.queued = queue.queued().len();
                                app.push_notice(qcode_i18n::trp(
                                    "tui.notice.queued",
                                    &[app.status.queued.to_string().as_str()],
                                ));
                            }
                            UiAction::Steer(text) => {
                                // Lands at the running turn's next step boundary.
                                match queue.steer(
                                    text,
                                    std::mem::take(&mut pending_images),
                                    engine_running,
                                ) {
                                    Some(_) => {
                                        app.status.steering = queue.pending_step().len();
                                        app.push_notice(qcode_i18n::trp(
                                            "tui.notice.steering_added",
                                            &[app.status.steering.to_string().as_str()],
                                        ));
                                    }
                                    None => app.push_notice(qcode_i18n::tr("tui.notice.no_turn").into_owned()),
                                }
                            }
                            UiAction::Approve {
                                call_id,
                                allow,
                                session,
                            } => {
                                if let Some((pending_call, reply)) = pending_approval.take()
                                    && pending_call == call_id
                                {
                                    let _ = reply.send(match (allow, session) {
                                        (true, true) => Answer::AllowSession,
                                        (true, false) => Answer::Allow,
                                        (false, _) => Answer::Deny,
                                    });
                                }
                            }
                            UiAction::PasteImage => match qcode_image::clipboard::read_image() {
                                Ok(image) => {
                                    use base64::Engine as _;
                                    let size_kb = image.png.len() / 1024;
                                    pending_images.push(
                                        qcode_core::engine::AttachmentSource::Inline(
                                            qcode_core::engine::Attachment {
                                                mime_type: "image/png".to_string(),
                                                data_base64: base64::engine::general_purpose::STANDARD
                                                    .encode(&image.png),
                                            },
                                        ),
                                    );
                                    app.push_notice(qcode_i18n::trp(
                                        "tui.notice.image_attached",
                                        &[
                                            image.width.to_string().as_str(),
                                            image.height.to_string().as_str(),
                                            size_kb.to_string().as_str(),
                                            pending_images.len().to_string().as_str(),
                                        ],
                                    ));
                                }
                                Err(error) => app.push_notice(qcode_i18n::trp(
                                        "tui.notice.paste_failed",
                                        &[error.to_string().as_str()],
                                    )),
                            },
                            UiAction::QueueList => {
                                let items = queue.queued();
                                if items.is_empty() {
                                    app.push_notice(qcode_i18n::tr("tui.notice.queue_empty").into_owned());
                                } else {
                                    for (index, item) in items.iter().enumerate() {
                                        app.push_notice(format!(
                                            "{}. {}",
                                            index + 1,
                                            preview(&item.text)
                                        ));
                                    }
                                }
                            }
                            UiAction::QueueSteer(position) => {
                                match queue.steer_at(position - 1, engine_running) {
                                    Some(message) => {
                                        app.status.queued = queue.queued().len();
                                        app.status.steering = queue.pending_step().len();
                                        app.push_notice(qcode_i18n::trp(
                                            "tui.notice.steering_preview",
                                            &[preview(&message.text).as_str()],
                                        ));
                                    }
                                    None if !engine_running => {
                                        app.push_notice(qcode_i18n::tr("tui.notice.no_turn").into_owned())
                                    }
                                    None => app.push_notice(qcode_i18n::trp(
                                        "tui.notice.no_queued_message",
                                        &[position.to_string().as_str()],
                                    )),
                                }
                            }
                            UiAction::SteeringList => {
                                let items = queue.pending_step();
                                if items.is_empty() {
                                    app.push_notice(qcode_i18n::tr("tui.notice.steering_empty").into_owned());
                                } else {
                                    for (index, item) in items.iter().enumerate() {
                                        app.push_notice(qcode_i18n::trp(
                                            "tui.notice.steering_item",
                                            &[
                                                (index + 1).to_string().as_str(),
                                                preview(&item.text).as_str(),
                                            ],
                                        ));
                                    }
                                }
                            }
                            UiAction::SteeringUndo(position) => {
                                let id = position
                                    .checked_sub(1)
                                    .and_then(|index| queue.pending_step().into_iter().nth(index))
                                    .map(|item| item.id);
                                match id.and_then(|id| queue.unsteer(&id)) {
                                    Some(message) => {
                                        app.status.queued = queue.queued().len();
                                        app.status.steering = queue.pending_step().len();
                                        app.push_notice(qcode_i18n::trp(
                                            "tui.notice.returned_to_queue",
                                            &[
                                                preview(&message.text).as_str(),
                                                app.status.queued.to_string().as_str(),
                                            ],
                                        ));
                                    }
                                    None => app.push_notice(qcode_i18n::trp(
                                        "tui.notice.no_steering_item",
                                        &[position.to_string().as_str()],
                                    )),
                                }
                            }
                            UiAction::QueueDrop(position) => match queue.remove_at(position - 1) {
                                Some(message) => {
                                    app.status.queued = queue.queued().len();
                                    app.push_notice(qcode_i18n::trp(
                                        "tui.notice.dropped",
                                        &[
                                            preview(&message.text).as_str(),
                                            app.status.queued.to_string().as_str(),
                                        ],
                                    ));
                                }
                                None => app.push_notice(qcode_i18n::trp(
                                    "tui.notice.no_queued_message",
                                    &[position.to_string().as_str()],
                                )),
                            },
                            UiAction::Daemon(verb) => {
                                // 三个动词与 `qc daemon` 一一对应（ADR-0098 §6）。
                                // 一次只做一件、只报一句：TUI 是「跑一个会话」的地方，
                                // 不是管理面——所以这里没有状态表，只有一行结论。
                                let user_dir = qcode_kernel::data_dir_hint(None);
                                match verb {
                                    qcode_tui::DaemonVerb::Status => {
                                        let watch = qcode_core::daemon::Watch::read(
                                            options.store,
                                            &user_dir,
                                        );
                                        let daemon = match &watch.daemon {
                                            qcode_core::daemon::Presence::Running => {
                                                "daemon: running"
                                            }
                                            qcode_core::daemon::Presence::Absent => {
                                                "daemon: not running"
                                            }
                                            qcode_core::daemon::Presence::Unknown(_) => {
                                                "daemon: unknown"
                                            }
                                        };
                                        app.push_notice(format!(
                                            "{daemon} · {}",
                                            qcode_core::scheduler::driver_footer(watch.driver)
                                        ));
                                    }
                                    qcode_tui::DaemonVerb::Start => {
                                        // 已经有一个就别再来一个：`start` 在那种情况下
                                        // 会印一句「already running」并退出，而那句话
                                        // 在 TUI 里只会变成一条吓人的通知。
                                        match qcode_core::daemon::presence(&user_dir) {
                                            qcode_core::daemon::Presence::Running => app
                                                .push_notice(
                                                    qcode_i18n::tr("tui.notice.daemon_already_running").as_ref()
                                                        .to_string(),
                                                ),
                                            _ => match qcode_core::daemon::start(
                                                options.store.root(),
                                                None,
                                            ) {
                                                Ok(pid) => app.push_notice(qcode_i18n::trp(
                                                    "tui.notice.daemon_started",
                                                    &[pid.to_string().as_str()],
                                                )),
                                                Err(error) => app.push_notice(qcode_i18n::trp(
                                                    "tui.notice.cannot_start_daemon",
                                                    &[error.to_string().as_str()],
                                                )),
                                            },
                                        }
                                    }
                                    qcode_tui::DaemonVerb::Stop => {
                                        match qcode_core::daemon::stop(&user_dir) {
                                            Ok(true) => app.push_notice(
                                                qcode_i18n::tr("tui.notice.daemon_stopped").as_ref()
                                                    .to_string(),
                                            ),
                                            // 没有在跑不是错误：用户的意图已经满足。
                                            Ok(false) => app
                                                .push_notice(qcode_i18n::tr("tui.notice.daemon_was_not_running").into_owned()),
                                            Err(error) => app.push_notice(qcode_i18n::trp(
                                                "tui.notice.cannot_stop_daemon",
                                                &[error.to_string().as_str()],
                                            )),
                                        }
                                    }
                                }
                            }
                            UiAction::Continue => {
                                // The engine reads the paused turn from the log
                                // and numbers this window itself, so nothing the
                                // UI believes about windows can forge a budget
                                // (ADR-0060 §2.11).
                                if engine_running {
                                    app.status.running = false;
                                    app.push_notice(qcode_i18n::tr("tui.notice.turn_busy").into_owned());
                                } else {
                                    let paused =
                                        app.paused_turn().and_then(|turn| turn.pause.clone());
                                    match paused {
                                        Some(_) => start_turn!(
                                            qcode_core::engine::CONTINUE_PROMPT.to_string(),
                                            Vec::new(),
                                            Some(qcode_core::event::Continuation::default())
                                        ),
                                        None => app.push_notice(
                                            qcode_i18n::tr("tui.notice.nothing_paused")
                                                .into_owned(),
                                        ),
                                    }
                                }
                            }
                            UiAction::WrapUp => {
                                if engine_running {
                                    app.status.running = false;
                                    app.push_notice(qcode_i18n::tr("tui.notice.turn_busy").into_owned());
                                } else {
                                    start_turn!(
                                        qcode_core::engine::WRAP_UP_PROMPT.to_string(),
                                        Vec::new()
                                    )
                                }
                            }
                            UiAction::Cancel => cancel.cancel(),
                            UiAction::Checkpoints => {
                                let turns = snapshots.turns(&session_id).unwrap_or_default();
                                if turns.is_empty() {
                                    app.push_notice(
                                        qcode_i18n::tr("tui.notice.no_checkpoints").as_ref()
                                            .to_string(),
                                    );
                                } else {
                                    for turn in turns {
                                        let files = snapshots
                                            .files(&session_id, turn)
                                            .unwrap_or_default();
                                        app.push_notice(qcode_i18n::trp(
                                            "tui.notice.turn_files",
                                            &[
                                                turn.to_string().as_str(),
                                                files.len().to_string().as_str(),
                                                files.join(", ").as_str(),
                                            ],
                                        ));
                                    }
                                }
                            }
                            UiAction::Rollback(turn) => {
                                match snapshots.restore(&session_id, turn, &options.workspace) {
                                    Ok(report) => app.push_notice(qcode_i18n::trp(
                                        "tui.notice.rolled_back",
                                        &[
                                            turn.to_string().as_str(),
                                            report.restored.to_string().as_str(),
                                            report.deleted.to_string().as_str(),
                                            format!("{:?}", report.turns).as_str(),
                                        ],
                                    )),
                                    Err(error) => {
                                        app.push_notice(qcode_i18n::trp(
                                            "tui.notice.rollback_failed",
                                            &[error.to_string().as_str()],
                                        ))
                                    }
                                }
                            }
                            UiAction::Quit => {
                                // Only a live turn needs the shutdown grace: an
                                // idle TUI must quit immediately.
                                if engine_running {
                                    cancel.cancel();
                                    let _ = tokio::time::timeout(
                                        Duration::from_secs(3),
                                        &mut engine,
                                    )
                                    .await;
                                }
                                break Ok(());
                            }
                        }
                    }
                    TuiMsg::Delta(delta) => app.apply_delta(&delta),
                    TuiMsg::Approval {
                        call_id,
                        tool,
                        summary,
                        reason,
                        rule,
                        argv,
                        cwd,
                        reply,
                    } => {
                        // Child agents do not forward their tool events, so the
                        // prompt has to come from the approval request itself.
                        app.approval = Some(ApprovalPrompt {
                            call_id: call_id.clone(),
                            tool,
                            summary,
                            reason,
                            rule,
                            argv,
                            cwd,
                        });
                        pending_approval = Some((call_id, reply));
                    }
                    TuiMsg::Question {
                        call_id,
                        questions,
                        intent,
                        timeout_secs,
                        reply,
                    } => {
                        let count = questions.len();
                        app.question = Some(QuestionPrompt {
                            call_id: call_id.clone(),
                            questions: questions.clone(),
                            intent,
                            timeout_secs,
                            others: vec![false; count],
                            customs: vec![String::new(); count],
                        });
                        pending_question = Some(PendingQuestion {
                            questions,
                            index: 0,
                            selected: vec![Vec::new(); count],
                            others: vec![false; count],
                            customs: vec![String::new(); count],
                            reply,
                        });
                    }
                }
            }
            result = &mut engine => {
                dirty = true;
                engine = Box::pin(std::future::pending());
                engine_running = false;
                let can_continue = match &result {
                    Err(error) => {
                        app.streaming.clear();
                        app.status.running = false;
                        app.status.last = Some(TurnStatus::Failed);
                        app.push_notice(qcode_i18n::trp(
                            "tui.notice.engine_error",
                            &[error.to_string().as_str()],
                        ));
                        false
                    }
                    Ok(outcome) => outcome.pause.is_none() && !outcome.cancelled,
                };
                // A follow-up queued while the turn ran starts its own turn now;
                // leftover steering was promoted to that queue by the engine.
                if let Some(message) = queue.finish() {
                    start_turn!(message.text, message.attachments);
                } else if can_continue
                    // goal 自动续跑：目标仍 active 且未达轮次上限时，注入续跑
                    // 消息再开一轮（与 CLI/GUI 同一条决策函数，保证行为一致）。
                    // 排队消息优先：用户的新指令先于自动续跑。
                    && let Ok(events) = options.store.load(&session_id)
                    && let Some(round) = qcode_core::goal::should_continue(&events)
                {
                    start_turn!(
                        qcode_core::goal::CONTINUE_PROMPT.to_string(),
                        Vec::new(),
                        None,
                        Some(qcode_core::goal::GoalRound { round })
                    );
                }
                app.status.queued = queue.queued().len();
                app.status.steering = queue.pending_step().len();
            }
        }
    };

    drop(input);
    terminal.restore();
    loop_result
}

/// One-line preview for queue notices.
fn preview(text: &str) -> String {
    text.replace('\n', " ").chars().take(60).collect()
}

struct TerminalGuard {
    terminal: Terminal<CrosstermBackend<Stdout>>,
    restored: bool,
}

/// Restore the terminal before a panic message is printed.
///
/// The default hook writes to stderr, which inside the alternate screen is a
/// buffer thrown away on restore: a panic during the first frame looked like
/// "the TUI silently exited" with no message at all. Leaving the screen first
/// keeps the message where the user can read it.
fn install_panic_hook() {
    use std::sync::Once;
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let default_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let mut stdout = io::stdout();
            let _ = execute!(stdout, PopKeyboardEnhancementFlags, LeaveAlternateScreen);
            let _ = disable_raw_mode();
            default_hook(info);
        }));
    });
}

impl TerminalGuard {
    fn enter() -> io::Result<Self> {
        enable_raw_mode()?;
        let mut stdout = io::stdout();
        if let Err(err) = execute!(stdout, EnterAlternateScreen) {
            let _ = disable_raw_mode();
            return Err(err);
        }
        install_panic_hook();

        // Progressive keyboard enhancement is a nicety: it makes Shift+Enter
        // and Esc arrive as distinct keys. The legacy Windows console API does
        // not implement it and answers with an error, which must not abort the
        // TUI — Ctrl-N still inserts a newline there.
        if let Err(err) = execute!(
            stdout,
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        ) {
            tracing::debug!(%err, "terminal has no keyboard enhancement; Ctrl-N for newline");
        }

        match Terminal::new(CrosstermBackend::new(stdout)) {
            Ok(terminal) => Ok(Self {
                terminal,
                restored: false,
            }),
            Err(err) => {
                let mut stdout = io::stdout();
                let _ = execute!(stdout, LeaveAlternateScreen);
                let _ = disable_raw_mode();
                Err(err)
            }
        }
    }

    fn restore(&mut self) {
        if self.restored {
            return;
        }
        let _ = disable_raw_mode();
        let _ = execute!(
            self.terminal.backend_mut(),
            PopKeyboardEnhancementFlags,
            LeaveAlternateScreen
        );
        let _ = self.terminal.show_cursor();
        self.restored = true;
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        self.restore();
    }
}

/// Blocking crossterm reads on their own thread keep the async loop responsive
/// without depending on crossterm's optional event-stream feature.
struct InputThread {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl InputThread {
    fn spawn(tx: mpsc::UnboundedSender<TuiMsg>) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let handle = std::thread::spawn(move || {
            while !thread_stop.load(Ordering::SeqCst) {
                match event::poll(Duration::from_millis(50)) {
                    Ok(true) => match event::read() {
                        Ok(TermEvent::Key(key)) => {
                            if tx.send(TuiMsg::Key(key)).is_err() {
                                break;
                            }
                        }
                        // Resize and mouse events are handled by the next draw.
                        Ok(_) => {}
                        Err(_) => break,
                    },
                    Ok(false) => {}
                    Err(_) => break,
                }
            }
        });
        Self {
            stop,
            handle: Some(handle),
        }
    }
}

impl Drop for InputThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(handle) = self.handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request() -> ApprovalRequest {
        ApprovalRequest {
            call_id: "call-1".to_string(),
            tool: "run_shell".to_string(),
            summary: "echo hi".to_string(),
            reason: "process execution".to_string(),
            rule_id: None,
            argv: Some("echo hi".to_string()),
            cwd: Some("/tmp".to_string()),
            workspace_roots: vec!["/tmp".to_string()],
            requested_scope: None,
            justification: None,
            judged: false,
            judge_reason: None,
        }
    }

    #[tokio::test]
    async fn approval_round_trips_through_the_channel() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let approver = TuiApprover::new(tx);
        let handle =
            tokio::spawn(
                async move { approver.approve(&request(), CancellationToken::new()).await },
            );

        let TuiMsg::Approval { call_id, reply, .. } = rx.recv().await.expect("approval message")
        else {
            panic!("unexpected message");
        };
        assert_eq!(call_id, "call-1");
        reply.send(Answer::Allow).expect("send answer");
        assert_eq!(handle.await.expect("join"), Answer::Allow);
    }

    #[tokio::test]
    async fn a_session_answer_stops_asking_for_that_tool() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let approver = std::sync::Arc::new(TuiApprover::new(tx));

        let first = {
            let approver = approver.clone();
            tokio::spawn(
                async move { approver.approve(&request(), CancellationToken::new()).await },
            )
        };
        let TuiMsg::Approval { reply, .. } = rx.recv().await.expect("approval message") else {
            panic!("unexpected message");
        };
        reply.send(Answer::AllowSession).expect("send answer");
        assert_eq!(first.await.expect("join"), Answer::AllowSession);

        // The second call is answered without another prompt.
        let second = approver.approve(&request(), CancellationToken::new()).await;
        assert_eq!(second, Answer::Allow);
        assert!(rx.try_recv().is_err(), "the UI should not be asked again");
    }

    #[tokio::test]
    async fn cancellation_denies_without_an_answer() {
        let (tx, mut rx) = mpsc::unbounded_channel();
        let approver = TuiApprover::new(tx);
        let cancel = CancellationToken::new();
        let turn_cancel = cancel.clone();
        let handle = tokio::spawn(async move { approver.approve(&request(), turn_cancel).await });

        let message = rx.recv().await.expect("approval message");
        cancel.cancel();
        assert_eq!(handle.await.expect("join"), Answer::Deny);
        drop(message);
    }

    #[tokio::test]
    async fn a_closed_ui_channel_denies() {
        let (tx, rx) = mpsc::unbounded_channel();
        drop(rx);
        let approver = TuiApprover::new(tx);
        let answer = approver.approve(&request(), CancellationToken::new()).await;
        assert_eq!(answer, Answer::Deny);
    }
}

//! The Backend port: everything the window needs from a kernel, local or remote.
//!
//! [`LocalBackend`] wraps the engine thread; a remote client implements the
//! same trait without changing the views.

use crate::Engine;
use crate::runtime;
use qcode_core::event::{Event, EventKind};
use qcode_core::question::AnswerItem;
use qcode_core::schedule::ScheduledTask;
use qcode_core::store::{SessionState, SessionStore, SessionSummary};
use qcode_core::task::{Root, Task};
use qcode_ui_bridge::{QueueOp, RaiseLimit, ScheduleOp, SessionEvent, UiCommand, channels};
use std::path::{Path, PathBuf};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender};

/// A Task view for the sidebar. Task:Session is 1:1, but the row keeps the
/// loaded log summary alongside the Task aggregate.
#[derive(Debug, Clone)]
pub struct TaskRow {
    pub task: Task,
    pub summary: SessionSummary,
    /// True when any message in the session log is a scheduled-task delivery
    /// (ADR-0059): the sidebar shows a clock mark on such tasks.
    pub has_scheduled: bool,
}

/// Whether the session log contains a scheduled-task delivery message.
fn has_scheduled_message(store: &SessionStore, id: &str) -> bool {
    store
        .load(id)
        .map(|events| {
            events.iter().any(|event| {
                matches!(&event.kind, EventKind::UserMessage(message) if message.scheduled.is_some())
            })
        })
        .unwrap_or(false)
}

/// One `[schedules.<name>]` entry as the sidebar needs it (ADR-0059 §1, §5).
///
/// The declaration plus its stored run state: the window shows "missed", not the
/// cron, and it never writes either half back to the config file.
#[derive(Debug, Clone)]
pub struct ScheduleRow {
    pub name: String,
    /// Verbatim cron string. Shown as written: the user edits this text, so
    /// translating it to prose would hide the thing they came to check
    /// (ADR-0063 §5).
    pub cron: String,
    /// The task it runs on; `None` when every fire creates its own.
    pub task: Option<String>,
    /// `new = true`: every fire makes a fresh task.
    pub new_task: bool,
    /// `queue` or `skip`, as configured.
    pub overlap: Option<String>,
    /// How long a scheduled turn's approval may sit unanswered.
    pub approval_timeout: Option<String>,
    /// `enabled = false` entries exist but never fire; they still get a row so
    /// the board shows them instead of hiding them (ADR-0063 §5).
    pub enabled: bool,
    pub next_fire_at: Option<qcode_core::schedule::PrimitiveDateTime>,
    /// 目标会话已经不在了（投递会一直 `Orphaned`）。
    pub orphaned: bool,
    pub missed_windows: u32,
    /// The entry could not be resolved at all (bad cron, no target, …).
    pub broken: Option<String>,
}

impl ScheduleRow {
    /// 从任务表里的一条任务投影出来（ADR-0093）。
    ///
    /// 只取「声明 + 运行事实」里**面板要看**的那几项。投递回执不在这里——那是
    /// 详情页的事，侧栏只需要「有没有事要说」。
    pub fn from_task(task: &qcode_core::schedule::ScheduledTask) -> Self {
        use qcode_core::schedule::{Overlap, Rule, Target, TaskStatus};
        let task_id = match &task.target {
            Target::Session { id } => Some(id.clone()),
            Target::NewOnce | Target::New => None,
        };
        Self {
            name: task.id.clone(),
            // 原文而不是解析后的规范形：`*/15` 与 `0,15,30,45` 解析成同一个 spec，
            // 显示成后者会让用户觉得「程序改了我的配置」（ADR-0063 §5）。
            cron: match &task.rule {
                Rule::Cron { expr } => expr.clone(),
                other => other.describe(),
            },
            task: task_id,
            new_task: matches!(task.target, Target::NewOnce | Target::New),
            overlap: Some(
                match task.overlap {
                    Overlap::Queue => "queue",
                    Overlap::Skip => "skip",
                }
                .to_string(),
            ),
            approval_timeout: task.approval_timeout.map(describe_timeout),
            enabled: task.status == TaskStatus::Active,
            next_fire_at: task.next_fire_at,
            orphaned: false,
            missed_windows: task.missed_windows,
            broken: None,
        }
    }

    /// What the task row says about this schedule, or `None` when there is
    /// nothing worth a reader's attention.
    pub fn hint(&self) -> Option<String> {
        if let Some(reason) = &self.broken {
            return Some(qcode_i18n::trp(
                "gui.schedule.hint.broken",
                &[reason.as_str()],
            ));
        }
        if self.orphaned {
            return Some(qcode_i18n::tr("gui.schedule.hint.orphaned").to_string());
        }
        if self.missed_windows > 0 {
            return Some(qcode_i18n::trp(
                "gui.schedule.hint.missed",
                &[self.missed_windows.to_string()],
            ));
        }
        None
    }
}

/// `300s` → `5m`。只为人读，不参与判定。
fn describe_timeout(timeout: std::time::Duration) -> String {
    let seconds = timeout.as_secs();
    match seconds {
        0 => "0".to_string(),
        s if s.is_multiple_of(3600) => format!("{}h", s / 3600),
        s if s.is_multiple_of(60) => format!("{}m", s / 60),
        s => format!("{s}s"),
    }
}

/// Everything the window needs from a kernel, local or remote.
///
/// P0 has exactly one implementation. The methods are synchronous because the
/// local backend only sends commands; the event channel carries the output.
pub trait Backend {
    /// Where new sessions record their cwd; not an ownership boundary.
    fn cwd(&self) -> &Path;
    fn tasks(&self) -> Result<Vec<TaskRow>, String>;
    /// Rows for the sidebar badge and the per-task hints, **derived from the task
    /// table** (ADR-0093). Empty when nothing is declared, so the sidebar needs no
    /// special case.
    fn schedules(&self) -> Vec<ScheduleRow> {
        Vec::new()
    }
    /// 运行时定时任务（含 config 迁移导入的条目）；空 = 未使用。
    fn schedule_tasks(&self) -> Vec<ScheduledTask> {
        Vec::new()
    }
    /// 定时任务的驱动现在是谁在推（ADR-0098 §2 的乒乓按钮与变灰都读它）。
    ///
    /// **两个粒度**：`driver` 是本数据目录，`daemon` 是这个用户。返回 `None` 的
    /// 实现（未装配 kernel 的后端）由此让界面退回「不知道」，而不是猜一个。
    fn driver_watch(&self) -> Option<qcode_core::daemon::Watch> {
        None
    }
    /// 对定时任务的操作（创建 / 编辑 / 暂停 / 恢复 / 立即执行 / 删除）。
    /// 结果经 `ScheduleChanged` / `ScheduleCreated` / `ScheduleNotice`
    /// 事件回传，不在本方法里返回。
    fn schedule_op(&mut self, _op: ScheduleOp) {}
    /// First user message in a session, for the sidebar.
    fn title(&self, _id: &str) -> Option<String> {
        None
    }
    /// Replace a Task's roots; persists a `roots_changed` event.
    fn set_roots(&mut self, id: &str, roots: Vec<Root>) -> Result<(), String>;
    /// Switch a Task's permission preset (含完全访问); persists an
    /// `access_preset_changed` event and writes through to the approval mode
    /// and the roots' access.
    fn set_access_preset(
        &mut self,
        id: &str,
        preset: qcode_core::task::AccessPreset,
    ) -> Result<(), String>;
    /// Persist an explicit task title.
    fn rename_task(&mut self, id: &str, title: String) -> Result<(), String>;
    /// Delete a task and its local session log/side outputs.
    fn delete_task(&mut self, id: &str) -> Result<(), String>;
    /// 会话级 GUI 状态（如「忽略超限提示」）。默认实现返回空态：非本地后端
    /// 没有会话旁挂文件可读写。
    fn session_state(&self, _id: &str) -> SessionState {
        SessionState::default()
    }
    fn set_session_state(&mut self, _id: &str, _state: SessionState) -> Result<(), String> {
        Ok(())
    }
    /// Start a draft. The first prompt creates the session log.
    fn new_session(&mut self);
    /// Load the transcript, then point the engine at the session.
    fn resume(&mut self, id: &str) -> Result<Vec<Event>, String>;
    /// Send a message to `session` (`None` = wherever the window is, i.e. a
    /// draft). The session is named explicitly because more than one turn can
    /// be live: a stale "current" must not post to the wrong task.
    fn prompt(
        &mut self,
        session: Option<&str>,
        text: String,
        attachments: Vec<qcode_core::engine::AttachmentSource>,
    );
    /// Continue the paused turn in a fresh budget window (ADR-0060). A no-op
    /// when nothing is paused.
    fn continue_turn(&mut self, _raise: Option<RaiseLimit>) {}
    /// Steer a message into the running turn's next step. A no-op when idle.
    fn steer(&mut self, _text: String, _attachments: Vec<qcode_core::engine::AttachmentSource>) {}
    /// One operation on a queued (next-turn) message: steer it into the
    /// running turn, move it, or drop it.
    fn queue_op(&mut self, _id: String, _op: QueueOp) {}
    fn answer(&mut self, call_id: String, allow: bool, session: bool);
    /// Answer an `ask_user` question. `session` names the task (`None` = the
    /// window's current one); `text` is the model-visible reply (the original
    /// questions plus the answers).
    fn answer_question(
        &mut self,
        _session: Option<String>,
        _call_id: String,
        _text: String,
        _answers: Vec<AnswerItem>,
    ) {
    }
    /// Stop `session`'s turn (`None` = the draft the engine is on). A session
    /// that is not running is a no-op (ADR-0058 §6).
    fn cancel(&mut self, session: Option<&str>);
    /// Stop every live session; the window calls this before quitting and then
    /// waits for each `TurnFinished`.
    fn cancel_all(&mut self);
    /// Change the provider+model for subsequent turns (grouped picker, V2.1).
    fn set_model(&mut self, provider: String, model: String);
    /// Model/provider currently active in the backend, for syncing after a
    /// settings rebuild.
    fn model(&self) -> Option<String> {
        None
    }
    fn provider(&self) -> Option<String> {
        None
    }
    /// Sandbox backend currently assembled, for the status bar. Synced after a
    /// settings rebuild exactly like `model`/`provider`; a backend that cannot
    /// report it (no kernel assembled) leaves the bar on the old value.
    fn sandbox(&self) -> Option<String> {
        None
    }
    /// Whether the route in use can take pictures at all.
    ///
    /// `None` = unknown (no kernel assembled). The composer asks before it lets
    /// a picture sit there silently: when this is `false` the engine replaces
    /// every image with "[image omitted: this model accepts text only]" before
    /// the request, so the user would otherwise find out only from a model that
    /// describes the placeholder instead of the screenshot.
    fn images(&self) -> Option<bool> {
        None
    }
    fn try_recv(&mut self) -> Option<SessionEvent>;
    /// The live skill index, when a kernel is assembled (ADR-0110 §2).
    ///
    /// The settings window lists skills from here rather than discovering them
    /// itself: skills served over MCP only exist after a connection, and a
    /// settings window must not open one just to draw a list. `None` means
    /// "no kernel": the caller falls back to a local discovery pass.
    fn skill_index(&self) -> Option<std::sync::Arc<qcode_tools::skills::SkillIndex>> {
        None
    }
    /// Build a fresh backend from the current configuration. The shell calls
    /// this when the config file changes, so saving Settings takes effect
    /// without restarting the process or flashing a new window.
    fn rebuild(&self) -> Result<Box<dyn Backend>, String> {
        // i18n:keep 内部不变量：只有不支持 reload 的后端才走到这里
        Err("this backend cannot reload".to_string())
    }

    /// The async path: the shell runs this on a background executor.
    fn rebuild_hook(&self) -> Option<RebuildFn> {
        None
    }

    /// True when a kernel is assembled; a false backend explains why prompts do
    /// nothing instead of dropping them.
    fn is_configured(&self) -> bool {
        true
    }
}

/// The window runs without a kernel: no config yet, so there is no provider to
/// assemble. Tasks stay readable because they live in the session store, which
/// does not need one.
pub struct UnconfiguredBackend {
    cwd: PathBuf,
    store: SessionStore,
    rebuild: Option<RebuildFn>,
    /// (id, last_seq) -> 该会话日志里有没有定时投递消息。日志没增长就不重读。
    scheduled_cache: std::cell::RefCell<std::collections::HashMap<String, (u64, bool)>>,
    /// (id, last_seq) -> 从日志重建的 Task。`store.task` 每次都要全量 load
    /// 整个日志；日志没增长就直接复用（否则每个任务一次完整读盘+解析）。
    task_cache: std::cell::RefCell<std::collections::HashMap<String, (u64, Task)>>,
}

impl UnconfiguredBackend {
    pub fn new(cwd: PathBuf, store: SessionStore) -> Self {
        Self {
            cwd,
            store,
            rebuild: None,
            scheduled_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            task_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
        }
    }

    pub fn with_rebuild(mut self, rebuild: RebuildFn) -> Self {
        self.rebuild = Some(rebuild);
        self
    }

    /// 会话日志里是否有定时投递消息，按 (id, last_seq) 缓存。
    ///
    /// 没有缓存时 `has_scheduled_message` 要 `store.load` 整个日志再逐事件扫
    /// 描；此前每次刷新任务列表都对每个任务全量读一遍（日志大、任务多时一次
    /// 切换几百毫秒都耗在这）。日志的 `last_seq` 没变就直接复用上次的结果。
    fn scheduled(&self, id: &str, last_seq: u64) -> bool {
        let cached = self.scheduled_cache.borrow().get(id).copied();
        if let Some((seq, value)) = cached
            && seq == last_seq
        {
            return value;
        }
        let value = has_scheduled_message(&self.store, id);
        self.scheduled_cache
            .borrow_mut()
            .insert(id.to_string(), (last_seq, value));
        value
    }

    /// 从日志重建的 Task，按 (id, last_seq) 缓存——语义同 `scheduled`：
    /// `store.task` 全量 load 日志重建，日志没增长就复用，避免每个任务
    /// 每次刷新都完整读盘。日志里没有 task 事件时返回 `None`，调用方退回
    /// legacy 摘要任务（那不需要 load）。
    fn cached_task(&self, id: &str, last_seq: u64) -> Option<Task> {
        let cached = self.task_cache.borrow().get(id).cloned();
        if let Some((seq, task)) = cached
            && seq == last_seq
        {
            return Some(task);
        }
        let task = self.store.task(id).ok()?;
        self.task_cache
            .borrow_mut()
            .insert(id.to_string(), (last_seq, task.clone()));
        Some(task)
    }
}

impl Backend for UnconfiguredBackend {
    fn cwd(&self) -> &Path {
        &self.cwd
    }

    fn tasks(&self) -> Result<Vec<TaskRow>, String> {
        let summaries = self.store.list().map_err(|error| error.to_string())?;
        Ok(summaries
            .into_iter()
            .filter_map(|summary| {
                let task = self
                    .cached_task(&summary.id, summary.last_seq)
                    .or_else(|| summary.legacy_task().ok())?;
                Some(TaskRow {
                    task,
                    has_scheduled: self.scheduled(&summary.id, summary.last_seq),
                    summary,
                })
            })
            .collect())
    }

    fn title(&self, id: &str) -> Option<String> {
        let events = self.store.load(id).ok()?;
        qcode_core::title::display_title(&events, &qcode_core::title::TitleConfig::default())
    }

    fn set_roots(&mut self, _id: &str, _roots: Vec<Root>) -> Result<(), String> {
        Err(qcode_i18n::tr("gui.err.not_configured").to_string())
    }

    fn set_access_preset(
        &mut self,
        _id: &str,
        _preset: qcode_core::task::AccessPreset,
    ) -> Result<(), String> {
        Err(qcode_i18n::tr("gui.err.not_configured").to_string())
    }

    fn rename_task(&mut self, id: &str, title: String) -> Result<(), String> {
        self.store
            .rename_task(id, title)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn delete_task(&mut self, id: &str) -> Result<(), String> {
        self.store
            .delete_session(id)
            .map_err(|error| error.to_string())
    }

    fn new_session(&mut self) {}

    fn resume(&mut self, id: &str) -> Result<Vec<Event>, String> {
        self.store.load(id).map_err(|error| error.to_string())
    }

    fn schedule_tasks(&self) -> Vec<ScheduledTask> {
        self.store.load_schedule_tasks()
    }

    /// 没有 kernel 也有定时任务表，所以按钮与变灰照常工作（ADR-0090：登记不需要
    /// 驱动）。这就是「灰但可编辑」在未配置状态下的样子——任务在，跑不了。
    fn driver_watch(&self) -> Option<qcode_core::daemon::Watch> {
        Some(qcode_core::daemon::Watch::read(
            &self.store,
            &qcode_kernel::data_dir_hint(None),
        ))
    }

    fn schedule_op(&mut self, _op: ScheduleOp) {}

    fn prompt(
        &mut self,
        _session: Option<&str>,
        _text: String,
        _attachments: Vec<qcode_core::engine::AttachmentSource>,
    ) {
    }
    fn steer(&mut self, _text: String, _attachments: Vec<qcode_core::engine::AttachmentSource>) {}

    fn answer(&mut self, _call_id: String, _allow: bool, _session: bool) {}

    fn cancel(&mut self, _session: Option<&str>) {}

    fn cancel_all(&mut self) {}

    fn set_model(&mut self, _provider: String, _model: String) {}

    fn try_recv(&mut self) -> Option<SessionEvent> {
        None
    }

    fn is_configured(&self) -> bool {
        false
    }

    fn rebuild(&self) -> Result<Box<dyn Backend>, String> {
        // i18n:keep 开发者才看得到的调用约定
        Err("rebuild is asynchronous; use rebuild_hook".to_string())
    }

    fn rebuild_hook(&self) -> Option<RebuildFn> {
        self.rebuild.clone()
    }
}

/// Rebuilds a backend from the current configuration.
///
/// The future is boxed because the result (`Box<dyn Backend>`) is not `Send`:
/// it carries the engine and its store, so the rebuild has to be awaited on the
/// UI thread's executor rather than a background one.
pub type RebuildFuture =
    std::pin::Pin<Box<dyn std::future::Future<Output = Result<Box<dyn Backend>, String>>>>;
pub type RebuildFn = std::sync::Arc<dyn Fn() -> RebuildFuture + Send + Sync>;

/// The in-process backend: engine thread + bridge + session store.
pub struct LocalBackend {
    cwd: PathBuf,
    model: String,
    provider: String,
    sandbox: String,
    /// 这个路由能不能收图片（`Resolved::images`，切模型时跟着换）。
    images: bool,
    /// 用来在切路由时重算上面那个值（与 `build_provider_for` 读同一份配置）。
    config_path: PathBuf,
    store: SessionStore,
    /// Entries that could not be resolved, so a typo is visible rather than
    /// looking like "no schedules configured".
    schedule_errors: Vec<(String, String)>,
    commands: UnboundedSender<UiCommand>,
    events: UnboundedReceiver<SessionEvent>,
    rebuild: Option<RebuildFn>,
    /// (id, last_seq) -> 该会话日志里有没有定时投递消息。日志没增长就不重读。
    scheduled_cache: std::cell::RefCell<std::collections::HashMap<String, (u64, bool)>>,
    /// (id, last_seq) -> 从日志重建的 Task。`store.task` 每次都要全量 load
    /// 整个日志；日志没增长就直接复用（否则每个任务一次完整读盘+解析）。
    task_cache: std::cell::RefCell<std::collections::HashMap<String, (u64, Task)>>,
    /// Kept so the settings window can list what this session actually has
    /// (ADR-0110 §2) — including skills served over MCP, which only exist
    /// after this backend's handshake.
    skill_index: std::sync::Arc<qcode_tools::skills::SkillIndex>,
}

/// Whether `route` can take pictures, resolved the same way `build_provider_for`
/// does: `providers.<route>.images` first, the catalog second, "text only" for a
/// route nobody knows.
///
/// `None` means the config could not be read or resolved at all — the caller
/// keeps the previous answer instead of claiming a capability it cannot check.
fn route_images(config_path: &Path, route: &str, model: &str) -> Option<bool> {
    route_images_with_env(config_path, route, model, &|key| std::env::var(key).ok())
}

/// [`route_images`] with the environment handed in instead of read from the
/// process.
///
/// The seam exists because `resolve` needs to know whether the route's
/// `api_key_env` is set, and a test that reads the real environment answers
/// differently on the developer's machine (a key is exported) than on CI (it is
/// not) — the 0.23.2 gate found exactly that: green locally, red on
/// `ubuntu-latest`. Same shape as `config::resolve`'s own `env` parameter.
fn route_images_with_env(
    config_path: &Path,
    route: &str,
    model: &str,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<bool> {
    let config = qcode_kernel::config::load(config_path).ok()?;
    let overrides = qcode_kernel::config::Overrides {
        provider: Some(route.to_string()),
        // 带上要切过去的模型：`resolve` 需要一个模型才能出结果，而调用方
        // 手上正好有它。
        model: (!model.is_empty()).then(|| model.to_string()),
        ..Default::default()
    };
    let resolved = qcode_kernel::config::resolve(&config, &overrides, env).ok()?;
    Some(resolved.images)
}

impl LocalBackend {
    pub fn new(engine: Engine) -> Self {
        let cwd = engine.workspace.clone();
        let model = engine.model.clone();
        let provider = engine.provider_name.clone();
        let sandbox = engine.sandbox.clone();
        let images = engine.provider.capabilities().images;
        let config_path = engine.config_path.clone();
        let store = engine.store.clone();
        let schedule_errors = engine.schedule_errors.clone();
        let skill_index = engine.skill_index.clone();
        let (ui, port) = channels();
        let commands = port.take_commands().expect("command receiver");
        runtime::spawn(engine, port, commands);
        Self {
            cwd,
            model,
            provider,
            sandbox,
            images,
            config_path,
            store,
            schedule_errors,
            commands: ui.commands,
            events: ui.events,
            rebuild: None,
            scheduled_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            task_cache: std::cell::RefCell::new(std::collections::HashMap::new()),
            skill_index,
        }
    }

    /// Attach the rebuild hook so a config change can replace this backend.
    pub fn with_rebuild(mut self, rebuild: RebuildFn) -> Self {
        self.rebuild = Some(rebuild);
        self
    }

    /// 会话日志里是否有定时投递消息，按 (id, last_seq) 缓存——语义与
    /// `UnconfiguredBackend::scheduled` 相同，见那里的注释。
    fn scheduled(&self, id: &str, last_seq: u64) -> bool {
        let cached = self.scheduled_cache.borrow().get(id).copied();
        if let Some((seq, value)) = cached
            && seq == last_seq
        {
            return value;
        }
        let value = has_scheduled_message(&self.store, id);
        self.scheduled_cache
            .borrow_mut()
            .insert(id.to_string(), (last_seq, value));
        value
    }

    /// 从日志重建的 Task，按 (id, last_seq) 缓存——语义同
    /// `UnconfiguredBackend::cached_task`，见那里的注释。
    fn cached_task(&self, id: &str, last_seq: u64) -> Option<Task> {
        let cached = self.task_cache.borrow().get(id).cloned();
        if let Some((seq, task)) = cached
            && seq == last_seq
        {
            return Some(task);
        }
        let task = self.store.task(id).ok()?;
        self.task_cache
            .borrow_mut()
            .insert(id.to_string(), (last_seq, task.clone()));
        Some(task)
    }

    fn send(&self, command: UiCommand) {
        let _ = self.commands.send(command);
    }
}

impl Backend for LocalBackend {
    fn cwd(&self) -> &Path {
        &self.cwd
    }

    /// 驱动状态（ADR-0098）——两个粒度都在 `Watch` 里：本目录的时钟、这个用户的 `qcd`。
    ///
    /// 每次调用都会探一次锁，所以调用方**必须**缓存（见 `Shell::driver_watch`）：
    /// 每帧问一次会把 render 变成文件系统调用。
    fn driver_watch(&self) -> Option<qcode_core::daemon::Watch> {
        Some(qcode_core::daemon::Watch::read(
            &self.store,
            &qcode_kernel::data_dir_hint(None),
        ))
    }

    /// Rows for the sidebar badge and the per-task hints, **derived from the task
    /// table** (ADR-0093).
    ///
    /// 以前这里读 sqlite 的 `schedules` 表（配置路径自己的运行状态）。现在
    /// `[schedules]` 只是任务表的来源之一、进度记在任务上，所以那张表不该再被读：
    /// 两套账本正是「同一个条目投两遍」的原因。
    fn schedules(&self) -> Vec<ScheduleRow> {
        let mut rows: Vec<ScheduleRow> = self
            .store
            .load_schedule_tasks()
            .into_iter()
            .filter(|task| task.origin == qcode_core::schedule::Origin::Config)
            .map(|task| {
                let mut row = ScheduleRow::from_task(&task);
                // 「目标会话还在不在」要读 store，而投影本身是纯函数。
                row.orphaned = row
                    .task
                    .as_ref()
                    .is_some_and(|id| self.store.task(id).is_err());
                row
            })
            .collect();
        for (name, reason) in &self.schedule_errors {
            rows.push(ScheduleRow {
                name: name.clone(),
                // A broken entry has no parsed config to show; the reason is the
                // only thing worth a reader's attention.
                cron: String::new(),
                task: None,
                new_task: false,
                overlap: None,
                approval_timeout: None,
                enabled: false,
                next_fire_at: None,
                orphaned: false,
                missed_windows: 0,
                broken: Some(reason.clone()),
            });
        }
        rows
    }

    fn rebuild(&self) -> Result<Box<dyn Backend>, String> {
        // i18n:keep 开发者才看得到的调用约定
        Err("rebuild is asynchronous; use rebuild_hook".to_string())
    }

    fn rebuild_hook(&self) -> Option<RebuildFn> {
        self.rebuild.clone()
    }

    fn tasks(&self) -> Result<Vec<TaskRow>, String> {
        let summaries = self.store.list().map_err(|error| error.to_string())?;
        let tasks = summaries
            .into_iter()
            // A sub-agent's session is a real session, but not a task the user
            // started (ADR-0087). It belongs to its parent's transcript, so the
            // sidebar must not list it as a peer.
            .filter(|summary| summary.started.parent.is_none())
            .filter_map(|summary| {
                let task = self
                    .cached_task(&summary.id, summary.last_seq)
                    .or_else(|| summary.legacy_task().ok())?;
                Some(TaskRow {
                    task,
                    has_scheduled: self.scheduled(&summary.id, summary.last_seq),
                    summary,
                })
            })
            .collect();
        Ok(tasks)
    }

    fn title(&self, id: &str) -> Option<String> {
        let events = self.store.load(id).ok()?;
        qcode_core::title::display_title(&events, &qcode_core::title::TitleConfig::default())
    }

    fn set_roots(&mut self, id: &str, roots: Vec<Root>) -> Result<(), String> {
        self.store
            .replace_roots(id, roots)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn set_access_preset(
        &mut self,
        id: &str,
        preset: qcode_core::task::AccessPreset,
    ) -> Result<(), String> {
        match self.store.set_access_preset(id, preset) {
            Ok(_) => Ok(()),
            // 回合持有会话锁：交给运行中的引擎在下一个 step 边界应用并落盘。
            Err(qcode_core::store::StoreError::Locked(_)) => {
                self.send(UiCommand::SetAccessPreset {
                    session: id.to_string(),
                    preset,
                });
                Ok(())
            }
            Err(error) => Err(error.to_string()),
        }
    }

    fn rename_task(&mut self, id: &str, title: String) -> Result<(), String> {
        self.store
            .rename_task(id, title)
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn delete_task(&mut self, id: &str) -> Result<(), String> {
        self.store
            .delete_session(id)
            .map_err(|error| error.to_string())
    }

    fn session_state(&self, id: &str) -> SessionState {
        self.store.read_session_state(id)
    }

    fn set_session_state(&mut self, id: &str, state: SessionState) -> Result<(), String> {
        self.store
            .write_session_state(id, &state)
            .map_err(|error| error.to_string())
    }

    fn new_session(&mut self) {
        self.send(UiCommand::NewSession);
    }

    fn schedule_tasks(&self) -> Vec<ScheduledTask> {
        self.store.load_schedule_tasks()
    }

    fn schedule_op(&mut self, op: ScheduleOp) {
        self.send(UiCommand::ScheduleOp(op));
    }

    fn resume(&mut self, id: &str) -> Result<Vec<Event>, String> {
        let events = self.store.load(id).map_err(|error| error.to_string())?;
        self.send(UiCommand::Resume { id: id.to_string() });
        Ok(events)
    }

    fn prompt(
        &mut self,
        session: Option<&str>,
        text: String,
        attachments: Vec<qcode_core::engine::AttachmentSource>,
    ) {
        self.send(UiCommand::Prompt {
            session: session.map(str::to_string),
            text,
            attachments,
        });
    }

    fn continue_turn(&mut self, raise: Option<RaiseLimit>) {
        self.send(UiCommand::Continue { raise });
    }

    fn steer(&mut self, text: String, attachments: Vec<qcode_core::engine::AttachmentSource>) {
        self.send(UiCommand::Steer { text, attachments });
    }

    fn queue_op(&mut self, id: String, op: QueueOp) {
        self.send(UiCommand::QueueOp { id, op });
    }

    fn answer(&mut self, call_id: String, allow: bool, session: bool) {
        self.send(UiCommand::Answer {
            call_id,
            allow,
            session,
        });
    }

    fn answer_question(
        &mut self,
        session: Option<String>,
        call_id: String,
        text: String,
        answers: Vec<AnswerItem>,
    ) {
        self.send(UiCommand::AnswerQuestion {
            session,
            call_id,
            text,
            answers,
        });
    }

    fn cancel(&mut self, session: Option<&str>) {
        self.send(UiCommand::Cancel {
            session: session.map(str::to_string),
        });
    }

    fn cancel_all(&mut self) {
        self.send(UiCommand::CancelAll);
    }

    fn set_model(&mut self, provider: String, model: String) {
        // 换路由就换了能力：从 deepseek 切到文本模型之后，输入框得当场知道
        // 「图不会送出去」，而不是等下一张图被换成占位串才让人发现。
        if provider != self.provider {
            self.images = route_images(&self.config_path, &provider, &model).unwrap_or(self.images);
        }
        self.provider = provider.clone();
        self.model = model.clone();
        self.send(UiCommand::SetModel { provider, model });
    }

    fn model(&self) -> Option<String> {
        Some(self.model.clone())
    }

    fn provider(&self) -> Option<String> {
        Some(self.provider.clone())
    }

    fn sandbox(&self) -> Option<String> {
        Some(self.sandbox.clone())
    }

    fn images(&self) -> Option<bool> {
        Some(self.images)
    }

    fn try_recv(&mut self) -> Option<SessionEvent> {
        self.events.try_recv().ok()
    }

    fn skill_index(&self) -> Option<std::sync::Arc<qcode_tools::skills::SkillIndex>> {
        Some(self.skill_index.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::route_images_with_env;

    fn write_config(dir: &std::path::Path, body: &str) -> std::path::PathBuf {
        let path = dir.join("config.toml");
        std::fs::write(&path, body).expect("write config");
        path
    }

    /// 一个「key 已导出」的环境。测试不读真实环境：CI runner 上没有
    /// `DEEPSEEK_API_KEY`，而开发机上通常有，同一条用例于是绿在本地、红在 CI
    /// （0.23.2 的门禁就是这样翻的）。
    ///
    /// 只答这一个变量名：`resolve` 也问 `QCODE_BASE_URL`，全域答 Some 会把
    /// `test-key` 当成 base_url，报「invalid base URL: test-key」。
    fn key_present(key: &str) -> Option<String> {
        (key == "DEEPSEEK_API_KEY").then(|| "test-key".to_string())
    }

    /// 切路由要立刻知道新路由收不收图片，否则用户得等模型开始念占位串才发现。
    ///
    /// 这条走的是与 `build_provider_for` 同一条解析路径：`providers.<route>.images`
    /// 覆盖 catalog，catalog 覆盖「文本模型」兜底。2026-12-08 的现场正是这条路
    /// 的相反方向——配置文件里一个 `images = false` 让 deepseek 丢掉了视觉能力。
    #[test]
    fn a_route_reports_whether_it_takes_pictures() {
        let dir = tempfile::tempdir().expect("temp dir");
        // 1) 显式覆盖关掉：即便 catalog 说 deepseek 支持图片，也以配置为准。
        let path = write_config(
            dir.path(),
            "[providers.deepseek]\nbase_url = \"https://api.deepseek.com/v1\"\n\
             api_key_env = \"DEEPSEEK_API_KEY\"\nimages = false\n",
        );
        assert_eq!(
            route_images_with_env(&path, "deepseek", "deepseek-flash", &key_present),
            Some(false)
        );

        // 2) 不写这一键：继承 catalog（deepseek → true）。
        let path = write_config(
            dir.path(),
            "[providers.deepseek]\nbase_url = \"https://api.deepseek.com/v1\"\n\
             api_key_env = \"DEEPSEEK_API_KEY\"\n",
        );
        assert_eq!(
            route_images_with_env(&path, "deepseek", "deepseek-flash", &key_present),
            Some(true)
        );

        // 3) catalog 里没有的路由：默认文本模型，显式打开才收图。
        let path = write_config(
            dir.path(),
            "[providers.gw]\nbase_url = \"http://127.0.0.1:6573/v1\"\n",
        );
        assert_eq!(
            route_images_with_env(&path, "gw", "some-model", &key_present),
            Some(false)
        );
    }

    /// key 没导出时配置解析不出来，调用方应保留上一次的答案，而不是猜一个。
    #[test]
    fn an_unresolvable_route_reports_nothing() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = write_config(
            dir.path(),
            "[providers.deepseek]\nbase_url = \"https://api.deepseek.com/v1\"\n\
             api_key_env = \"DEEPSEEK_API_KEY\"\n",
        );
        assert_eq!(
            route_images_with_env(&path, "deepseek", "deepseek-flash", &|_| None),
            None
        );
    }
}

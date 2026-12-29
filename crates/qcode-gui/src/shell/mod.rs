use crate::dormant::Dormant;
use crate::questions::{QuestionInputState, QuestionPanel, QuestionQueue};
use crate::*;
use daemon::DaemonTransition;
use qcode_core::schedule::ScheduledTask;
use schedule::{SCHEDULE_LOG_PAGE_SIZE, ScheduleFormState};
use std::collections::HashMap;
use task_ui::TaskUi;
// (V2.1) the model picker moved from a Select to a two-level DropdownMenu.

/// What the content area is showing (ADR-0062 §2).
///
/// Deliberately *not* folded into `active`: `active` is the task the window is
/// on, and switching to the terminal must not forget it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum MainView {
    #[default]
    Task,
    /// Read-only board of `[schedules]` entries (ADR-0063 §5).
    Schedule,
    Terminal,
}

/// Which sidebar section a state refers to: 我的任务 or 定时任务.
///
/// The two sections fold independently (`tasks_section_open` /
/// `schedule_section_open` on [`Shell`]): both can be open at once, both can be
/// collapsed. Clicking a section header toggles that section.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SidebarSection {
    #[default]
    Tasks,
    Schedule,
}

/// 长对话提示的默认轮数阈值：配置读不到 `[agent] max_turns` 时用它
/// （与 `qcode_kernel` 的默认一致）。
/// 长对话卡（卡片 B）的触发阈值缺省值：会话累计用户消息条数 ≥ 此值时提醒。
/// 真正生效的值来自配置 `[agent] max_messages`（「执行者与上下文」设置页），
/// 这里只做「配置读不到」时的兜底。
pub(crate) const DEFAULT_MAX_MESSAGES: u32 = 100;

/// 配置写完到开始重建之间的静默窗口。
///
/// 开关动画约 150~200ms：窗口取 300ms，重建就落在动画结束之后，不会再把
/// 动画冻在中间；连拨多个开关也只重建一次（每次变化把窗口起点往后推）。
const CONFIG_REBUILD_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(300);

/// 关于弹窗的展示数据：打开时读一次 config 缓存（渲染时不再做文件系统调用）。
pub(crate) struct AboutSummary {
    pub(crate) version: String,
    pub(crate) config_path: String,
    pub(crate) data_dir: String,
    /// 默认模型（provider · model）；config 读失败时放错误串。
    pub(crate) default_model: String,
    /// 提供方 / 定价 / 审批规则 / MCP 服务器计数；读失败时为空。
    pub(crate) counts: String,
}

/// 主界面「配置API KEY」弹窗的状态：密钥只进系统钥匙串，不进 config.toml
/// （与设置页 provider 编辑框的 `__key` 输入框同一条路径）。
pub(crate) struct AuthKeyDialog {
    pub(crate) provider: String,
    /// 展示用名字（卡片上用过的同一个 label）。
    pub(crate) label: String,
    pub(crate) input: Entity<InputState>,
    /// 存入失败的原因（密钥为空、凭据库写失败、config 写失败），显示在弹窗内。
    pub(crate) error: Option<String>,
}

/// 「检查更新」弹窗的内容。
pub(crate) enum UpdateCheckState {
    /// 本地与远程版本一致：只展示当前版本。
    UpToDate { current: String },
    /// 远程有新版本：展示最新版本与本地版本，等用户点「进行更新」。
    Available { latest: String, current: String },
}

/// 更新子进程的任务类型：先 `Check` 查版本，用户确认后 `Install`。
#[derive(Clone, Copy)]
pub(crate) enum UpdateJob {
    Check,
    Install,
}

/// 对话展示框右键复制菜单的打开状态：弹出锚点（窗口坐标）。复制动作由
/// 渲染层直接用 `TextSelection` 取选中文本，不在这里缓存内容。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ContextMenuState {
    pub(crate) x: f32,
    pub(crate) y: f32,
}

/// 终端标签右键菜单的打开状态：被右键的标签 id/位置，以及按下时的鼠标
/// 坐标（窗口坐标，菜单左上角与鼠标对齐）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct TerminalTabMenuState {
    pub(crate) tab_id: usize,
    pub(crate) index: usize,
    pub(crate) x: f32,
    pub(crate) y: f32,
}

pub(crate) struct Shell {
    /// 当前任务的那一份视图。任务专属的状态全在这里（ADR-0058 §4）；窗口级
    /// 的东西（任务列表、侧栏、设置窗口、托盘）留在 `Shell` 上。
    pub(crate) ui: TaskUi,
    /// 切走时留下的任务视图，按会话 id 存。切回来时原样装回去，不重放日志。
    ///
    /// 键是 [`SessionTarget`]，不是 `String`：还没发第一条消息的草稿没有会话
    /// id，但它有用户刚打的字，同样必须能停放（`SessionTarget::Draft`）。
    pub(crate) parked: std::collections::BTreeMap<SessionTarget, TaskUi>,
    /// 没有视图的会话（用户还没打开过）：只留状态与不许可丢的审批
    /// （ADR-0058 §3、§5）。
    pub(crate) dormant: std::collections::BTreeMap<String, Dormant>,
    /// 常驻 drain 已经起来了（`start_poll_ticker` 幂等）。
    pub(crate) ticker_running: bool,
    /// 用户切走之后又有消息落地的会话（ADR-0058 §7 的「未读」）。切回去就清。
    pub(crate) unread: std::collections::HashSet<String>,
    /// 托盘/窗口已经请求退出，正在等各自的 `TurnFinished`（§6）。
    pub(crate) quitting: bool,
    /// 配置文件变了，但还有会话在跑：等全部回到 Idle 再统一重建（§7）。
    pub(crate) pending_rebuild: bool,
    /// 每个任务行上要补的一句定时任务提示（错过窗口、失效、失败；ADR-0059 §3、§5）。
    /// 按任务 id 存，因为提示要显示在那一行上；一次性失败的空表表示没有定时任务。
    pub(crate) schedule_hints: std::collections::BTreeMap<String, String>,
    /// 输入框 Provider/Model 菜单顶部的模型搜索框。
    pub(crate) model_search_input: Entity<InputState>,
    /// 当前搜索词：由 `model_search_input` 的 Change 事件写入，render 时
    /// 用它过滤模型列表；重新打开菜单时清空。
    pub(crate) model_search_query: String,
    /// 键盘高亮在「过滤后扁平模型列表」中的下标（Provider 标题行不计入）。
    pub(crate) model_search_index: usize,
    /// Provider/Model 下拉列表的分组缓存：只在弹层打开时重新计算，避免每帧
    /// 在主线程同步读配置、并对无密钥 provider 做端点探测（DNS/TCP 无超时
    /// 保护，会卡住整窗）。
    pub(crate) model_groups: Vec<(String, String, Vec<String>)>,
    pub(crate) _model_search_subscription: gpui_kit::Subscription,
    /// 全局搜索弹窗是否打开（标题栏搜索按钮）。
    pub(crate) search_open: bool,
    /// 全局搜索弹窗顶部的输入框。
    pub(crate) search_input: Entity<InputState>,
    /// 当前搜索词：由 `search_input` 的 Change 事件写入，render 时用它过滤
    /// 会话与定时任务；重新打开弹窗时清空。
    pub(crate) search_query: String,
    pub(crate) _search_subscription: gpui_kit::Subscription,
    /// 标题栏「应用」下拉菜单是否展开。
    pub(crate) apps_menu_open: bool,
    /// 标题栏「编辑」下拉菜单是否展开。
    pub(crate) edit_menu_open: bool,
    /// 标题栏「查看」下拉菜单是否展开。
    pub(crate) view_menu_open: bool,
    /// 「关于 QCode」弹窗是否打开。
    pub(crate) about_open: bool,
    /// 关于弹窗的展示数据（打开时读一次 config 缓存，避免渲染时做文件系统调用）。
    pub(crate) about_summary: Option<AboutSummary>,
    /// 「检查更新」正在执行（检查或安装子进程还没回结果）。
    pub(crate) update_pending: bool,
    /// 「检查更新」结果弹窗（`None` = 不显示）。
    pub(crate) update_check: Option<UpdateCheckState>,
    /// 更新子进程的结果通道：`Ok((任务, stdout))` / `Err(错误串)`。
    pub(crate) update_rx: Option<std::sync::mpsc::Receiver<Result<(UpdateJob, String), String>>>,
    /// Filters the task list by title or short id.
    /// Set by the Textarea's PressEnter event; consumed in render where a Window exists.
    pub(crate) pending_send: bool,
    /// Whether the sidebar is expanded. `false` renders the icon rail instead of
    /// hiding it: collapsing gives up width, not reachability (ADR-0063 §1).
    pub(crate) sidebar_expanded: bool,
    /// 我的任务段是否展开（与定时任务段独立折叠）。
    pub(crate) tasks_section_open: bool,
    /// 定时任务段是否展开（与我的任务段独立折叠）。
    pub(crate) schedule_section_open: bool,
    /// Cached `Backend::schedules()` for the board. Refreshed with the task list,
    /// never per frame: it reads config and the store (ADR-0063 §8).
    pub(crate) schedule_rows: Vec<ScheduleRow>,
    /// 运行时定时任务缓存（`Backend::schedule_tasks()`）：侧栏列表与详情页共用。
    pub(crate) schedule_tasks: Vec<ScheduledTask>,
    /// 定时任务的驱动现在是谁在推（ADR-0098）：段头乒乓按钮与「变灰」都读它。
    ///
    /// **必须缓存**，不能每帧问 backend：那是一次 flock + 一次心跳查询，render 里
    /// 做文件系统调用是另一种卡顿。刷新见 `Shell::refresh_driver_watch`。
    pub(crate) driver_watch: Option<qcode_core::daemon::Watch>,
    /// 上次探测驱动的时刻。探测有系统调用，按秒节流。
    pub(crate) driver_watch_at: Option<std::time::Instant>,
    /// 按钮上的过渡态：`start` / `stop` 已经发出、状态还没跟上。
    ///
    /// 存在的理由很具体——`stop` 要等正在收尾的回合，而用户看不到任何变化时会连点。
    /// 连点的第二个请求会撞上「锁在、但通道没人答」而被报成失败。
    pub(crate) daemon_transition: Option<DaemonTransition>,
    /// 过渡态何时开始。状态跟上就撤销；状态一直跟不上（比如刚起就崩在握住
    /// 用户级锁之前）时用它兜底，不让按钮永远转圈（ADR-0098 §4 没有这一格）。
    pub(crate) daemon_transition_at: Option<std::time::Instant>,
    /// 点击「立即执行」后、投递落盘确认前处于执行中的任务：task id → 点击时刻。
    /// 详情页据此把按钮置为「执行中…」并禁用，防止重复点击。
    pub(crate) schedule_running: std::collections::HashMap<String, time::PrimitiveDateTime>,
    /// 侧栏「定时任务」段头 ⋮ 菜单是否展开。
    pub(crate) schedule_menu_open: bool,
    /// 定时任务列表的状态过滤（`None` = 全部）。
    pub(crate) schedule_filter: Option<qcode_core::schedule::TaskStatus>,
    /// 定时任务详情页当前选中的任务 id（`None` = 空态）。
    pub(crate) schedule_detail: Option<String>,
    /// 详情页运行记录当前展示的条数：初始一页，点「加载更多」每页 +30。
    /// 每次打开详情页（或新建任务后自动跳入）重置；`delivery_log` 本身已在
    /// 内存（最多 200 条），这只是渲染上限，不是数据分页。
    pub(crate) schedule_log_count: usize,
    /// 运行记录单条的详情浮窗：`(任务 id, 任务标题, 回执)`。`Some` = 浮窗打开中。
    /// 任务 id 用于「定位到执行位置」时在会话里找到对应回合。
    pub(crate) schedule_log_detail: Option<(String, String, qcode_core::schedule::DeliveryReceipt)>,
    /// 手动创建定时任务的表单（`Some` = 弹窗打开中）。
    pub(crate) schedule_form: Option<ScheduleFormState>,
    /// 有托盘时关闭窗口 = 最小化（ADR-0052）。
    pub(crate) minimize_on_close: bool,
    /// 托盘“退出”在任务运行中时的确认。
    pub(crate) pending_quit: bool,
    /// 运行中改名的暂存：Turn 结束后再落盘（会话文件被 turn 持锁）。
    pub(crate) pending_task_renames: std::collections::BTreeMap<String, String>,
    /// What sending while a turn runs does: queue it, or steer it.
    pub(crate) busy_delivery: qcode_kernel::config::BusyDelivery,
    /// Which view the content area shows (ADR-0062 §2). `active` keeps pointing
    /// at the task, so switching to the terminal and back does not touch it.
    pub(crate) view: MainView,
    /// The window's terminals; empty until the first one is opened.
    pub(crate) terminals: crate::terminal::Terminals,
    /// Grid size measured by the last terminal frame, applied on the next one.
    pub(crate) terminal_size: std::rc::Rc<std::cell::Cell<Option<(usize, usize)>>>,
    /// Focus target for typing into the active terminal.
    pub(crate) terminal_focus: gpui_kit::FocusHandle,
    /// Set by a terminal's reader thread when there is output to draw.
    pub(crate) terminal_dirty: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// Where the grid was last drawn, so mouse positions map back to cells.
    pub(crate) terminal_geometry:
        std::rc::Rc<std::cell::Cell<Option<crate::terminal::GridGeometry>>>,
    /// Selected cells, as `(anchor, focus)` in screen coordinates.
    pub(crate) terminal_selection: Option<(crate::terminal::GridPoint, crate::terminal::GridPoint)>,
    /// True while the left button is down after a selection started.
    pub(crate) terminal_selecting: bool,
    /// A multi-line paste waiting for the user to say yes (ADR-0062 §5).
    pub(crate) pending_terminal_paste: Option<(String, usize)>,
    /// 终端数量达到上限时的提示弹窗内容（`Some` = 打开中）。
    pub(crate) terminal_limit_dialog: Option<String>,
    /// 终端标签右键菜单的打开状态（`Some` = 打开中）。
    pub(crate) terminal_tab_menu: Option<TerminalTabMenuState>,
    /// 终端标签菜单刚被「点菜单外」收起的时刻：同一次鼠标按下事件里，
    /// 后续的右键处理器看到它足够新时只收尾、不再弹新菜单。
    pub(crate) terminal_tab_menu_dismissed_at: Option<std::time::Instant>,
    /// Family the terminal draws Latin with, picked once (see `pick_terminal_fonts`).
    pub(crate) terminal_font: std::rc::Rc<std::cell::RefCell<Option<gpui_kit::SharedString>>>,
    /// Family the terminal draws CJK with: the same face the composer uses, so Chinese
    /// looks the same in both places (see `pick_terminal_fonts`).
    pub(crate) terminal_cjk_font: std::rc::Rc<std::cell::RefCell<Option<gpui_kit::SharedString>>>,
    /// Text an input method is still composing (underlined, not yet sent).
    pub(crate) terminal_preedit: Option<String>,
    /// Where the cursor was on the last painted frame, for IME placement.
    pub(crate) terminal_cursor: std::rc::Rc<std::cell::Cell<Option<(usize, usize)>>>,
    /// Root edits made while a task was running, keyed by task id and applied
    /// when *that* task's turn returns (§7: per session, not one global slot).
    pub(crate) pending_roots: std::collections::BTreeMap<String, Vec<Root>>,
    /// 运行中切换权限预设的乐观显示：引擎在下一个 step 边界生效并落盘，
    /// Turn 结束时清掉并以日志为准（与 `pending_roots` 不同，不延后落盘）。
    pub(crate) pending_presets: std::collections::BTreeMap<String, qcode_core::task::AccessPreset>,
    /// 等待风险确认框的任务：`Some(task_id)` = 对话框打开中。只有完全访问会走
    /// 这里——它拆掉围栏，必须显式确认一次。
    pub(crate) pending_preset_confirm: Option<String>,
    /// 风险确认框里的「我已了解风险」勾选状态。每次打开重置为 `false`。
    pub(crate) preset_confirm_ack: bool,
    /// Directory awaiting the destructive confirmation dialog.
    pub(crate) pending_root_delete: Option<(String, String, String)>,
    /// Task awaiting the destructive confirmation dialog.
    pub(crate) pending_task_delete: Option<(String, String)>,
    /// Task whose rename dialog is open.
    pub(crate) rename_task: Option<RenameTaskState>,
    /// Task whose … menu is open.
    pub(crate) task_menu: Option<String>,
    /// 对话展示框的右键复制菜单（`Some` = 打开中）。只在有文本选中时弹出，
    /// 记录弹出锚点（窗口坐标）；点击菜单外或 Esc 关闭。
    pub(crate) context_menu: Option<ContextMenuState>,
    /// Last task row the pointer entered; keeps the action overlay alive while
    /// the pointer moves from the row onto the overlay.
    pub(crate) hovered_task: Option<String>,
    /// 段头悬浮态：默认显示段图标（任务/定时），鼠标悬浮段头时换成折叠箭头。
    pub(crate) hovered_section: Option<SidebarSection>,
    /// 对话展示框答案操作按钮的悬浮态：`Some(轮次下标)` = 鼠标正悬浮在该轮
    /// 最终结果上（含按钮本身），按钮显示；`None` = 默认隐藏——只有最近一轮
    /// 的按钮显式展示，更早的轮次靠这一位决定是否浮现。
    pub(crate) hovered_answer_turn: Option<usize>,
    /// 等宽字体族，从主题里取一次放在这里：渲染层拿不到 `cx`，命令卡片
    /// 要按 shell 脚本的样子排版。
    pub(crate) mono_font: SharedString,
    /// 最近一次被点中的「复制」按钮的 id 与时间。所有复制按钮（命令、代码块、
    /// 回答、整轮）共用这一个槽位：点完短暂显示「已复制」，渲染时的 ticker
    /// 会把它刷回原样。
    pub(crate) copied_flash: Option<(String, std::time::Instant)>,
    /// Index of the turn whose rail dot has an active hover popover.
    pub(crate) rail_popup: Option<usize>,
    /// Scheduled instant to close the rail popup once both the dot and the
    /// popup content have lost hover. `None` = no close pending.
    pub(crate) rail_popup_close_at: Option<std::time::Instant>,
    /// 刻度条自己的滚动位置（距内容顶部的像素）。刻度固定 10px 间距、不压缩，
    /// 放不下时滚这里；见 `render/rail.rs` 的 `rail_geometry` / `rail_window`。
    pub(crate) rail_scroll: f32,
    /// 指针是否在刻度条上：在的时候暂停自动跟随，别让刻度在指针底下跑。
    pub(crate) rail_hovered: bool,
    /// Height of the transcript viewport, measured during prepaint. The rail
    /// popover budgets itself against half of it, so the card never reaches
    /// into the composer.
    pub(crate) transcript_height: std::rc::Rc<std::cell::Cell<f32>>,
    /// Width of the transcript column (the scroll column, before its own
    /// left/right padding), measured during prepaint. The transcript rows pin
    /// their width to it so the virtual list measures them the same on both of
    /// its layout passes — see the row renderer in `render/main.rs`.
    /// `0.0` until the first prepaint.
    pub(crate) transcript_width: std::rc::Rc<std::cell::Cell<f32>>,
    pub(crate) backend: Box<dyn Backend>,
    pub(crate) tasks: Vec<TaskRow>,
    pub(crate) titles: std::collections::BTreeMap<String, String>,
    /// 无持久化标题任务的标题缓存：`(id, last_seq)` -> 计算结果（`None` 表示
    /// 计算过但没标题，日志没增长就不重试）。此前每次刷新任务列表都对这类
    /// 任务重新全量读日志 + `display_title`。
    pub(crate) title_cache: std::collections::HashMap<(String, u64), Option<String>>,
    /// 标题实时预览（会话标题自动生成设计）：`id` -> 预览标题。模型已完成但
    /// 尚未落盘时先显示，落盘/终止后由 `TitlePreview(None)` 清除，权威刷新接管。
    pub(crate) title_previews: std::collections::BTreeMap<String, String>,
    pub(crate) active: Option<String>,
    pub(crate) cwd: String,
    pub(crate) config_path: PathBuf,
    /// 超限提示已被用户「忽略」的任务 id 集合：每个任务各自记住自己的
    /// 忽略状态，切换任务再切回也不会再次提示。三张超限卡各自独立：
    /// - `cost_limit_dismissed_tasks`：成本已达上限卡（`dismissed_cost_limit`）
    /// - `turn_limit_dismissed_tasks`：单条消息轮数墙（`dismissed_turn_limit`）
    /// - `conversation_limit_dismissed_tasks`：长对话提醒卡
    ///   （`dismissed_conversation_limit`）
    pub(crate) cost_limit_dismissed_tasks: std::collections::HashSet<String>,
    pub(crate) turn_limit_dismissed_tasks: std::collections::HashSet<String>,
    pub(crate) conversation_limit_dismissed_tasks: std::collections::HashSet<String>,
    /// 长对话卡（卡片 B）的触发阈值：会话累计用户消息条数 ≥ 此值提醒。
    /// 来自配置 `[agent] max_messages`，配置变更时同步更新；与引擎的
    /// `max_turns`（单条消息轮数墙）相互独立。
    pub(crate) conversation_message_limit: u32,
    /// Last seen config mtime: a change means Settings was saved, and the
    /// backend has to be rebuilt so the new provider takes effect.
    pub(crate) config_mtime: Option<std::time::SystemTime>,
    /// 上次读到的配置文本：配置变化时用它判断「内核相关的键有没有变」
    /// （`qcode_kernel::config::rebuild_relevant_change`）。
    pub(crate) config_doc: Option<String>,
    /// 有内核相关改动待重建时的静默窗口起点；`None` = 没有待办。
    pub(crate) config_dirty_since: Option<std::time::Instant>,
    /// 这次待重建已经提示过（运行中连拨开关只提示一次）。
    pub(crate) config_dirty_notified: bool,
    /// The first check only records the baseline. It cannot compare against
    /// `config_mtime`, because a missing file is `None` and the first save then
    /// looks like the baseline again, swallowing the one change that matters.
    pub(crate) config_watch_armed: bool,
    /// 运行中收到设置变更：不立即重建（换引擎会掐断正在跑的 turn），标记为
    /// 待应用，等当前任务结束、进入空闲后再换。
    /// 已组装完成（或组装失败）、但还没到空闲时机的新引擎：运行中或重建期间
    /// 又开了新任务时先存这里，空闲时 `apply_rebuild` 换入。
    pub(crate) pending_backend: Option<Result<Box<dyn Backend>, String>>,
    /// 已打开的设置窗口句柄：重复点「设置」只复用这一个窗口（被遮挡/最小化
    /// 时调到最上层），不再叠加新窗口。
    pub(crate) settings_window: Option<gpui_kit::AnyWindowHandle>,
    /// 设置窗口的弱引用：退出前要它把还没落盘的输入刷掉（见 `quit_now`）。
    pub(crate) settings_view: Option<gpui_kit::WeakEntity<crate::setup::SetupView>>,
    /// 设置窗口的原生 HWND（仅 Windows 设置）：置顶直接用原生 API，不经过
    /// GPUI 窗口 update，避开跨窗口 update 期间同步 WM_* 输入派发的双重借用。
    /// 其它平台保持 `None`，也就没人读它。
    #[cfg_attr(not(target_os = "windows"), allow(dead_code))]
    pub(crate) settings_hwnd: Option<isize>,
    /// 主界面「太极内网登录」按钮：登录流程在 worker 线程跑，`Some` = 进行中
    /// （按钮禁用，防止连点）。
    pub(crate) tj_login_pending: bool,
    /// 主界面凭证卡片（缺 API 密钥红标题 / token 无效黄标题）：`Some` = 卡片
    /// 显示中。窗口级而不是任务级——它说的是「当前选中的 provider 现在能不能
    /// 用」，与哪个会话无关，切任务时由 `check_provider_auth` 重新判定。
    pub(crate) auth_card: Option<crate::auth::AuthCard>,
    /// 「配置API KEY」弹窗：`Some` = 弹窗打开中。
    pub(crate) auth_key_dialog: Option<AuthKeyDialog>,
    /// 过期 token 的后台刷新正在进行（切 provider / 切对话时避免重复起线程）。
    pub(crate) auth_refresh_pending: bool,
    /// 刷新结果通道（worker → 主线程轮询），与两个登录按钮同款模式。
    pub(crate) auth_refresh_rx: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    /// 登录结果通道（worker → 主线程轮询），与设置页 `login_tj` 同款模式。
    pub(crate) tj_login_rx: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    /// 主界面「OAuth2 登录」按钮：同款模式（`Some` = 进行中）。
    pub(crate) oauth2_login_pending: bool,
    pub(crate) oauth2_login_rx: Option<std::sync::mpsc::Receiver<Result<(), String>>>,
    pub(crate) data_dir: PathBuf,
    pub(crate) prefs: GuiPreferences,
    /// 目标状态卡是否展开（点标题行切换）。窗口级：不随任务切换重置，但切换
    /// 任务后 goal 已变，render 会在新的任务里按折叠态重新展示。
    pub(crate) goal_open: bool,
}

pub(crate) mod auth;
mod commands;
pub(crate) mod daemon;
mod routing;
pub(crate) mod schedule;
mod session;
mod task_ui;
mod tasks;
mod view;

impl Shell {
    pub(crate) fn new(
        mut app: App,
        mut backend: Box<dyn Backend>,
        config_path: PathBuf,
        data_dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
        minimize_on_close: bool,
    ) -> Self {
        // 注册太极统一认证的授权回调（打开系统浏览器 + 等待粘贴 code）；进程级
        // 一次，所有 TjProvider 复用（PROVIDER-PACKAGES-TJ-AUTH §4.4）。
        qcode_kernel::providers::tj::set_global_auth_prompt(std::sync::Arc::new(
            qcode_kernel::providers::tj::open_browser_and_wait,
        ));
        // 注册可配置 OAuth2 统一认证的授权回调（同一 loopback 实现，监听端口
        // 取自授权 URL 的 `redirect_uri` 参数）；进程级一次，所有 OAuth2Provider
        // 复用。
        qcode_kernel::providers::oauth2::set_global_oauth2_prompt(std::sync::Arc::new(
            qcode_kernel::providers::oauth2::open_browser_and_wait,
        ));
        let mono_font = {
            use gpui_kit::component::ActiveTheme as _;
            cx.theme().mono_font_family.clone()
        };
        let cwd = backend.cwd().display().to_string();
        let tasks = backend.tasks().unwrap_or_else(|error| {
            app.push_notice(qcode_i18n::trp(
                "gui.notice.cannot_list_tasks",
                &[error.to_string().as_str()],
            ));
            Vec::new()
        });
        let titles = task_titles(&tasks, backend.as_ref());
        let mut prefs = GuiPreferences::load(&data_dir);
        let send_mode = prefs.send_mode.clone();
        let loaded_config = qcode_kernel::config::load(&config_path).ok();
        let busy_delivery = loaded_config
            .as_ref()
            .map(|config| config.ui.busy_delivery)
            .unwrap_or_default();
        // 长对话卡（卡片 B）的触发阈值来自配置 `[agent] max_messages`
        // （「执行者与上下文」设置页），与引擎的 max_turns 相互独立。
        let conversation_message_limit = loaded_config
            .as_ref()
            .map(|config| config.agent.max_messages)
            .unwrap_or(DEFAULT_MAX_MESSAGES);
        let send_hint = crate::send_hint(&send_mode);
        FONT_SIZE_PX.store(prefs.font_size, std::sync::atomic::Ordering::Relaxed);
        prefs.record_workspace(Path::new(&cwd));
        let configured_provider = backend
            .provider()
            .unwrap_or_else(|| app.status.provider.clone());
        let configured_model = backend.model().unwrap_or_else(|| app.status.model.clone());
        // 状态栏的沙箱以装配好的 backend 为准，不只依赖调用方预填到 `App` 的值。
        if let Some(sandbox) = backend.sandbox() {
            app.sandbox = sandbox;
        }
        let mut active = None;
        // 被忽略过超限提示的任务（持久化在 `sessions/<id>/state.json`）：启动恢复
        // 时先读进来，避免恢复出的会话再次弹卡。三张超限卡各自独立字段。
        let mut cost_limit_dismissed_tasks: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        let mut turn_limit_dismissed_tasks: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        let mut conversation_limit_dismissed_tasks: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        // 重启后回到上次结束前所在的任务。`last_session` 缺失（旧版 gui.json、
        // 被其它窗口覆盖）或指向已删除的任务时，退回最近创建的任务，而不是留
        // 在空的草稿上——那样用户发的第一条消息又会落地成一个新任务。
        if let Some(id) = crate::restore::session_to_restore(prefs.last_session.as_deref(), &tasks)
        {
            match backend.resume(&id) {
                Ok(events) => {
                    for event in &events {
                        app.apply(event);
                    }
                    // 重放只回放历史；恢复的会话里可能没有 TurnEnded。
                    app.finish_replay();
                    active = Some(id.clone());
                    let state = backend.session_state(&id);
                    if state.dismissed_cost_limit {
                        cost_limit_dismissed_tasks.insert(id.clone());
                    }
                    if state.dismissed_turn_limit {
                        turn_limit_dismissed_tasks.insert(id.clone());
                    }
                    if state.dismissed_conversation_limit {
                        conversation_limit_dismissed_tasks.insert(id.clone());
                    }
                    if prefs.last_session.as_deref() != Some(id.as_str()) {
                        // 自愈：把退回选中的任务写回去，下次启动不必再猜。
                        prefs.last_session = Some(id);
                    }
                }
                Err(error) => app.push_notice(qcode_i18n::trp(
                    "gui.notice.cannot_restore_session",
                    &[error.to_string().as_str()],
                )),
            }
        }
        // A resumed transcript carries the model it was created with in its
        // SessionStarted event. The active model for the next turn is still the
        // one the current kernel resolved.
        app.status.provider = configured_provider;
        app.status.model = configured_model;
        // 启动这一次写的也是“自己这两项”，别把设置窗口刚存的外观冲回旧值。
        let restored = prefs.last_session.clone();
        if let Err(error) = GuiPreferences::update(&data_dir, |saved| {
            saved.record_workspace(Path::new(&cwd));
            if let Some(id) = restored.clone() {
                saved.last_session = Some(id);
            }
        }) {
            app.push_notice(qcode_i18n::trp(
                "gui.notice.cannot_save_gui_json",
                &[error.to_string().as_str()],
            ));
        }
        let backend_is_configured = backend.is_configured();
        // The window starts on one task's view; every other task it has visited
        // lives in `parked` (ADR-0058 §4).
        let mut ui = TaskUi::fresh(app, window, cx, &send_mode, &send_hint);
        ui.notice = (!backend_is_configured)
            .then(|| qcode_i18n::tr("gui.notice.not_configured").to_string());
        // 恢复的会话若已撞上限暂停、或对话轮数已超配置的 max_turns，启动时也要
        // 给超限卡补打号——重放直接 `app.apply`，没走 routing，仲裁器不会自己
        // 有号，没号 `front_card` 就不选它（重启后卡片要能再次出现）。被该任务
        // 忽略过（持久化在 `sessions/<id>/state.json`）就不再补打。三张卡分开：
        // 成本 / 轮数墙暂停看暂停类型，长对话看累计轮数。
        let paused_limit = active
            .as_deref()
            .and_then(|_| ui.app.paused_turn_index())
            .and_then(|index| (index + 1 == ui.app.turns.len()).then_some(index))
            .and_then(|index| ui.app.turns[index].pause.as_ref())
            .map(|pause| pause.limit);
        if !active
            .as_deref()
            .is_some_and(|id| cost_limit_dismissed_tasks.contains(id))
            && matches!(paused_limit, Some(qcode_core::event::PauseLimit::Usd(_)))
        {
            ui.arbiter.stamp(crate::arbiter::AlertSlot::RoundHint);
        }
        if !active
            .as_deref()
            .is_some_and(|id| turn_limit_dismissed_tasks.contains(id))
            && matches!(paused_limit, Some(qcode_core::event::PauseLimit::Turns(_)))
        {
            ui.arbiter.stamp(crate::arbiter::AlertSlot::TurnLimit);
        }
        if !active
            .as_deref()
            .is_some_and(|id| conversation_limit_dismissed_tasks.contains(id))
            && ui.app.turns.len() as u32 > conversation_message_limit
        {
            ui.arbiter
                .stamp(crate::arbiter::AlertSlot::ConversationLimit);
        }
        // Provider/Model 菜单的搜索框：Change 事件写入搜索词并重置高亮。
        let model_search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(qcode_i18n::tr("gui.notice.model_search_placeholder").to_string())
        });
        let model_search_subscription = cx.subscribe(
            &model_search_input,
            |shell, _input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    shell.model_search_query = shell.model_search_input.read(cx).text().to_string();
                    shell.model_search_index = 0;
                    cx.notify();
                }
            },
        );
        // 全局搜索弹窗的输入框：Change 事件写入搜索词。
        let search_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(qcode_i18n::tr("gui.search.placeholder").to_string())
        });
        let search_subscription =
            cx.subscribe(&search_input, |shell, _input, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    shell.search_query = shell.search_input.read(cx).text().to_string();
                    cx.notify();
                }
            });
        let input_focus = ui.input.read(cx).focus_handle(cx);
        window.focus(&input_focus, cx);
        tracing::debug!(
            pid = std::process::id(),
            "window ready (focus fix + concurrent engine)"
        );
        Self {
            ui,
            parked: std::collections::BTreeMap::new(),
            dormant: std::collections::BTreeMap::new(),
            ticker_running: false,
            unread: std::collections::HashSet::new(),
            quitting: false,
            pending_rebuild: false,
            schedule_hints: std::collections::BTreeMap::new(),
            model_search_input,
            model_search_query: String::new(),
            model_search_index: 0,
            // 启动时算一次作为初始缓存（等价于旧代码第一次渲染时的行为）；
            // 之后每次打开菜单在 `on_open_change` 里重算。
            model_groups: crate::provider_models(&config_path),
            _model_search_subscription: model_search_subscription,
            search_open: false,
            search_input,
            search_query: String::new(),
            _search_subscription: search_subscription,
            apps_menu_open: false,
            edit_menu_open: false,
            view_menu_open: false,
            about_open: false,
            about_summary: None,
            update_pending: false,
            update_check: None,
            update_rx: None,
            busy_delivery,
            view: MainView::default(),
            terminals: crate::terminal::Terminals::default(),
            terminal_size: std::rc::Rc::new(std::cell::Cell::new(None)),
            terminal_focus: cx.focus_handle(),
            terminal_dirty: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
            terminal_geometry: std::rc::Rc::new(std::cell::Cell::new(None)),
            terminal_selection: None,
            terminal_selecting: false,
            pending_terminal_paste: None,
            terminal_limit_dialog: None,
            terminal_tab_menu: None,
            terminal_tab_menu_dismissed_at: None,
            terminal_font: std::rc::Rc::new(std::cell::RefCell::new(None)),
            terminal_cjk_font: std::rc::Rc::new(std::cell::RefCell::new(None)),
            terminal_preedit: None,
            terminal_cursor: std::rc::Rc::new(std::cell::Cell::new(None)),
            pending_send: false,
            sidebar_expanded: prefs.sidebar_expanded,
            tasks_section_open: prefs.tasks_section_open,
            schedule_section_open: prefs.schedule_section_open,
            schedule_rows: Vec::new(),
            schedule_tasks: Vec::new(),
            driver_watch: None,
            driver_watch_at: None,
            daemon_transition: None,
            daemon_transition_at: None,
            schedule_running: std::collections::HashMap::new(),
            schedule_menu_open: false,
            schedule_filter: None,
            schedule_detail: None,
            schedule_log_count: SCHEDULE_LOG_PAGE_SIZE,
            schedule_log_detail: None,
            schedule_form: None,
            minimize_on_close,
            pending_quit: false,
            pending_task_renames: std::collections::BTreeMap::new(),
            pending_roots: std::collections::BTreeMap::new(),
            pending_presets: std::collections::BTreeMap::new(),
            pending_preset_confirm: None,
            preset_confirm_ack: false,
            pending_root_delete: None,
            pending_task_delete: None,
            rename_task: None,
            task_menu: None,
            context_menu: None,
            hovered_task: None,
            hovered_section: None,
            hovered_answer_turn: None,
            mono_font,
            copied_flash: None,
            rail_popup: None,
            rail_popup_close_at: None,
            rail_scroll: 0.0,
            rail_hovered: false,
            transcript_height: std::rc::Rc::new(std::cell::Cell::new(600.0)),
            transcript_width: std::rc::Rc::new(std::cell::Cell::new(0.0)),
            backend,
            tasks,
            titles,
            title_cache: std::collections::HashMap::new(),
            title_previews: std::collections::BTreeMap::new(),
            active,
            cwd,
            cost_limit_dismissed_tasks,
            turn_limit_dismissed_tasks,
            conversation_limit_dismissed_tasks,
            conversation_message_limit,
            config_mtime: config_mtime_of(&config_path),
            config_doc: std::fs::read_to_string(&config_path).ok(),
            config_dirty_since: None,
            config_dirty_notified: false,
            config_watch_armed: false,
            pending_backend: None,
            settings_window: None,
            settings_view: None,
            settings_hwnd: None,
            tj_login_pending: false,
            // 凭证卡片的第一次检查在窗口起来之后（`run.rs` 建好 Shell 就调
            // `check_provider_auth`），这里只给空初值。
            auth_card: None,
            auth_key_dialog: None,
            auth_refresh_pending: false,
            auth_refresh_rx: None,
            tj_login_rx: None,
            oauth2_login_pending: false,
            oauth2_login_rx: None,
            config_path,
            data_dir,
            prefs,
            goal_open: false,
        }
    }

    /// 托盘“退出”（以及将来的菜单退出）统一入口：运行中先确认（ADR-0052）。
    pub(crate) fn request_quit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        // 有 turn 在跑（任何一个会话）或有审批挂着，就先问一遍（ADR-0052）。
        if self.any_turn_running()
            || self.ui.app.status.running
            || self.ui.approvals.current().is_some()
        {
            self.pending_quit = true;
            cx.notify();
            return;
        }
        self.quit_now(cx);
    }

    pub(crate) fn cancel_quit(&mut self, cx: &mut Context<Self>) {
        self.pending_quit = false;
        cx.notify();
    }

    /// 确认退出：先向所有会话发 cancel，等各自的 `TurnFinished`（§6）。
    ///
    /// 等的是「锁已释放」，不是「模型答应了停」：强行退出也没有恢复逻辑，
    /// 日志本身是权威源（ADR-0057），下次 `resume` 重放即可。但一个已经收到
    /// 取消的 turn 通常几毫秒内就回来了，等一下能让最后一个 turn 正常落盘。
    pub(crate) fn confirm_quit(&mut self, cx: &mut Context<Self>) {
        self.pending_quit = false;
        if !self.any_turn_running() {
            self.quit_now(cx);
            return;
        }
        self.backend.cancel_all();
        // 只收口**视觉**上的运行态（`status.running` 是投影，Stop 也是这么
        // 做的）。`turn_in_flight` 不能动：它才是「引擎那个 turn 还没返回」，
        // 也就是我们要等的东西。
        self.ui.app.status.running = false;
        for ui in self.parked.values_mut() {
            ui.app.status.running = false;
        }
        self.quitting = true;
        self.set_notice(
            qcode_i18n::tr("gui.notice.stopping_all").to_string(),
            false,
            cx,
        );
        cx.notify();
        // 等 `TurnFinished` 不设上限会把「退出」变成「卡住」：provider 可能一时
        // 不理会取消令牌。5 秒后照样退出——日志是权威源（ADR-0057），强杀不需要
        // 恢复逻辑，这正是 §6 说这件事可以这么办的理由。
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(5))
                .await;
            let _ = this.update(cx, |shell, cx| {
                if shell.quitting {
                    shell.quitting = false;
                    shell.quit_now(cx);
                }
            });
        })
        .detach();
    }

    /// 托盘图标/菜单要的最小状态。
    pub(crate) fn tray_snapshot(&self) -> tray::TraySnapshot {
        tray::TraySnapshot::new(
            self.ui.app.status.running,
            usize::from(self.ui.approvals.current().is_some()),
        )
    }

    /// 已推送、但引擎还没认领的消息，投影成对话流末尾的 pending 单元。
    /// 因为 transcript 是状态投影，这些单元随 steering 状态自动增删：引擎
    /// 认领时发出带 `queued_id` 的 UserMessage 事件，poll 里会把对应消息
    /// 从 `steering` 删掉、`apply` 把真实消息加进 turn，pending 单元随之
    /// 消失——不需要 dsh 那套 rpcId 去重合并。
    ///
    /// **排队的消息不在这里投影**：它们由输入框上方的队列 dock 管理
    /// （可插话/移动/删除），对话流里再放一张「排队中」卡片是重复展示。
    pub(crate) fn pending_units(&self) -> Vec<DisplayUnit> {
        self.ui
            .steering
            .iter()
            .map(|item| DisplayUnit::Pending {
                text: item.text.clone(),
            })
            .collect()
    }

    pub(crate) fn reset_scroller(&mut self, cx: &mut Context<Self>) {
        self.ui.expanded_process = None;
        self.ui.expanded_code.clear();
        self.ui.collapse_all = false;
        self.ui.collapse_to_list = false;
        self.ui.process_open_turns.clear();
        let mut units = display_units(&self.ui.app);
        units.extend(self.pending_units());
        self.ui.units = units;
        let count = self.ui.units.len() + self.typing_extra();
        self.ui
            .scroller
            .update(cx, |state, cx| state.reset(count, cx));
        self.ui.last_blocks = count;
    }

    pub(crate) fn sync_scroller(&mut self, cx: &mut Context<Self>) {
        let mut units = display_units(&self.ui.app);
        units.extend(self.pending_units());
        self.ui.units = units;
        let count = self.ui.units.len() + self.typing_extra();
        if count < self.ui.last_blocks {
            // 尾部行被摘掉（回合结束摘掉打字行、插话被认领）：只摘掉尾部那几行，
            // 不能用 reset。reset 会连阅读锚点和每一行的已测高度一起丢掉，上方
            // 行回到 0 高，视图被钉回底部；之后向上滚动时高度树失真，行界处就
            // 会直接跳到行首。
            let removed = self.ui.last_blocks - count;
            self.ui.scroller.update(cx, |state, cx| {
                let _ = state.splice(count..count + removed, 0, cx);
            });
        } else if count > self.ui.last_blocks {
            self.ui.scroller.update(cx, |state, cx| {
                state.append(count - self.ui.last_blocks, cx);
            });
        } else if self.ui.scroller.read(cx).is_following_tail() {
            // 流式输出（工具结果、权威回答、过程摘要）只会改变当前回合所在行的
            // 高度。只重测该行，不能整表 remeasure：后者会把视口上方的已测量行
            // 清成 Unmeasured（高度按 0 计），向上滚动时锚点/高度树失真导致乱跳。
            //
            // 用户已经向上翻走时（不再跟随尾部）整个分支都不做：重测会给 gpui
            // 一个 pending 锚点，它按「这一帧量出来的行高」把锚点夹进行内
            // （`pending.min(height)`）。布局的 request_layout 那一趟是按
            // MaxContent 宽度量的（文本不折行，行高只有真实高度的一小截），
            // 锚点一被夹小，正在读的位置就整段上移——上滚时的乱跳就是它。
            // 行高由布局在它进入渲染窗口时自己量；滚回底部、恢复跟随尾部后
            // 再重测即可。
            match self
                .ui
                .units
                .iter()
                .rposition(|unit| matches!(unit, DisplayUnit::Turn(_)))
            {
                Some(unit) => {
                    self.ui
                        .scroller
                        .update(cx, |state, cx| state.remeasure_items(unit..unit + 1, cx));
                }
                None => {
                    self.ui.scroller.update(cx, |state, cx| state.remeasure(cx));
                }
            }
        }
        self.ui.last_blocks = count;
    }

    /// One extra scroller row for the trailing typing indicator while a turn
    /// is running.
    pub(crate) fn typing_extra(&self) -> usize {
        if self.ui.app.status.running { 1 } else { 0 }
    }

    pub(crate) fn focus_composer(&self, window: &mut Window, cx: &mut Context<Self>) {
        let handle = self.ui.input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    }

    /// Does this tag describe the view on screen?
    ///
    /// A draft (`None`) is visible only while the window is on a draft; a named
    /// session only while it is the one installed.
    fn is_visible(&self, target: &SessionTarget) -> bool {
        match target.id() {
            Some(id) => self.active.as_deref() == Some(id),
            None => self.active.is_none(),
        }
    }

    /// The engine moved to `id`: the window follows it.
    ///
    /// This is the one event that stands for the window rather than for a
    /// session's contents: it only ever answers a `Resume`/`NewSession` the
    /// window itself sent, so "the engine is now on X" means "show X". A turn
    /// that starts in the *background* does not send it — that would steal the
    /// view (ADR-0058 §7). Materializing a view for a session the user has never
    /// opened needs a `Window`, so that part stays in `resume`.
    fn session_changed(&mut self, id: Option<String>) {
        self.active = id.clone();
        self.prefs.last_session = id.clone();
        // 只写 `last_session`：几何/外观这些字段归别的写入者，整份覆盖会把
        // 它们刚存下的值冲掉。
        if let Err(error) = GuiPreferences::update(&self.data_dir, |prefs| prefs.last_session = id)
        {
            self.ui.app.push_notice(qcode_i18n::trp(
                "gui.notice.cannot_save_gui_json",
                &[error.to_string().as_str()],
            ));
        }
        self.refresh_tasks();
    }

    /// One drain of everything the engine has produced, for **every** session
    /// (ADR-0058 §5).
    ///
    /// Called by the resident ticker, never by `render`: a minimized or hidden
    /// window still finishes turns, collects approvals and settles its badges.
    /// Idempotent — it takes what is in the channel and returns — so it is safe
    /// to call from anywhere.
    pub(crate) fn poll(&mut self, cx: &mut Context<Self>) {
        // 设置窗口是独立窗口，主窗口空闲时并不 render——render 里的那次
        // `reload_on_config_change` 只在重绘时跑，于是「设置页保存了新配置、
        // 状态栏没跟上」（沙箱、模型都依赖它）。ticker 每 150ms 到这里，
        // 顺手看一眼 config mtime，保存后立刻重建、状态栏随之更新。
        self.reload_on_config_change(cx);
        let reasoning_was_live = self.ui.app.streaming_reasoning_block.is_some();
        // The visible view's rows changed: it needs a scroller resync.
        let mut resync = false;
        // Something a row shows changed, anywhere: one repaint covers them all.
        let mut repaint = false;
        // A turn boundary landed: the task list may differ.
        let mut refresh = false;
        let mut failed: Option<String> = None;

        while let Some(SessionEvent { target, event }) = self.backend.try_recv() {
            // 定时任务事件是 host 级的，先于会话路由处理。
            match &event {
                UiEvent::ScheduleChanged => {
                    self.refresh_tasks();
                    // 缓存刷新后必须请求重绘：只改数据不 notify 的话，列表会
                    // 停在旧帧（手动创建 / 暂停 / 删除后看不到变化），直到别的
                    // 事件碰巧触发重绘。
                    repaint = true;
                    continue;
                }
                UiEvent::ScheduleCreated { id } => {
                    // 手动创建成功：刷新列表并自动跳到新任务的详情页。
                    self.refresh_tasks();
                    self.schedule_detail = Some(id.clone());
                    // 新任务的运行记录从第一页开始。
                    self.schedule_log_count = SCHEDULE_LOG_PAGE_SIZE;
                    repaint = true;
                    continue;
                }
                UiEvent::ScheduleNotice { message } => {
                    self.set_notice(message.clone(), true, cx);
                    continue;
                }
                // 「立即执行」被准入闸拒绝：解除点击时置的「执行中…」等待态，
                // 否则这个乐观状态没有回执可依、按钮永远卡住。
                UiEvent::ScheduleRunNowRejected { id } => {
                    self.schedule_running.remove(id);
                    repaint = true;
                    continue;
                }
                // 会话标题自动生成后任务行上的标题变了：刷新列表并重绘。
                UiEvent::TasksChanged => {
                    self.refresh_tasks();
                    repaint = true;
                    continue;
                }
                // 标题实时预览（会话标题自动生成设计）：模型已生成但尚未落盘，
                // 先显示预览；`None` 清除（生成终止或已落盘，权威刷新接管）。
                // 必须连同 `refresh_tasks` 一起重建 `titles`——侧栏渲染读的是
                // `self.titles`，只插 `title_previews` 而不刷新的话，预览永远
                // 进不了侧栏，得等回合结束那次刷新才显示（标题还是"生成得很晚"）。
                UiEvent::TitlePreview { session, title } => {
                    match title {
                        Some(title) => {
                            self.title_previews.insert(session.clone(), title.clone());
                        }
                        None => {
                            self.title_previews.remove(session);
                        }
                    }
                    self.refresh_tasks();
                    repaint = true;
                    continue;
                }
                _ => {}
            }
            let finished = match &event {
                UiEvent::TurnFinished { session } => Some(session.clone()),
                _ => None,
            };
            let live = self.is_visible(&target);
            let target_id = target.id().map(str::to_owned);
            let parked = target_id.as_deref().is_some_and(|id| {
                self.parked
                    .contains_key(&SessionTarget::Session(id.to_string()))
            });
            // A session the window is not showing that reaches a turn boundary
            // or a final message is "unread" until the user switches to it
            // (§7). Read before the event is consumed.
            let unread = !live && task_ops::marks_unread(&event);
            let applied = match task_ops::destination(&event, live, parked, target_id.is_some()) {
                // `SessionChanged` contains window information, not a
                // session's contents (ADR-0058 §7), so it is applied before
                // the visible/parked/dormant split. The session it names is
                // usually *not* on screen yet: a draft that sent its first
                // message is still there when the engine creates the
                // session, so routing it by target would file it under
                // "background" and the new task would never appear. Only a
                // `NewSession`/`Resume` the window itself sent emits it, so
                // following it can never steal the view from a background
                // turn. Taking over the dormant entry it may have left
                // behind also keeps a stale `running` flag from lingering.
                task_ops::Destination::Window => {
                    if let UiEvent::SessionChanged { id } = event {
                        if let Some(shown) = id.as_deref() {
                            self.unread.remove(shown);
                            self.adopt_dormant(shown);
                        }
                        self.ui.resetting = false;
                        self.ui.empty_draft = false;
                        self.session_changed(id);
                    }
                    repaint = true;
                    continue;
                }
                task_ops::Destination::OnScreen => {
                    routing::apply_to_ui(&mut self.ui, event, self.conversation_message_limit)
                }
                // A session the user has visited: its own parked view (§4).
                task_ops::Destination::Parked => {
                    let limit = self.conversation_message_limit;
                    let Some(ui) = target_id.as_deref().and_then(|id| self.parked_mut(id)) else {
                        continue;
                    };
                    routing::apply_to_ui(ui, event, limit)
                }
                // Nothing but status: building a view needs a `Window` this
                // drain does not have.
                task_ops::Destination::Background => {
                    let Some(id) = target_id.as_deref() else {
                        continue;
                    };
                    let dormant = self.dormant.entry(id.to_string()).or_default();
                    let applied = crate::dormant::apply_to_dormant(dormant, event);
                    // Once a background session has nothing left to keep it
                    // is just an id; holding the entry would leak one per
                    // session the user never opens.
                    if dormant.is_settled() {
                        self.dormant.remove(id);
                    }
                    applied
                }
                // A draft with no id while a real session is on screen. A
                // draft never runs a turn, so there is nothing to route.
                task_ops::Destination::Draft => continue,
            };
            if unread && let Some(id) = target_id.as_deref() {
                self.unread.insert(id.to_string());
                repaint |= true;
            }
            if live {
                resync |= applied.changed;
            }
            repaint |= applied.repaint;
            refresh |= applied.turn_ended;
            if let Some(message) = applied.session_changed {
                self.session_changed(message);
            }
            if let Some(message) = applied.turn_failed
                && live
            {
                // The visible view gets the banner (set above); the status bar
                // is the only place a window that is *not* on this task can say
                // it, so a background failure waits for its own switch-in.
                failed = Some(message);
            }
            if let Some(session) = finished {
                // Shell-level bookkeeping for the turn that just returned. Both
                // are keyed by task id, so a background session's finish is
                // still handled correctly when it is not the one on screen.
                self.apply_pending_roots(session.as_deref(), cx);
                self.apply_pending_presets(session.as_deref(), cx);
                self.apply_pending_task_renames(session.as_deref(), cx);
            }
        }
        if let Some(message) = failed {
            self.set_notice(format!("turn failed: {message}"), false, cx);
        }
        // The thinking stream committed into a completed block: auto-fold it
        // (the block stays expandable through its header).
        if reasoning_was_live
            && self.ui.app.streaming_reasoning_block.is_none()
            && matches!(self.ui.expanded_process, Some(ProcessKey::Reasoning(_)))
        {
            self.ui.expanded_process = None;
            repaint = true;
        }
        // 任务结束、进入空闲的这一刻应用暂存的设置变更（换引擎绝不发生在
        // 运行中）。TurnEnded/TurnFailed/Cancel 任何一条路把 running 置回
        // false，下一帧 poll 到这里就会触发；`turn_in_flight` / 排队镜像
        // 都清空才算旧引擎真正收口（引擎收尾时还可能自动开跑排队的下一条）。
        if !self.ui.app.status.running
            && !self.ui.turn_in_flight
            && self.ui.queue.is_empty()
            && (self.pending_rebuild || self.pending_backend.is_some())
        {
            self.apply_pending_rebuild(cx);
        }
        if refresh {
            self.refresh_tasks();
        }
        // 「检查更新」子进程的结果回收（ticker 每 ~1s 到这里一次）。
        if self.update_pending {
            self.reap_update_result(cx);
        }
        if resync {
            self.sync_scroller(cx);
        }
        if repaint {
            // A repaint request is also what re-arms the tail follow: GPUI's
            // Tail mode keeps the view pinned unless the user scrolled away.
            cx.notify();
        }
        // 设置窗口开着时不重建：那正是用户在连点开关的时候，而重建（在 UI 线程
        // 上组装内核）会把点击卡住。改动的静默窗口照常走，等设置窗关掉、这道门放
        // 行之后才补这一次重建。换引擎必须在空闲时（§7）：重建会把引擎从活着的
        // turn 底下换走，所以最后一个 turn 回来才是时机。
        if self.pending_rebuild && !self.any_turn_running() && !self.settings_window_open(cx) {
            self.pending_rebuild = false;
            self.config_dirty_since = None;
            self.config_dirty_notified = false;
            self.apply_config_change(cx);
        }
        // Quitting waits for the turns we just cancelled (§6): a turn that has
        // returned has released its session lock, so nothing is left half
        // written. The log is the authority anyway (ADR-0057), which is why a
        // hard kill needs no recovery.
        if self.quitting && !self.any_turn_running() {
            self.quitting = false;
            self.quit_now(cx);
        }
    }

    /// Start the resident drain (ADR-0058 §5). Idempotent.
    ///
    /// `poll` used to run at the top of `render`, which meant a window that was
    /// minimized, hidden in the tray or simply not repainting never handled a
    /// finished turn or an arriving approval — and with more than one session
    /// that stops being "late" and becomes "hung". One loop, one interval.
    pub(crate) fn start_poll_ticker(&mut self, cx: &mut Context<Self>) {
        if self.ticker_running {
            return;
        }
        self.ticker_running = true;
        cx.spawn(async move |this, cx| {
            loop {
                let interval = match this.update(cx, |shell, cx| {
                    shell.poll(cx);
                    // 驱动状态每秒重探一次（节流在函数里）：按钮与「变灰」都读它，
                    // 而它是窗口之外的事实——`qcd` 可能刚被 `qc daemon stop` 停掉
                    // （ADR-0098）。
                    shell.refresh_driver_watch();
                    // The terminal's reader thread sets `terminal_dirty` instead of
                    // notifying: this loop is the only place that may touch the
                    // entity, and it also applies the grid size the last frame
                    // measured (ADR-0062 §4).
                    // Answers go out even while the task view is showing: a program
                    // in a background tab can be waiting on one (ADR-0062 §9).
                    shell.service_terminal(cx);
                    if shell.view == MainView::Terminal {
                        shell.sync_terminal_size();
                        if shell
                            .terminal_dirty
                            .swap(false, std::sync::atomic::Ordering::Relaxed)
                        {
                            cx.notify();
                        }
                    }
                    shell.poll_interval()
                }) {
                    Ok(interval) => interval,
                    // The window is gone; nothing left to drain.
                    Err(_) => break,
                };
                cx.background_executor().timer(interval).await;
            }
        })
        .detach();
    }

    /// 33ms while a turn runs (streaming should look immediate), slower when
    /// everything is idle: the runtime republishes queue snapshots at 250ms and
    /// nothing else is periodic, so waking the UI thread 30×/s would be waste.
    fn poll_interval(&self) -> std::time::Duration {
        if self.view == MainView::Terminal {
            // A shell's output has no event to wait for; 16ms is one frame.
            std::time::Duration::from_millis(16)
        } else if self.any_turn_running() {
            std::time::Duration::from_millis(33)
        } else {
            std::time::Duration::from_millis(150)
        }
    }

    /// Whether any session — shown, parked or dormant — has a turn in flight.
    fn any_turn_running(&self) -> bool {
        self.ui.turn_in_flight
            || self.parked.values().any(|ui| ui.turn_in_flight)
            || self.dormant.values().any(|dormant| dormant.running)
    }

    /// Show a notice in the status bar. Transient ones clear themselves, so the
    /// bar does not keep a stale "settings applied" forever.
    pub(crate) fn set_notice(&mut self, text: String, transient: bool, cx: &mut Context<Self>) {
        self.ui.notice = Some(text.clone());
        cx.notify();
        if !transient {
            return;
        }
        // The timer outlives a task switch: it must not clear the *next* task's
        // notice, so it carries the view identity it was armed in (ADR-0058 §4).
        let ui_id = self.ui.id;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(6))
                .await;
            let _ = this.update(cx, |shell, cx| {
                if shell.ui.id != ui_id {
                    return;
                }
                if shell.ui.notice.as_deref() == Some(text.as_str()) {
                    shell.ui.notice = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 主界面「太极内网登录」按钮：worker 线程里**先刷新 token、失败再走完整
    /// 授权码流程**（`tj::refresh_or_login`），结果经 channel 回报、前台轮询
    /// 更新横幅。与设置页 `login_tj` 同款模式：reqwest 需要 tokio reactor，
    /// GPUI executor 不是，所以登录必须在 worker 线程跑。
    pub(crate) fn tj_login(&mut self, cx: &mut Context<Self>) {
        if self.tj_login_pending {
            return;
        }
        let Some(prompt) = qcode_kernel::providers::tj::global_auth_prompt() else {
            self.ui
                .set_error_banner(qcode_i18n::tr("gui.setup.editor.tj_no_prompt").to_string());
            cx.notify();
            return;
        };
        // 与设置页同一份 token 存储：与 config.toml 同目录的 `tj_auth.json`。
        let store_path = self
            .config_path
            .parent()
            .unwrap_or(std::path::Path::new("."))
            .join("tj_auth.json");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result = qcode_kernel::providers::tj::refresh_or_login(&store_path, prompt);
            let _ = tx.send(result);
        });
        self.tj_login_rx = Some(rx);
        self.tj_login_pending = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let done = this.update(cx, |shell, cx| {
                    let received = shell.tj_login_rx.as_ref().map(|rx| rx.try_recv());
                    match received {
                        Some(Ok(Ok(()))) => {
                            shell.tj_login_rx = None;
                            shell.tj_login_pending = false;
                            // 成功：这条 401 横幅已经过时，换成一条短暂的状态确认。
                            shell.ui.clear_error_banner();
                            shell.set_notice(
                                qcode_i18n::tr("gui.main.tj_signed_in").to_string(),
                                true,
                                cx,
                            );
                            true
                        }
                        Some(Ok(Err(error))) => {
                            shell.tj_login_rx = None;
                            shell.tj_login_pending = false;
                            // 失败：把原因写回横幅，按钮保留可重试。
                            shell.ui.set_error_banner(error);
                            cx.notify();
                            true
                        }
                        Some(Err(std::sync::mpsc::TryRecvError::Empty)) => false,
                        Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                            shell.tj_login_rx = None;
                            shell.tj_login_pending = false;
                            shell.ui.set_error_banner(
                                qcode_i18n::tr("gui.setup.editor.tj_interrupted").to_string(),
                            );
                            cx.notify();
                            true
                        }
                        None => true,
                    }
                });
                match done {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(_) => break,
                }
            }
        })
        .detach();
    }

    /// 主界面「OAuth2 登录」按钮：与 `tj_login` 同款模式——worker 线程里**先
    /// 刷新 token、失败再走完整登录流程**（`oauth2::refresh_or_login`），结果经
    /// channel 回报、前台轮询更新横幅。OAuth2 端点/客户端标识从 config 读取
    /// （`providers.<route>.oauth2`，设置页保存的），token 存与 config.toml
    /// 同目录的 `oauth2_auth.json`。
    pub(crate) fn oauth2_login(&mut self, cx: &mut Context<Self>) {
        if self.oauth2_login_pending {
            return;
        }
        let Some(prompt) = qcode_kernel::providers::oauth2::global_oauth2_prompt() else {
            self.ui
                .set_error_banner(qcode_i18n::tr("gui.setup.editor.oauth2_no_prompt").to_string());
            cx.notify();
            return;
        };
        // 401 横幅的登录走 config 里那份配置：密钥来源（env / command / 明文）
        // 必须按优先级解析，不能直接读明文——否则设置了 client_secret_env 的
        // 用户点这个按钮会拿到一个 None，登录静默降级。
        //
        // 解析失败（配了 env 却没有那个变量）要把**原因**显示出来：横幅上写
        // 「配置不完整」会把人送去检查端点，而真正缺的是一个环境变量。
        let oauth2 = qcode_kernel::config::load(&self.config_path)
            .ok()
            .and_then(|config| config.providers.get("oauth2")?.oauth2.clone());
        let settings = match oauth2.map(|oauth2| {
            qcode_kernel::config::oauth2_client_secret("oauth2", &oauth2, &|key| {
                std::env::var(key).ok()
            })
            .map(|secret| qcode_kernel::providers::oauth2::oauth2_settings(&oauth2, secret))
        }) {
            Some(Ok(settings)) => Some(settings),
            Some(Err(error)) => {
                self.ui.set_error_banner(error.to_string());
                cx.notify();
                return;
            }
            None => None,
        };
        let Some(settings) = settings else {
            self.ui
                .set_error_banner(qcode_i18n::tr("gui.setup.editor.oauth2_incomplete").to_string());
            cx.notify();
            return;
        };
        let store_path = self
            .config_path
            .parent()
            .unwrap_or(std::path::Path::new("."))
            .join("oauth2_auth.json");
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let result =
                qcode_kernel::providers::oauth2::refresh_or_login(&store_path, settings, prompt);
            let _ = tx.send(result);
        });
        self.oauth2_login_rx = Some(rx);
        self.oauth2_login_pending = true;
        cx.notify();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(100))
                    .await;
                let done = this.update(cx, |shell, cx| {
                    let received = shell.oauth2_login_rx.as_ref().map(|rx| rx.try_recv());
                    match received {
                        Some(Ok(Ok(()))) => {
                            shell.oauth2_login_rx = None;
                            shell.oauth2_login_pending = false;
                            shell.ui.clear_error_banner();
                            shell.set_notice(
                                qcode_i18n::tr("gui.main.oauth2_signed_in").to_string(),
                                true,
                                cx,
                            );
                            true
                        }
                        Some(Ok(Err(error))) => {
                            shell.oauth2_login_rx = None;
                            shell.oauth2_login_pending = false;
                            shell.ui.set_error_banner(error);
                            cx.notify();
                            true
                        }
                        Some(Err(std::sync::mpsc::TryRecvError::Empty)) => false,
                        Some(Err(std::sync::mpsc::TryRecvError::Disconnected)) => {
                            shell.oauth2_login_rx = None;
                            shell.oauth2_login_pending = false;
                            shell.ui.set_error_banner(
                                qcode_i18n::tr("gui.setup.editor.oauth2_interrupted").to_string(),
                            );
                            cx.notify();
                            true
                        }
                        None => true,
                    }
                });
                match done {
                    Ok(true) => break,
                    Ok(false) => {}
                    Err(_) => break,
                }
            }
        })
        .detach();
    }

    /// Settings is a separate window that writes the config file; watching its
    /// mtime keeps the open window in sync without re-exec or a second window.
    pub(crate) fn reload_on_config_change(&mut self, cx: &mut Context<Self>) {
        let mtime = config_mtime_of(&self.config_path);
        if !self.config_watch_armed {
            self.config_watch_armed = true;
            self.config_mtime = mtime;
            return;
        }
        if mtime == self.config_mtime {
            return;
        }
        self.config_mtime = mtime;
        // [ui] busy_delivery is a shell field, not part of the kernel rebuild.
        if let Ok(config) = qcode_kernel::config::load(&self.config_path) {
            self.busy_delivery = config.ui.busy_delivery;
            // 长对话卡（卡片 B）的阈值跟随 `[agent] max_messages` 配置变化。
            self.conversation_message_limit = config.agent.max_messages;
        }
        if self.backend.rebuild_hook().is_none() {
            self.ui
                .app
                .push_notice(qcode_i18n::tr("gui.notice.settings_no_reload"));
            cx.notify();
            return;
        }
        // 只有内核真的会读的键变了才值得重建：`[ui]`、`agent.max_messages` 这些
        // shell 自己读的键改了不该触发一次全量 assemble（那一步会重连 MCP、扫
        // 技能目录、起 egress，全在 UI 线程上）。
        let text = std::fs::read_to_string(&self.config_path).ok();
        let kernel_relevant = match (&self.config_doc, &text) {
            (Some(old), Some(new)) => qcode_kernel::config::rebuild_relevant_change(old, new),
            // 读不到当前文本（被删了 / 权限）就当变了：宁可多重建一次。
            _ => true,
        };
        if let Some(text) = text {
            self.config_doc = Some(text);
        }
        if !kernel_relevant {
            cx.notify();
            return;
        }
        // 静默窗口：连拨多个开关只重建一次，也让重建落在开关动画（约 150~200ms）
        // 之后，不再把动画冻在中间。标志位在 `poll` 里兑现。
        self.pending_rebuild = true;
        self.config_dirty_since = Some(std::time::Instant::now());
        // 换 backend 等于换一条引擎任务：在跑的 turn 不会跟着过去。等所有会话
        // 都回到 Idle 再重建（§7）——以前是直接打断当前 turn，并行之后那样会
        // 把别的任务的输出一起掐掉。
        if self.any_turn_running() && !self.config_dirty_notified {
            self.config_dirty_notified = true;
            self.set_notice(
                qcode_i18n::tr("gui.notice.settings_pending_all_idle").to_string(),
                false,
                cx,
            );
            cx.notify();
        }
    }

    /// 静默窗口是否已过：配置改动之后至少安静 `CONFIG_REBUILD_DEBOUNCE`，才真的
    /// 重建。没有待办（`config_dirty_since == None`）也算到点。
    fn config_rebuild_due(&self, now: std::time::Instant) -> bool {
        rebuild_window_passed(self.config_dirty_since, now)
    }

    /// 设置窗口是否还开着。开着的时候不重建：用户正在连点开关，而重建是在 UI
    /// 线程上组装内核，会把点击卡住。关掉之后 `poll` 的门就放行，补一次重建。
    fn settings_window_open(&self, cx: &gpui_kit::App) -> bool {
        self.settings_window
            .is_some_and(|handle| cx.windows().contains(&handle))
    }

    /// 退出前的统一收口：先把设置窗里还没落盘的那一笔写掉，再退出。
    ///
    /// 文本/数字输入是 debounce 写盘的，而应用退出（托盘「退出」、全部回合收口）
    /// 不经过设置窗的 `on_window_should_close`，不刷一次就会丢掉最后几百毫秒的
    /// 输入。`prepare_to_close` 走同步写盘；它返回 false 也照样退出——那是「写
    /// 失败」，不该把用户困在退不出去的窗口里。
    fn quit_now(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = self.settings_view.take() {
            let _ = view.update(cx, |view, cx| {
                view.prepare_to_close(cx);
            });
        }
        cx.quit();
    }

    /// 重建引擎并重新挂上屏上的会话。调用前必须没有 turn 在跑（§7）。
    pub(crate) fn apply_config_change(&mut self, cx: &mut Context<Self>) {
        let Some(rebuild) = self.backend.rebuild_hook() else {
            self.ui
                .app
                .push_notice(qcode_i18n::tr("gui.notice.settings_no_reload"));
            cx.notify();
            return;
        };
        // 正在跑的任务不能被换引擎打断：设置可以马上生效（下拉列表等 UI 直接
        // 读新配置），但引擎只在当前 turn 结束后才换，新配置下次任务开始用。
        if self.ui.app.status.running {
            self.pending_rebuild = true;
            let pending = qcode_i18n::tr("gui.notice.settings_pending_after_turn");
            self.ui.app.push_notice(pending.clone());
            self.set_notice(pending.to_string(), false, cx);
            cx.notify();
            return;
        }
        self.start_rebuild(rebuild, cx);
    }

    /// 异步重建引擎并换入。换入只允许在空闲时发生：组装完成后若又有任务
    /// 在跑（重建期间的输入），先存进 `pending_backend` 等下一个空闲时机。
    pub(crate) fn start_rebuild(&mut self, rebuild: RebuildFn, cx: &mut Context<Self>) {
        // Await the rebuild on the UI thread's executor: assembling a kernel is
        // async, and creating a nested runtime here panics ("cannot start a
        // runtime from within a runtime"). The window stays responsive because
        // this is a spawned task, not a blocking call.
        self.ui
            .app
            .push_notice(qcode_i18n::tr("gui.notice.applying_settings").into_owned());
        self.set_notice("applying settings…".to_string(), false, cx);
        cx.spawn(async move |this, cx| {
            let built = rebuild().await;
            let _ = this.update(cx, |shell, cx| {
                // 重建落地时若已有任务在跑、或旧引擎还没完全收口（收尾阶段
                // 可能自动开跑排队的下一条），先存起来等下一个空闲时机。
                if shell.ui.app.status.running
                    || shell.ui.turn_in_flight
                    || !shell.ui.queue.is_empty()
                {
                    shell.pending_backend = Some(built);
                    shell.pending_rebuild = true;
                } else {
                    shell.apply_rebuild(built, cx);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// 任务结束后应用暂存的设置变更（引擎换入或启动补跑的重建）。只在空闲
    /// 时调用，运行中直接返回。
    pub(crate) fn apply_pending_rebuild(&mut self, cx: &mut Context<Self>) {
        if self.ui.app.status.running || self.ui.turn_in_flight || !self.ui.queue.is_empty() {
            return;
        }
        if let Some(built) = self.pending_backend.take() {
            self.pending_rebuild = false;
            self.apply_rebuild(built, cx);
            cx.notify();
            return;
        }
        if !self.pending_rebuild
            || !self.config_rebuild_due(std::time::Instant::now())
            || self.settings_window_open(cx)
        {
            return;
        }
        // 重建还没组装（被推迟时只是打了标记）：空闲且静默窗口已过，补跑一次。
        self.pending_rebuild = false;
        self.config_dirty_since = None;
        self.config_dirty_notified = false;
        let Some(rebuild) = self.backend.rebuild_hook() else {
            return;
        };
        self.start_rebuild(rebuild, cx);
    }

    pub(crate) fn apply_rebuild(
        &mut self,
        built: Result<Box<dyn Backend>, String>,
        cx: &mut Context<Self>,
    ) {
        match built {
            Ok(backend) => {
                self.backend = backend;
                // 旧引擎的取消若没来得及走完，`running` 会被永久留在界面上；
                // 新 backend 已经接手，直接在投影上收口。
                if self.ui.app.status.running || self.ui.turn_in_flight {
                    self.ui
                        .app
                        .abort_turn(qcode_core::event::TurnStatus::Failed);
                    self.ui.app.status.last = None;
                    self.ui.approvals = ApprovalQueue::default();
                    self.ui.arbiter.clear_approvals();
                    self.ui.turn_in_flight = false;
                    self.ui.restoring = None;
                    self.ui.arbiter.clear(crate::arbiter::AlertSlot::Restoring);
                }
                // 新 backend 是一条全新的引擎任务，`session` 从 `None` 开始：
                // 不在这里把当前任务挂回去，下一条消息就会在“保存设置”之后
                // 悄悄开出一个新任务（旧任务仍在侧栏里，看起来像丢了上下文）。
                if let Some(id) = self.active.clone()
                    && let Err(error) = self.backend.resume(&id)
                {
                    self.ui.app.push_notice(qcode_i18n::trp(
                        "gui.notice.cannot_reattach",
                        &[error.to_string().as_str()],
                    ));
                }
                if let Some(provider) = self.backend.provider() {
                    self.ui.app.status.provider = provider;
                }
                if let Some(model) = self.backend.model() {
                    self.ui.app.status.model = model;
                }
                // 设置保存后引擎会换（provider 可能也换了，密钥/登录态可能刚配
                // 好）：重建完成时再检查一次，卡片随之出现或收掉。
                self.check_provider_auth(cx);
                if let Some(sandbox) = self.backend.sandbox() {
                    self.ui.app.sandbox = sandbox;
                }
                if let Ok(tasks) = self.backend.tasks() {
                    self.tasks = tasks;
                }
                self.ui
                    .app
                    .push_notice(qcode_i18n::tr("gui.notice.settings_applied").into_owned());
                // A successful rebuild keeps the previous backend until this
                // point, so nothing is lost if assembling fails.
                self.set_notice("settings applied".to_string(), true, cx);
            }
            Err(error) => {
                // Mirror the startup path (`qcode::commands::gui`): when the
                // config no longer resolves — e.g. every provider was deleted
                // while the default still names one of them — degrade to the
                // unconfigured backend instead of leaving a stale provider
                // label under the input box until the next restart.
                let usable =
                    qcode_kernel::config::load(&self.config_path)
                        .ok()
                        .and_then(|loaded| {
                            qcode_kernel::config::resolve(
                                &loaded,
                                &qcode_kernel::config::Overrides::default(),
                                &|key| std::env::var(key).ok(),
                            )
                            .ok()
                        });
                if usable.is_none() {
                    // 默认 route 被套餐去重/删除移走也会走到这里（保存路径的自愈
                    // 兜底的是新写盘；这份磁盘配置可能是历史遗留）。先自愈再试
                    // 一次，能解析就写回并重建，而不是直接退化成 unconfigured。
                    let healed =
                        qcode_kernel::config::load(&self.config_path)
                            .ok()
                            .map(|mut loaded| {
                                qcode_kernel::config::settle_default_provider(&mut loaded);
                                loaded
                            });
                    let healed_usable = healed.as_ref().and_then(|loaded| {
                        qcode_kernel::config::resolve(
                            loaded,
                            &qcode_kernel::config::Overrides::default(),
                            &|key| std::env::var(key).ok(),
                        )
                        .ok()
                    });
                    if healed_usable.is_some() {
                        if let Some(loaded) = healed
                            && let Err(write_error) =
                                qcode_kernel::config_edit::ConfigEdit::open(&self.config_path)
                                    .and_then(|mut edit| {
                                        edit.apply_config(&loaded)?;
                                        edit.save()
                                    })
                        {
                            tracing::warn!(error = %write_error, "could not persist the healed default provider");
                        }
                        // 重新读取修复后的配置并重建，引擎落到新默认上。
                        self.apply_config_change(cx);
                        return;
                    }
                    let store = qcode_core::store::SessionStore::new(&self.data_dir);
                    let rebuild = self.backend.rebuild_hook();
                    let mut unconfigured =
                        UnconfiguredBackend::new(PathBuf::from(&self.cwd), store);
                    if let Some(rebuild) = rebuild {
                        unconfigured = unconfigured.with_rebuild(rebuild);
                    }
                    self.backend = Box::new(unconfigured);
                    self.ui.app.status.provider = "unconfigured".to_string();
                    self.ui.app.status.model = "-".to_string();
                    self.ui
                        .app
                        .push_notice(qcode_i18n::tr("gui.notice.settings_no_provider"));
                    self.set_notice("no usable provider".to_string(), false, cx);
                    return;
                }
                // The config still resolves (e.g. egress or policy failed); the
                // old backend is still in place: say so, or the window looks
                // broken rather than "the new config did not work".
                self.ui.app.push_notice(qcode_i18n::trp(
                    "gui.err.apply_settings_stale",
                    &[error.as_str()],
                ));
                self.set_notice(
                    qcode_i18n::trp("gui.err.apply_settings", &[error.as_str()]),
                    false,
                    cx,
                );
            }
        }
    }

    /// Switch the provider+model for subsequent turns (two-level model menu,
    /// V2.1). The backend rebuilds the provider when the route changes.
    ///
    /// 「切即默认」：切换结果同时持久化为 `[default-model]` 与 provider 行的
    /// `default_model`，设置页的默认标记随之同步（与设置页 `pin_default` 写
    /// 同一对字段，两处保持一个口径）。
    pub(crate) fn switch_model(&mut self, provider: String, model: String, cx: &mut Context<Self>) {
        if provider != self.ui.app.status.provider || model != self.ui.app.status.model {
            self.backend.set_model(provider.clone(), model.clone());
            self.ui.app.status.provider = provider.clone();
            self.ui.app.status.model = model.clone();
            // 换了 provider 就再确认一次凭证：新 provider 可能还没有密钥 /
            // 登录态。写盘（默认模型）在下面，与这次检查无关。
            self.check_provider_auth(cx);
            // 只持久化配置里真实存在的 route：模型菜单的兜底组（恢复的会话 /
            // 命令行传入）可能不在 providers 里，写一个不存在的默认会让整份
            // 配置 resolve 失败、主界面退化成 unconfigured。
            if let Ok(config) = qcode_kernel::config::load(&self.config_path)
                && config.providers.contains_key(&provider)
            {
                let write = qcode_kernel::config_edit::set_default_model(
                    &self.config_path,
                    Some(provider.as_str()),
                    Some(model.as_str()),
                )
                .and_then(|()| {
                    qcode_kernel::config_edit::set_scalar(
                        &self.config_path,
                        &["providers", provider.as_str(), "default_model"],
                        Some(model.as_str()),
                    )
                });
                match write {
                    Ok(()) => {
                        // 写盘改变了 config mtime；主窗口的 config watch 检测到
                        // 会重建一次引擎。引擎用的正是刚写的同一个默认，重建是
                        // 多余的——把 mtime 提前到写盘后，避免一次无谓的 rebuild。
                        if let Ok(meta) = std::fs::metadata(&self.config_path) {
                            self.config_mtime = meta.modified().ok();
                        }
                    }
                    Err(error) => {
                        self.ui.app.push_notice(qcode_i18n::trp(
                            "gui.notice.cannot_save_gui_json",
                            &[error.to_string().as_str()],
                        ));
                    }
                }
            }
            cx.notify();
        }
    }

    /// 重新计算模型菜单的分组缓存。只在弹层打开时调用（`on_open_change`），
    /// 让配置同步、端点探测这类同步工作离开每帧渲染路径。
    pub(crate) fn refresh_model_groups(&mut self) {
        self.model_groups = crate::provider_models(&self.config_path);
    }
}

/// 静默窗口是否已过：`dirty_since` 是最近一次内核相关配置改动的时刻。
///
/// 纯函数，方便单测（`Shell` 本身要窗口才能造）。`None`（没有待办）也算到点。
fn rebuild_window_passed(dirty_since: Option<std::time::Instant>, now: std::time::Instant) -> bool {
    dirty_since.is_none_or(|since| now.duration_since(since) >= CONFIG_REBUILD_DEBOUNCE)
}

#[cfg(test)]
mod tests {
    // 显式 import：`use super::*` 会把 gpui 的 `test` 宏拉进来（`setup/mod.rs`
    // 顶部记过这条坑）。
    use super::{CONFIG_REBUILD_DEBOUNCE, rebuild_window_passed};
    use std::time::{Duration, Instant};

    /// 静默窗口没过就不重建，过了才重建；没有待办时直接算到点。
    #[test]
    fn rebuild_window_waits_for_the_debounce() {
        let now = Instant::now();
        assert!(rebuild_window_passed(None, now));
        assert!(!rebuild_window_passed(Some(now), now));
        assert!(!rebuild_window_passed(
            Some(now - CONFIG_REBUILD_DEBOUNCE / 2),
            now
        ));
        assert!(rebuild_window_passed(
            Some(now - CONFIG_REBUILD_DEBOUNCE - Duration::from_millis(1)),
            now
        ));
    }
}

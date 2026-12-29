use super::*;

use super::{CardText, estimate_card_lines};
use gpui_kit::component::scroll::ScrollableElement as _;

pub(crate) enum MarkdownSegment {
    Text(String),
    Code { language: String, body: String },
}

pub(crate) fn display_units(app: &App) -> Vec<DisplayUnit> {
    let mut units = Vec::with_capacity(app.loose_blocks.len() + app.turns.len());
    for index in &app.loose_blocks {
        // Notices and standalone todo blocks are status-bar/tool-row content
        // only; a loose one would otherwise render as a stray row with no
        // turn around it.
        if matches!(
            app.blocks.get(*index),
            Some(Block::Notice(_)) | Some(Block::Todo(_))
        ) {
            continue;
        }
        units.push((*index, DisplayUnit::Loose(*index)));
    }
    for (turn_index, turn) in app.turns.iter().enumerate() {
        let start = turn
            .input_block
            .or_else(|| turn.process.first().copied())
            .or(turn.answer_blocks.first().copied())
            .unwrap_or(usize::MAX);
        units.push((start, DisplayUnit::Turn(turn_index)));
    }
    units.sort_by_key(|(start, unit)| {
        (
            *start,
            match unit {
                DisplayUnit::Loose(_) => 0u8,
                DisplayUnit::Turn(_) => 1u8,
                // Pending 单元由 `Shell::pending_units` 在排序后追加，不会
                // 进入这个分支；占位保持 match 穷尽。
                DisplayUnit::Pending { .. } => 2u8,
            },
        )
    });
    units.into_iter().map(|(_, unit)| unit).collect()
}
pub(crate) fn unit_row(
    index: usize,
    shell: &Shell,
    entity: &Entity<Shell>,
    running_mark: Hsla,
    color: Hsla,
    divider: Hsla,
) -> AnyElement {
    match shell.ui.units.get(index).cloned() {
        Some(DisplayUnit::Loose(block)) => block_row(block, shell, entity),
        Some(DisplayUnit::Turn(turn)) => turn_row(turn, shell, entity),
        Some(DisplayUnit::Pending { text }) => pending_row(text),
        None => {
            // The trailing scroller row holds the blinking typing indicator
            // while a turn streams; once it finishes the row is empty.
            if shell.ui.app.status.running {
                running_row(shell, running_mark, color, divider)
            } else {
                div().into_any_element()
            }
        }
    }
}

/// Pending 气泡：已推送、但引擎还没认领的消息。按已发送的用户消息同款
/// 样式渲染（dsh 式回显），让用户感觉问题已经发出去了。引擎认领后该单元
/// 随 steering 状态消失，由真实事件渲染的 turn 卡替换。排队的消息不投影
/// 到这里——输入框上方的队列 dock 负责展示与操作。
fn pending_row(text: String) -> AnyElement {
    // 与真实用户消息（Block::User）同款气泡：右对齐、正文色，不再
    // 显示「等待下一步」——推送后这条消息已经属于运行中的对话。
    div()
        .flex()
        .flex_col()
        .items_end()
        .w_full()
        .px_6()
        .py_2()
        .child(
            div()
                .max_w(px(560.0))
                .bg(rgba(0x7f7f7f18))
                .rounded(px(12.0))
                .px_4()
                .py_2()
                .text_size(sp(BODY_SIZE))
                .line_height(sp(BODY_LINE))
                .child(text),
        )
        .into_any_element()
}
pub(crate) fn conversation_icon(name: IconName) -> Icon {
    Icon::new(name)
        .with_size(Size::Small)
        .text_color(rgb(0x888888))
}
/// Lead of a foldable row: chevron, kind icon and label in one 8px group.
///
/// The row that hosts it uses a 4px gap, so the "· detail" after the label
/// reads as a single space while the icons stay clearly apart from the text —
/// the rhythm the reference design uses for 思考 and 运行命令 rows.
fn header_lead(expanded: bool, icon: IconName, label: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .child(conversation_icon(if expanded {
            IconName::ChevronDown
        } else {
            IconName::ChevronRight
        }))
        .child(conversation_icon(icon))
        .child(label.into())
}
/// One diff row, so an inline card can be sized without a layout pass.
const DIFF_ROW_HEIGHT: f32 = 20.0;

/// The QC mark as `currentColor`, so the running row follows the theme.
const QC_MARK: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../qcode/res/icons/src/qcode-mark-current.svg"
));

/// Running row at the tail of the transcript: a flipping QC mark,
/// then "工作中，用时 1分23秒 ···". The seconds are recomputed on every render,
/// driven by the 1s waiting ticker; the mark flips on its own animation.
///
/// `mark` and `color` are separate on purpose. The mark is the product's glyph and
/// wears the dock/tray blue ([`brand_blue`]); the elapsed time is status text and
/// keeps the muted foreground. One colour for both would either turn the duration
/// into a brand-blue shout or drop the mark back into the grey it was in.
pub(crate) fn running_row(shell: &Shell, mark: Hsla, color: Hsla, divider: Hsla) -> AnyElement {
    let elapsed = shell
        .ui
        .app
        .turns
        .last()
        .filter(|turn| turn.running())
        .map(|turn| (time::OffsetDateTime::now_utc() - turn.started_at).max(time::Duration::ZERO));
    let label = match elapsed {
        Some(elapsed) => qcode_i18n::trp("app.elapsed.running", &[format_elapsed(elapsed)]),
        None => qcode_i18n::tr("app.elapsed.running_plain").into_owned(),
    };
    let icon = Icon::default()
        .data(QC_MARK)
        .size(px(14.0))
        .text_color(mark)
        .with_animation(
            "qc-running",
            Animation::new(std::time::Duration::from_millis(2400)).repeat(),
            move |icon, delta| {
                let angle = flip_angle(delta);
                let scale = angle.cos();
                // Non-physical depth cues: the back face is dimmed, and the
                // mark sways towards the side turning towards the viewer (a
                // yaw about the centre alone would not move it). Positive
                // sin shifts right, so the right edge leads.
                let alpha = if scale < 0.0 { 0.72 } else { 1.0 };
                let dx = angle.sin() * 1.5;
                icon.text_color(mark.opacity(alpha)).transform(
                    Transformation::default()
                        .with_scaling(size(scale, 1.0))
                        .with_translation(point(px(dx), px(0.0))),
                )
            },
        );
    // 执行区是否已有内容（流式思考 / 工具行 / 重试行）：首条内容到达后，
    // 「正在分析请求…」提示随之消失；重试退避期间也视为有内容，不重复提示。
    let has_process_text = shell.ui.app.turns.last().is_some_and(|turn| {
        turn.process
            .iter()
            .any(|block| !matches!(shell.ui.app.blocks.get(*block), Some(Block::Notice(_))))
            || (turn.running() && shell.ui.app.retry.is_some())
    });
    // MessageScroller 给每个非最后一行加 32px 底部间距（pb_8），作为消息间距。
    // 运行中本行是列表末尾的尾行，上方紧邻最后一个 turn / 排队行，那 32px 会
    // 把这条灰线远远推离上方内容。用负上边距把整行顶回去，让灰线重新贴住内容；
    // 行自身仍在最后一项，不影响其它消息之间的 32px 间距。
    let mut row = div().flex().flex_col().w_full().mt(px(-32.0));
    // 首 token 前的静默等待（prefill）：「正在分析请求…」属于执行过程区，
    // 排在灰线上方；第一条流式内容出现（`has_process_text` 翻真）即消失。
    // 只由 UI 状态推导，不写进任何 block / turn，因此也不进会话记录。
    if !has_process_text {
        row = row.child(
            div()
                .px_6()
                .pb_1()
                .text_size(sp(SECONDARY_SIZE))
                .text_color(rgb(0x888888))
                .child(qcode_i18n::tr("app.elapsed.analyzing")),
        );
    }
    // 灰色分隔线把执行过程区与尾部「工作中」指示分开：等待阶段有提示垫底，
    // 执行区不空，横线与提示同屏；首条内容到达后横线继续存在，无缝衔接。
    row = row.child(
        div()
            .h(px(0.5))
            .mx_6()
            .bg(divider)
            .mt(px(14.0))
            .mb(px(10.0)),
    );
    row.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .px_6()
            .py_1()
            .child(icon)
            .child(div().text_size(sp(12.0)).text_color(color).child(label)),
    )
    .into_any_element()
}

/// One 2.4s cycle: two consecutive face flips (0 -> 2π in 1.6s), then a
/// 0.8s hold facing the viewer. The mark is a flat plane; a yaw about its
/// vertical axis projects as a horizontal scale of `cos`, which turns
/// negative on the back half and mirrors the mark. gpui has no 3D transform,
/// so this is an orthographic flip; the sway and dimming in the animator are
/// non-physical cues that make the direction readable (the right edge leads).
fn flip_angle(delta: f32) -> f32 {
    const FLIP: f32 = 2.0 / 3.0;
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    if delta < FLIP {
        std::f32::consts::TAU * smooth(delta / FLIP)
    } else {
        std::f32::consts::TAU
    }
}

/// 运行时长：`23s`、`1m 23s`、`1h 2m 3s`（中文 `23秒`、`1分23秒`、`1小时2分3秒`）。
///
/// **为什么只有一个函数**：这里原来有两个 —— `format_duration_zh` 给「工作中，用时」
/// 出 `1分23秒`，`format_duration` 给「耗时」出 `1m23s`。两者在**同一个视图**里紧挨着
/// 出现，于是中文界面上一行说中文单位、下一行说英文单位。语言变成运行期维度之后，
/// 「哪套单位」不再由调用点决定，只能有一个按 locale 分度的实现。
///
/// 英文用 `1m 23s`（单位间有空格），中文 `1分23秒`，**结构平行**：同样紧凑、同样
/// 省略前导零，两边宽度接近 —— 这一行每秒重算，跳动幅度一致才不会看着晃。
/// 不用 `1:23` 表盘式：它有歧义（1 分 23 秒，还是 1 时 23 分？）。
///
/// 秒始终显示（含 `1m 0s`）：末尾跳动的数字就是「还在跑」的证据。
pub(crate) fn format_elapsed(duration: time::Duration) -> String {
    format_elapsed_in(&qcode_i18n::locale(), duration)
}

/// [`format_elapsed`] 的 locale 显式版。
///
/// 分开的理由只有一个：**测试要同时看到两种语言的形态**，而 `set_locale` 是进程级
/// 状态，在并行测试里切换会互相污染（ADR-0105 §6）。有了这个参数，测试不必重写一遍
/// 分支逻辑，也就不会有「副本与真身漂移」这种最隐蔽的错。
pub(crate) fn format_elapsed_in(locale: &str, duration: time::Duration) -> String {
    let total = duration.whole_seconds().max(0) as u64;
    let hours = total / 3600;
    let minutes = total / 60 % 60;
    let seconds = total % 60;
    if hours > 0 {
        // 满一小时就把时/分/秒都写出来，**包括 `1h 0m 0s`**。
        //
        // 曾经试过「分钟为 0 就省掉分钟」（`1h 3s`），实测在边界上很难看：
        // 计数从 `59m 59s` 跳到 `1h 0s`，下一秒又变回 `1h 0m 1s` —— 同一行文字
        // 先掉一个分量再涨回来。一致性比省两个字符重要。
        qcode_i18n::trp_in(
            locale,
            "app.duration.hours_minutes_seconds",
            &[hours.to_string(), minutes.to_string(), seconds.to_string()],
        )
    } else if total >= 60 {
        qcode_i18n::trp_in(
            locale,
            "app.duration.minutes_seconds",
            &[minutes.to_string(), seconds.to_string()],
        )
    } else {
        qcode_i18n::trp_in(locale, "app.duration.seconds", &[seconds.to_string()])
    }
}
pub(crate) fn reasoning_preview(text: &str) -> String {
    let line = text
        .lines()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("")
        .trim();
    short_preview(line, FOLD_SUMMARY_COLS)
}

/// goal 阶段的中文短标签（显示在展开框的轮次/阶段信息行里）。
fn phase_label(phase: &qcode_core::goal::GoalPhase) -> &'static str {
    match phase {
        qcode_core::goal::GoalPhase::Active => "active",
        qcode_core::goal::GoalPhase::Paused => "paused",
        qcode_core::goal::GoalPhase::Blocked => "blocked",
        qcode_core::goal::GoalPhase::Complete => "complete",
    }
}
/// 流式思考的滚动摘要：流式时取「最新已完成段落的第一行」——段落以空行为界，
/// 段落的第一行之后出现换行（即已有第二行）才算写完；结束后回落显示全文第一
/// 行。折叠行单行显示，超长由 `.truncate()` 截断。
fn live_reasoning_scroll(text: &str, running: bool) -> String {
    let summary = if running {
        latest_completed_paragraph_first_line(text)
    } else {
        text.lines().next().unwrap_or("").trim().to_string()
    };
    // 摘要行去掉 markdown 粗体标记，与静态 preview 的可读性保持一致；
    // 也走同一显示宽度阈值（列），避免流式滚动摘要在折叠条里过长。
    short_preview(&summary.replace("**", ""), FOLD_SUMMARY_COLS)
}

/// 取「最新已完成段落的第一行」：空行分隔段落，段落的第一行之后还有内容
/// （换行出现）才算写完；返回最后一个这样的第一行。未写完的段落不产生摘要。
fn latest_completed_paragraph_first_line(text: &str) -> String {
    let mut summary = String::new();
    // 当前段落的第一行；段落出现第二行（哪怕是空行）即第一行已写完。
    let mut first_line: Option<&str> = None;
    let mut first_line_done = false;
    for line in text.split('\n') {
        if first_line.is_none() {
            if !line.trim().is_empty() {
                first_line = Some(line);
            }
        } else {
            first_line_done = true;
            if line.trim().is_empty() {
                // 空行结束当前段落，记录这一段已完成的第一行。
                let candidate = first_line.take().unwrap().trim();
                if !candidate.is_empty() {
                    summary = candidate.to_string();
                }
                first_line_done = false;
            }
        }
    }
    // 文件末尾的段落可能没有空行闭合，但第一行已写完也要记录。
    if first_line_done && let Some(first) = first_line {
        let candidate = first.trim();
        if !candidate.is_empty() {
            summary = candidate.to_string();
        }
    }
    summary
}
pub(crate) fn live_reasoning_row(shell: &Shell, entity: &Entity<Shell>) -> AnyElement {
    // 流式思考行默认折叠：只显示一行滚动摘要（段落写完即整行更新），点 header
    // 展开完整正文。用户手动展开过则保持展开。
    let expanded = shell.reasoning_expanded(usize::MAX);
    let preview = live_reasoning_scroll(
        &shell.ui.app.reasoning_streaming,
        shell.ui.app.turns.last().is_some_and(|turn| turn.running()),
    );
    let mut row = div()
        .flex()
        .flex_col()
        .gap_1()
        .w_full()
        .px_6()
        .py_1()
        .items_start();
    row = row.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_start()
            .w_full()
            .gap_1()
            .id("reasoning-live-row")
            .cursor_pointer()
            .text_size(sp(SECONDARY_SIZE))
            .text_color(rgb(0x888888))
            .on_click({
                let entity = entity.clone();
                move |_, _, cx| {
                    entity.update(cx, |shell, cx| {
                        shell.toggle_reasoning(usize::MAX, cx);
                    });
                }
            })
            .child(header_lead(
                expanded,
                IconName::Brain,
                qcode_i18n::tr("gui.transcript.thinking").to_string(),
            ))
            .children((!expanded && !preview.is_empty()).then(|| {
                div()
                    .text_color(rgb(0x777777))
                    // 滚动行只占剩余宽度，超长时以省略号截断、保持单行不换行；
                    // 显示多少由容器宽度决定，而不是固定字符数。
                    // `min_w_0` 是必须的：没有它 flex 子项可以用内容宽度把行
                    // 撑出对话框，`truncate` 的省略号就不会触发。
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(format!("· {preview}"))
            })),
    );
    if expanded {
        // 流式思考正文同样按 15 行上限纵向滚动（不显示滚动条），框底挂
        // 「收起」按钮收起整块思考（同点击 header）。
        let long = shell.ui.app.reasoning_streaming.lines().count() > PROCESS_BOX_MAX_LINES
            || shell.ui.app.reasoning_streaming.chars().count() > OUTPUT_FOLD_CHARS;
        let body = process_scroll_bounce("reasoning-live".to_string(), shell, |handle| {
            div()
                .id("reasoning-live-body-scroll")
                .w_full()
                .rounded(px(6.0))
                .bg(rgba(0x7f7f7f08))
                .border_1()
                .border_color(rgba(0x7f7f7f20))
                .p_2()
                .text_size(sp(SECONDARY_SIZE))
                .line_height(sp(SECONDARY_LINE))
                .text_color(rgb(0x777777))
                .when(long, |this| {
                    this.rounded_b(px(0.0))
                        .max_h(sp(SECONDARY_LINE) * PROCESS_BOX_MAX_LINES as f32)
                })
                .overflow_y_scroll()
                .track_scroll(handle)
                .child(shell.ui.app.reasoning_streaming.clone())
                .into_any_element()
        });
        row = row.child(
            div().w_full().pl_8().pr_6().pb_2().child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0()
                    .w_full()
                    .child(body)
                    .when(long, |this| {
                        this.child(collapse_button(
                            "reasoning-live".to_string(),
                            entity,
                            |shell, cx| shell.toggle_reasoning(usize::MAX, cx),
                        ))
                    }),
            ),
        );
    }
    row.into_any_element()
}
pub(crate) fn reasoning_row(
    block: usize,
    entry: &qcode_ui_state::ReasoningEntry,
    shell: &Shell,
    entity: &Entity<Shell>,
) -> AnyElement {
    // 思考行默认折叠（含流式：流式时只更新折叠态的一行摘要，不强制展开完整
    // 正文）；用户点击 header 展开 / 折叠。
    let expanded = shell.reasoning_expanded(block);
    let preview = reasoning_preview(&entry.text);
    let mut row = div()
        .flex()
        .flex_col()
        .gap_1()
        .w_full()
        .px_6()
        .py_1()
        .items_start();
    row = row.child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .justify_start()
            .w_full()
            .gap_1()
            .id(format!("reasoning-row-{block}"))
            .cursor_pointer()
            .text_size(sp(SECONDARY_SIZE))
            .text_color(rgb(0x888888))
            .on_click({
                let entity = entity.clone();
                move |_, _, cx| {
                    entity.update(cx, |shell, cx| shell.toggle_reasoning(block, cx));
                }
            })
            .child(header_lead(
                expanded,
                IconName::Brain,
                qcode_i18n::tr("gui.transcript.thinking").to_string(),
            ))
            .children((!expanded && !preview.is_empty()).then(|| {
                div()
                    .text_color(rgb(0x777777))
                    // 折叠预览只占剩余宽度，超长时以省略号截断，不撑出对话框。
                    // `min_w_0` 是必须的：没有它 flex 子项可以用内容宽度把行
                    // 撑出对话框，`truncate` 的省略号就不会触发。
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(format!("· {preview}"))
            })),
    );
    if expanded {
        // 思考正文超过 15 行（或单行/整体超长）时框内纵向滚动，不显示
        // 滚动条；框底挂「收起」按钮收起整块思考（同点击 header）。
        let long = entry.text.lines().count() > PROCESS_BOX_MAX_LINES
            || entry.text.chars().count() > OUTPUT_FOLD_CHARS;
        let body = process_scroll_bounce(format!("reasoning-{block}"), shell, |handle| {
            div()
                .id(format!("reasoning-body-scroll-{block}"))
                .w_full()
                .rounded(px(6.0))
                .bg(rgba(0x7f7f7f08))
                .border_1()
                .border_color(rgba(0x7f7f7f20))
                .p_2()
                .when(long, |this| {
                    this.rounded_b(px(0.0))
                        .max_h(sp(SECONDARY_LINE) * PROCESS_BOX_MAX_LINES as f32)
                })
                .overflow_y_scroll()
                .track_scroll(handle)
                .child(
                    cached_text_view(shell, format!("reasoning-body-{block}"), &entry.text)
                        .code_block_actions(|_, _, _| div().into_any_element())
                        .text_size(sp(SECONDARY_SIZE))
                        .line_height(sp(SECONDARY_LINE))
                        .text_color(rgb(0x777777)),
                )
                .into_any_element()
        });
        row = row.child(
            div().w_full().pl_8().pr_6().pb_2().child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0()
                    .w_full()
                    .child(body)
                    .when(long, |this| {
                        this.child(collapse_button(
                            format!("reasoning-{block}"),
                            entity,
                            move |shell, cx| shell.toggle_reasoning(block, cx),
                        ))
                    }),
            ),
        );
    }
    row.into_any_element()
}
pub(crate) fn tool_label(name: &str) -> String {
    // **工具名本身不翻**（`run_shell` 是契约里的标识符），只翻映射出来的动词。
    // 认不出的工具名原样显示 —— 那正是「有个新工具还没配动词」的信号，盖成
    // 一句通用中文反而看不出。
    match name {
        "run_shell" | "shell" => qcode_i18n::tr("gui.transcript.verb.shell").to_string(),
        "list_dir" => qcode_i18n::tr("gui.transcript.verb.list_dir").to_string(),
        "glob" => qcode_i18n::tr("gui.transcript.verb.glob").to_string(),
        "grep" | "search" => qcode_i18n::tr("gui.transcript.verb.search").to_string(),
        "read_file" | "read" => qcode_i18n::tr("gui.transcript.verb.read").to_string(),
        "write_file" | "write" => qcode_i18n::tr("gui.transcript.verb.write").to_string(),
        "edit_file" | "edit" | "apply_patch" => {
            qcode_i18n::tr("gui.transcript.verb.edit").to_string()
        }
        "todo_write" | "todo" => qcode_i18n::tr("gui.transcript.verb.todo").to_string(),
        "subagent" | "task" => qcode_i18n::tr("gui.transcript.verb.subagent").to_string(),
        _ => name.to_string(),
    }
}
pub(crate) fn tool_icon_name(name: &str) -> IconName {
    match name {
        "run_shell" | "shell" => IconName::SquareTerminal,
        "list_dir" | "glob" => IconName::FolderSearch,
        "grep" | "search" => IconName::Search,
        "read_file" | "read" => IconName::FileText,
        "write_file" | "edit_file" | "apply_patch" => IconName::FilePen,
        "todo_write" | "todo" => IconName::ListChecks,
        "subagent" | "task" => IconName::Bot,
        _ => IconName::Wrench,
    }
}
/// 执行过程内容框（thinking / tool 输出 / 执行命令 / 子代理正文）的最大
/// 行数：超过后框内纵向滚动（滚动条宽度为 0，视觉上不显示），框底挂
/// 「收起」按钮。
const PROCESS_BOX_MAX_LINES: usize = 15;
/// 工具输出折叠的字符阈值：行数不多但单行/整体超长的输出（子代理回答、
/// 压缩日志）同样触发滚动上限，避免撑开卡片。与行数阈值（15 行）互为补充。
const OUTPUT_FOLD_CHARS: usize = 2_000;

/// 子代理组的内部块：`Block::Subagent` 与 `tool.child` 的工具行。它们只
/// 在所属子代理容器（父 `subagent` 工具行）展开时渲染；平级遍历一律跳过，
/// 否则子代理内容会与父会话内容平铺在一起。
fn child_group(block: &Block) -> Option<&str> {
    match block {
        Block::Subagent { group, .. } => Some(group),
        Block::Tool(tool) if tool.child => tool.group.as_deref(),
        _ => None,
    }
}

/// 子代理组文本内容的体量（行数 + 字符数）：`Block::Subagent` 的文本与
/// `tool.child` 工具行的输出都算。行数上限（15 行）与字符阈值（2000）与
/// thinking / tool 输出同款——展开的子代理正文超过任一阈值就在整体框内
/// 纵向滚动，框底挂「收起」按钮收起整个子代理。
fn child_group_measure(blocks: &[&Block]) -> (usize, usize) {
    let mut lines = 0usize;
    let mut chars = 0usize;
    for block in blocks {
        match block {
            Block::Subagent { text, .. } => {
                lines += text.lines().count().max(1);
                chars += text.chars().count();
            }
            Block::Tool(tool) if tool.child => {
                lines += tool.output.lines().count();
                chars += tool.output.chars().count();
            }
            _ => {}
        }
    }
    (lines, chars)
}
/// 折叠行摘要的显示宽度上限（列，CJK 全角计 2 列）：thinking 与 tool 统一
/// （tool 原 150 缩短 20% 为 120，thinking 提到同一阈值），后又统一再缩短
/// 两次 20%（120 → 96 → 76），避免两种摘要行长短不一，且整体更收敛。
/// 上限按渲染宽度截断——同样 76 个字符的中文摘要实际宽度接近英文的两倍，
/// 因此 76 列 ≈ 76 个拉丁字符 ≈ 38 个汉字，使中英文摘要的**视觉长度**一致。
const FOLD_SUMMARY_COLS: usize = 76;

pub(crate) fn short_preview(text: &str, limit_cols: usize) -> String {
    let value: String = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = String::new();
    let mut cols = 0usize;
    for ch in value.chars() {
        let width = char_width(ch);
        if cols + width > limit_cols {
            break;
        }
        cols += width;
        out.push(ch);
    }
    if cols < display_cols(&value) {
        out.push('…');
    }
    out
}

/// 单个字符的显示宽度（列）：CJK 全角/假名/谚文等约占 2 列，其余按 1 列。
/// 范围与 `qcode-core::compact::is_wide` 的 wide 集一致，避免中英文摘要
/// 按「字符数」截断后视觉长度差一倍。
fn char_width(ch: char) -> usize {
    if matches!(
        ch as u32,
        0x1100..=0x11FF       // Hangul Jamo
        | 0x2E80..=0x303F     // CJK radicals, punctuation, kana
        | 0x3040..=0x30FF     // Hiragana, Katakana
        | 0x3400..=0x4DBF     // CJK extension A
        | 0x4E00..=0x9FFF     // CJK unified ideographs
        | 0xA000..=0xA4CF     // Yi
        | 0xAC00..=0xD7AF     // Hangul syllables
        | 0xF900..=0xFAFF     // CJK compatibility ideographs
        | 0xFE30..=0xFE4F     // CJK compatibility forms
        | 0xFF00..=0xFF60     // Fullwidth forms
        | 0xFFE0..=0xFFE6     // Fullwidth signs
        | 0x20000..=0x2FA1F   // CJK extension B and beyond
    ) {
        2
    } else {
        1
    }
}

fn display_cols(text: &str) -> usize {
    text.chars().map(char_width).sum()
}

/// 该轮是否有「最终答案」、是哪个 answer block。
///
/// 只有**正常收口**的回合才有最终答案：状态为完成（或 schema v14 前的老日志
/// 没有 status，兜底按完成态处理）时取最后一个 answer block。运行中的回合
/// 没有（ask_user 提问前的过渡文本、工具批次之间的中间发言都不算）；
/// **中断 / 异常失败 / 预算暂停的回合也没有**——最后一个 answer block 只是
/// 中断前的中途结果，必须跟随宏观折叠一起收起，不能当成最终答案外泄到最
/// 外层（执行过程默认整段折叠，只留「已停止 / 异常中断 / 预算暂停」状态行）。
fn final_answer_block(turn: &qcode_ui_state::Turn) -> Option<usize> {
    // 被新消息插队而变相停止的旧轮同样没有最终答案：它的最后一段回答只是
    // 停止前的中途结果，必须跟随「已接收用户新消息」宏观折叠一起收起。
    if turn.running() || turn.superseded {
        return None;
    }
    matches!(
        turn.status,
        None | Some(qcode_core::event::TurnStatus::Completed)
    )
    .then(|| turn.answer_blocks.last().copied())
    .flatten()
}

pub(crate) fn turn_row(index: usize, shell: &Shell, entity: &Entity<Shell>) -> AnyElement {
    let turn = &shell.ui.app.turns[index];
    // 答案操作按钮（复制 / Markdown / 整轮）只挂在这轮**最终**结果底部：
    // 最终答案块 = 该轮最后一个 answer block，中间的结果块不挂按钮。最近
    // 的一轮（turns 末尾）按钮显式展示，更早的轮次默认隐藏、悬浮到最终
    // 结果上才出现（见 `final_answer_with_actions`）。运行中与中断/失败/
    // 暂停的回合都没有最终答案，判定规则见 `final_answer_block`。
    let final_answer = final_answer_block(turn);
    let is_latest_turn = index + 1 == shell.ui.app.turns.len();
    let mut card = div().flex().flex_col().gap_1().w_full();

    if let Some(block) = turn.input_block {
        card = card.child(block_row(block, shell, entity));
    }

    // goal 状态卡（会话级信息）：只挂在最新一轮，且渲染在**宏观折叠内部**
    // （状态行开关之下、step 折叠条之上）——结束后折叠态只剩「运行完成，
    // 用时 X」开关行，点开后的第一行才是目标，不与宏观折叠平级。目标行
    // 自身采用与 thinking 块相同的交互：折叠态一行摘要（取目标第一行，
    // 与 `reasoning_preview` 同阈值），点击行在下方展开完整目标框，超过
    // 15 行（或整体超长）框内纵向滚动，框底挂「收起」按钮。
    let goal_block =
        if let Some(goal) = &shell.ui.app.goal
            && is_latest_turn
        {
            let open = shell.goal_open;
            let preview = short_preview(&goal.objective, FOLD_SUMMARY_COLS);
            let mut block = div().flex().flex_col().gap_1().w_full().items_start();
            block = block.child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_start()
                    .w_full()
                    .gap_1()
                    .px_6()
                    .py_1()
                    .id("goal-toggle")
                    .cursor_pointer()
                    .text_size(sp(SECONDARY_SIZE))
                    .text_color(rgb(0x888888))
                    .on_click({
                        let entity = entity.clone();
                        move |_, _, cx| {
                            entity.update(cx, |shell, cx| shell.toggle_goal(cx));
                        }
                    })
                    .child(header_lead(
                        open,
                        IconName::Target,
                        qcode_i18n::tr("gui.transcript.goal").to_string(),
                    ))
                    .children((!open && !preview.is_empty()).then(|| {
                        div()
                            .text_color(rgb(0x777777))
                            // `min_w_0` 是必须的：没有它 flex 子项可以用内容宽度
                            // 把行撑出对话框，`truncate` 的省略号就不会触发。
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!("· {preview}"))
                    })),
            );
            if open {
                // 完整目标框：与 thinking 正文同款——超过 15 行（或单行/整体超长
                // 2000 字符）框内纵向滚动（滚动条宽度为 0），框底挂「收起」按钮。
                let long = goal.objective.lines().count() > PROCESS_BOX_MAX_LINES
                    || goal.objective.chars().count() > OUTPUT_FOLD_CHARS;
                let body = process_scroll_bounce("goal".to_string(), shell, |handle| {
                    div()
                        .id("goal-body-scroll")
                        .w_full()
                        .rounded(px(6.0))
                        .bg(rgba(0x7f7f7f08))
                        .border_1()
                        .border_color(rgba(0x7f7f7f20))
                        .p_2()
                        .when(long, |this| {
                            this.rounded_b(px(0.0))
                                .max_h(sp(SECONDARY_LINE) * PROCESS_BOX_MAX_LINES as f32)
                        })
                        .overflow_y_scroll()
                        .track_scroll(handle)
                        .child(
                            cached_text_view(shell, format!("goal-body-{index}"), &goal.objective)
                                .code_block_actions(|_, _, _| div().into_any_element())
                                .text_size(sp(SECONDARY_SIZE))
                                .line_height(sp(SECONDARY_LINE))
                                .text_color(rgb(0x777777)),
                        )
                        .into_any_element()
                });
                block =
                    block.child(
                        // 弹框左缘：对齐 header 里 Target 图标正中间（默认字号下
                        // 42px）。用 sp() 随 Ctrl+± 字号缩放，缩放后相对位置不变。
                        div().w_full().pl(sp(42.0)).pr_6().pb_2().child(
                            div().flex().flex_col().gap_0().w_full().child(body).when(
                                long,
                                |this| {
                                    this.child(collapse_button(
                                        "goal".to_string(),
                                        entity,
                                        move |shell, cx| shell.toggle_goal(cx),
                                    ))
                                },
                            ),
                        ),
                    );
                // 轮次/阶段信息行 + 达到轮次上限提示（仍 active 时），展开时一并
                // 显示在完整目标框下方，让用户决定提高上限或收尾。左缘与弹框对齐
                // （同 sp(42.0)），随字号缩放保持一致。
                block = block.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .pl(sp(42.0))
                        .pr_6()
                        .pb_1()
                        .text_size(sp(SECONDARY_SIZE))
                        .text_color(rgb(0xb38000))
                        .child(qcode_i18n::trp(
                            "gui.transcript.goal_meta",
                            &[
                                goal.rounds_started.to_string().as_str(),
                                goal.max_goal_rounds.to_string().as_str(),
                                phase_label(&goal.phase),
                            ],
                        )),
                );
                if goal.phase == qcode_core::goal::GoalPhase::Active
                    && goal.rounds_started >= goal.max_goal_rounds
                {
                    block = block.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1()
                            .pl(sp(42.0))
                            .pr_6()
                            .pb_1()
                            .text_size(sp(SECONDARY_SIZE))
                            .text_color(rgb(0xb38000))
                            .child(qcode_i18n::tr("gui.transcript.goal_limit")),
                    );
                }
            }
            Some(block.into_any_element())
        } else {
            None
        };

    // `Block::Notice` 是状态栏内容，不再在对话流里渲染成一行 “note › …”。
    // 执行过程的项数也只统计真正会渲染的块。
    let process_blocks: Vec<usize> = turn
        .process
        .iter()
        .copied()
        .filter(|block| !matches!(shell.ui.app.blocks.get(*block), Some(Block::Notice(_))))
        .collect();
    // 重试行渲染在卡片正文末端（见 `turn_row` 收尾），不属于过程区内容：
    // 只有重试、没有任何过程块的 turn 不渲染空的过程折叠条。
    let has_process = !process_blocks.is_empty()
        || turn.superseded
        || (turn.running()
            && shell.ui.app.streaming_turn == Some(index)
            && !shell.ui.app.reasoning_streaming.is_empty());
    let show_process = !shell.ui.collapse_all;

    if has_process && show_process {
        // 整段执行过程（含所有 step）的总用时，显示在过程区顶部。运行中
        // 不渲染这一行：对话流尾部的「工作中，用时」实时指示已足够，两处
        // 重复反而冗赘；Turn 结束后这里固定显示终态状态与用时（ADR：分步
        // 展示）——完成/已停止/异常中断/达到上限暂停各自成文。
        let status_label = |key: &'static str, plain: &'static str| -> String {
            turn.duration()
                .map(|d| qcode_i18n::trp(key, &[format_elapsed(d)]))
                .unwrap_or_else(|| qcode_i18n::tr(plain).into_owned())
        };
        let total_label: Option<String> = if turn.running() {
            None
        } else if turn.superseded {
            // 新消息插队：旧轮在 split 时已封口（耗时算到插入那一刻），
            // 状态行直接标成「已接收用户新消息」，旧轮答案随过程一起折叠。
            Some(status_label(
                "app.elapsed.task_superseded",
                "app.elapsed.task_superseded_plain",
            ))
        } else {
            // 老日志（schema v14 前）无 status 时兜底为完成态。
            match turn.status {
                Some(qcode_core::event::TurnStatus::Completed) => Some(status_label(
                    "app.elapsed.task_done",
                    "app.elapsed.task_done_plain",
                )),
                Some(qcode_core::event::TurnStatus::Cancelled) => Some(status_label(
                    "app.elapsed.task_stopped",
                    "app.elapsed.task_stopped_plain",
                )),
                Some(qcode_core::event::TurnStatus::Failed) => Some(status_label(
                    "app.elapsed.task_failed",
                    "app.elapsed.task_failed_plain",
                )),
                Some(qcode_core::event::TurnStatus::Paused) => Some(status_label(
                    "app.elapsed.task_paused",
                    "app.elapsed.task_paused_plain",
                )),
                None => Some(status_label(
                    "app.elapsed.task_done",
                    "app.elapsed.task_done_plain",
                )),
            }
        };

        // 分步渲染：新日志（schema v14+）带 `step` 坐标，把执行过程拆成
        // 每个 step 一个子折叠单元；老日志（`steps` 空）退回单个大容器。
        if !turn.steps.is_empty() {
            let process_open = shell.ui.process_open_turns.contains(&index);
            let mut units = div().flex().flex_col().gap_0().w_full().items_start();
            // 终态状态行（运行完成/已停止/异常中断/达到上限暂停，含用时）：固定在
            // 过程区顶部，仅 Turn 结束后显示。行尾箭头是整段执行过程的折叠开关
            // ——结束后默认折叠，只留这一行；点开才显示各 step 折叠条。运行中
            // 的实时用时由对话流尾部的「工作中」指示承担，这里不重复渲染。
            if let Some(total_label) = &total_label {
                units = units.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_start()
                        .gap_1()
                        .px_6()
                        .py_1()
                        .id(format!("process-toggle-{index}"))
                        .cursor_pointer()
                        .text_size(sp(SECONDARY_SIZE))
                        .text_color(rgb(0x888888))
                        .on_click({
                            let entity = entity.clone();
                            move |_, _, cx| {
                                entity.update(cx, |shell, cx| shell.toggle_process(index, cx));
                            }
                        })
                        .child(total_label.clone())
                        .child(conversation_icon(if process_open {
                            IconName::ChevronDown
                        } else {
                            IconName::ChevronRight
                        })),
                );
            }
            // 目标状态卡：宏观折叠内容的第一行（状态行开关之下、step 折叠条
            // 之上）。折叠态（process_open=false）隐藏，点开状态行才看到目标。
            // （gpui 元素不可 Clone，if/else 分支互斥、各 move 一次。）
            if process_open && let Some(block) = goal_block {
                units = units.child(block);
            }
            // 执行过程与结果按真实事件顺序线性穿插，并按「一个结果一组」折叠：
            // 上一个结果与下一个结果之间的所有 thinking/tool（可以横跨多个
            // step）合并成同一个大折叠，结果块直接展示，然后再进入下一组。
            // 序列按块索引排序——过程块取自身索引，答案块同样取自身索引。
            let mut ordered: Vec<(usize, bool)> = process_blocks
                .iter()
                .map(|block| (*block, true))
                .chain(turn.answer_blocks.iter().map(|block| (*block, false)))
                .collect();
            ordered.sort_by_key(|(block, _)| *block);
            let mut units_seq: Vec<(bool, Vec<usize>)> = Vec::new();
            for (block, is_process) in ordered {
                if is_process {
                    match units_seq.last_mut() {
                        Some((true, blocks)) => blocks.push(block),
                        _ => units_seq.push((true, vec![block])),
                    }
                } else {
                    units_seq.push((false, vec![block]));
                }
            }
            let seq_len = units_seq.len();
            for (i, (is_process, blocks)) in units_seq.iter().enumerate() {
                if !is_process {
                    let block = blocks[0];
                    // 中间结果跟随最外层折叠：与执行过程同一开关（process_open），
                    // 整段收起时连同中间结果一起隐藏，只保留最终答案；最终答案
                    // 始终展示，不受折叠影响。
                    if Some(block) != final_answer && !process_open && !turn.running() {
                        continue;
                    }
                    units = units.child(if Some(block) == final_answer {
                        final_answer_with_actions(block, index, is_latest_turn, shell, entity)
                    } else {
                        block_row(block, shell, entity)
                    });
                    continue;
                }
                // 结束后默认折叠整段执行过程：跳过所有 step 折叠条，只留上方
                // 终态状态行（带箭头）；点开箭头或 turn 还在跑才渲染。
                if !process_open && !turn.running() {
                    continue;
                }
                let first_block = blocks[0];
                let open = shell.segment_expanded(index, first_block);
                // 只有「最后一个分组且 turn 还在跑」才是进行中：一旦它后面出现
                // 结果块，组就被封口，标题立刻定型为宏观摘要——不跟随当前 step、
                // 也不被下一组的进行态带偏。已封口的分组永远显示宏观摘要。
                let is_live = turn.running() && i == seq_len - 1;
                // 折叠条摘要：进行中的组显示进行态（「正在运行命令」/「正在思考」），
                // 结果一出、组被封口，立即回落宏观摘要（「修改了文件，执行了命令」）。
                let step_title = if is_live {
                    let has_running_tool = blocks.iter().any(|block| {
                        matches!(shell.ui.app.blocks.get(*block), Some(Block::Tool(tool)) if tool.status.is_none())
                    });
                    if has_running_tool {
                        running_title(shell, blocks, !open)
                    } else if shell.ui.app.streaming_turn == Some(index)
                        && !shell.ui.app.reasoning_streaming.is_empty()
                    {
                        // 这一轮正在思考：标题后面跟上最新的滚动摘要，否则折叠条
                        // 只剩一个光秃秃的「思考」标识，看不出模型在读什么、想什么。
                        // 展开态（open）下方思考行里就是同样的内容，标题只留标识。
                        thinking_live_title(shell, !open)
                    } else {
                        // 进行中的组绝不显示宏观摘要：上一个工具刚跑完、下一个
                        // 思考还没开始流式的间隙，退回通用的「正在思考」，避免
                        // 「执行了命令」这类收官摘要反复闪现。
                        qcode_i18n::tr("gui.transcript.thinking_live").into_owned()
                    }
                } else {
                    process_label(shell, blocks)
                        .unwrap_or_else(|| qcode_i18n::tr("gui.transcript.thinking").into_owned())
                };
                let step_header = div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_start()
                    .gap_1()
                    .px_6()
                    // 每个宏观大折叠与紧随其后的结果之间的留白：底部 padding
                    // 从 4px 放大 20% 到 6.4px（叠加结果块顶部 8px，总间距
                    // 12px → 14.4px）。折叠条与自身展开内容之间的间距也随之
                    // 微增，视觉一致。
                    .pt(px(4.0))
                    .pb(px(6.4))
                    .id(format!("segment-toggle-{index}-{first_block}"))
                    .cursor_pointer()
                    .text_size(sp(SECONDARY_SIZE))
                    .text_color(rgb(0x888888))
                    .on_click({
                        let entity = entity.clone();
                        move |_, _, cx| {
                            entity.update(cx, |shell, cx| {
                                shell.toggle_segment(index, first_block, cx);
                            });
                        }
                    })
                    .child(conversation_icon(if open {
                        IconName::ChevronDown
                    } else {
                        IconName::ChevronRight
                    }))
                    // 折叠行标题占满剩余宽度，超长以省略号截断——显示多少由
                    // 容器容量决定，而不是固定字符数或固定像素。
                    .child(div().flex_1().min_w_0().truncate().child(step_title));
                let mut step_body = div().flex().flex_col().gap_0().w_full().items_start();
                for block in blocks {
                    // 子代理内部块由父 `subagent` 工具行统一渲染（折叠/展开），
                    // 这里跳过，避免与父会话内容平级展示。
                    if child_group(&shell.ui.app.blocks[*block]).is_some() {
                        continue;
                    }
                    if let Block::Reasoning(entry) = &shell.ui.app.blocks[*block] {
                        // 正在流式的思考块（`streaming_reasoning_block` 指向它）走
                        // `live_reasoning_row`：折叠态显示滚动窗口、可点开看全文；
                        // 已定稿的块走 `reasoning_row` 的静态 preview/展开。
                        if turn.running()
                            && shell.ui.app.streaming_turn == Some(index)
                            && shell.ui.app.streaming_reasoning_block == Some(*block)
                            && !shell.ui.app.reasoning_streaming.is_empty()
                        {
                            step_body = step_body.child(live_reasoning_row(shell, entity));
                        } else {
                            step_body =
                                step_body.child(reasoning_row(*block, entry, shell, entity));
                        }
                    } else {
                        step_body = step_body.child(block_row(*block, shell, entity));
                    }
                }
                units = units.child(step_header).children(open.then_some(step_body));
            }
            // 流式中的新内容预览显示在序列末尾（紧跟最后一段过程/结果）。
            if turn.running()
                && shell.ui.app.streaming_turn == Some(index)
                && !shell.ui.app.streaming.is_empty()
            {
                units = units.child(
                    div()
                        .w_full()
                        .max_w(relative(0.95))
                        .px_6()
                        .pt_2()
                        .text_size(sp(ANSWER_SIZE))
                        .line_height(sp(ANSWER_LINE))
                        .child(
                            TextView::markdown(
                                format!("streaming-turn-{index}"),
                                shell.ui.app.streaming.clone(),
                            )
                            .code_block_actions(|_, _, _| div().into_any_element())
                            .text_size(sp(ANSWER_SIZE))
                            .line_height(sp(ANSWER_LINE)),
                        ),
                );
            }
            card = card.child(units);
        } else {
            // One container for the whole execution process (thinking + tools).
            // It opens with the turn and the header toggles it; once the turn
            // finishes it auto-folds and the answer renders below, outside the
            // container.
            let process_open = shell.ui.process_open_turns.contains(&index);
            let mut process = div().flex().flex_col().gap_0().w_full().items_start();
            // 目标状态卡：宏观折叠内容的第一行（折叠态隐藏整个容器，点开状态
            // 行才显示，与分步模式一致）。
            process = process.children(goal_block);
            for block in &process_blocks {
                // 与分步模式同规则：子代理内部块由父工具行容器渲染，平级跳过。
                if child_group(&shell.ui.app.blocks[*block]).is_some() {
                    continue;
                }
                if let Block::Reasoning(entry) = &shell.ui.app.blocks[*block] {
                    if turn.running()
                        && shell.ui.app.streaming_turn == Some(index)
                        && shell.ui.app.streaming_reasoning_block == Some(*block)
                        && !shell.ui.app.reasoning_streaming.is_empty()
                    {
                        process = process.child(live_reasoning_row(shell, entity));
                    } else {
                        process = process.child(reasoning_row(*block, entry, shell, entity));
                    }
                } else {
                    process = process.child(block_row(*block, shell, entity));
                }
            }
            let has_running_tool = process_blocks.iter().any(|block| {
                matches!(shell.ui.app.blocks.get(*block), Some(Block::Tool(tool)) if tool.status.is_none())
            });
            let (process_title, header_total_label) = if turn.superseded {
                // 老日志没有分步结构：被新消息插队的旧轮同样只以「已接收用户
                // 新消息」状态行作为折叠标题，不再叠加过程摘要。
                (
                    total_label.clone().unwrap_or_else(|| {
                        qcode_i18n::tr("app.elapsed.task_superseded_plain").into_owned()
                    }),
                    None,
                )
            } else {
                let title = if has_running_tool {
                    running_title(shell, &process_blocks, !process_open)
                } else if turn.running()
                    && shell.ui.app.streaming_turn == Some(index)
                    && !shell.ui.app.reasoning_streaming.is_empty()
                {
                    thinking_live_title(shell, !process_open)
                } else {
                    process_label(shell, &process_blocks).unwrap_or_else(|| {
                        qcode_i18n::trp(
                            "app.elapsed.process_steps",
                            &[process_blocks.len().to_string()],
                        )
                    })
                };
                (title, total_label.clone())
            };
            let header = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_start()
                .gap_2()
                .px_6()
                .py_1()
                .id(format!("process-toggle-{index}"))
                .cursor_pointer()
                .text_size(sp(SECONDARY_SIZE))
                .text_color(rgb(0x888888))
                .on_click({
                    let entity = entity.clone();
                    move |_, _, cx| {
                        entity.update(cx, |shell, cx| shell.toggle_process(index, cx));
                    }
                })
                .child(process_title)
                // 顶部总用时行：仅 Turn 结束后固定显示「运行完成，用时 X」
                // （ADR：分步展示）；运行中的实时用时由对话流尾部的「工作中」
                // 指示承担，这里不重复渲染。
                .children(header_total_label)
                .child(conversation_icon(if process_open {
                    IconName::ChevronDown
                } else {
                    IconName::ChevronRight
                }));
            // The divider only shows once the turn has finished and its final
            // answer block renders. A streaming preview must not split the
            // process from its result early: the turn may still be executing
            // tools while the first words arrive, and `answer_blocks` is set as
            // soon as text starts streaming. 折叠态下答案全部收起时（中断/暂停/
            // 被新消息插队）也不画分隔线，避免标题下悬着一条空线。
            let has_answer = !turn.running()
                && !turn.answer_blocks.is_empty()
                && (process_open || final_answer.is_some());
            card = card
                .child(header)
                .children(process_open.then_some(process))
                .children(has_answer.then(|| {
                    div()
                        .mx_6()
                        .my_1()
                        .h(px(1.0))
                        .bg(rgba(0x7f7f7f20))
                        .into_any_element()
                }));
        }
    }

    // 成本预算暂停（撞 `max_cost_usd`）在对话流里渲染暂停框：摘要、文件改动
    // 与继续/收尾按钮都在这里。轮次撞上限不显示暂停框（只有输入框上方的
    // 「已达上限」卡）；成本满值时两者同时出现——卡片负责用量提醒，暂停框
    // 负责行动出口。
    if shell.pause_card_visible(index)
        && let Some(pause) = pause_card(&shell.ui.app, index, shell, entity)
    {
        card = card.child(pause);
    }

    // 分步模式的过程区（has_process && show_process）已把答案块编进线性序列
    // （过程与结果穿插）；其它情况——老日志（steps 空）、没有过程可展示、
    // 或 Collapse all——答案块按顺序单独渲染。
    let answers_inline = !turn.steps.is_empty() && has_process && show_process;
    if !answers_inline {
        // 老日志（无 step）的中间结果同样跟随最外层折叠：整段收起时只留
        // 最终答案，与分步模式规则一致。
        let process_open = shell.ui.process_open_turns.contains(&index);
        for block in &turn.answer_blocks {
            if Some(*block) != final_answer && !process_open && !turn.running() {
                continue;
            }
            card = card.child(if Some(*block) == final_answer {
                final_answer_with_actions(*block, index, is_latest_turn, shell, entity)
            } else {
                block_row(*block, shell, entity)
            });
        }
        if turn.running()
            && shell.ui.app.streaming_turn == Some(index)
            && !shell.ui.app.streaming.is_empty()
        {
            card = card.child(
                div()
                    .px_6()
                    .pt_2()
                    .text_size(sp(ANSWER_SIZE))
                    .line_height(sp(ANSWER_LINE))
                    .child(
                        TextView::markdown(
                            format!("streaming-turn-{index}"),
                            shell.ui.app.streaming.clone(),
                        )
                        .code_block_actions(|_, _, _| div().into_any_element())
                        .text_size(sp(ANSWER_SIZE))
                        .line_height(sp(ANSWER_LINE)),
                    ),
            );
        }
    }
    // 重试指示行挂在当前 turn 的正文末端（答案块 / 流式预览之后，灰色分隔线与
    // 尾部「工作中」指示之上）：重试意味着「这段内容的续写还没开始」，写在段落
    // 末尾才是它发生的位置；挂在过程区头部会让中途重试看起来像是给每个回答的
    // 开头多了一行。倒计时由渲染时 `deadline - now` 重算，运行期间秒级 ticker
    // 每秒重绘，重试成功后随 `retry` 状态一起消失。
    if turn.running() && shell.ui.app.retry.is_some() {
        card = card.child(retry_row(shell));
    }
    // 回合被用户手动中断/取消：在结果位置（答案区下方/空白处）用一行灰字
    // 标识，而不是在过程头部挂 "cancelled" 标签。中途中断（有部分答案或
    // 工具已输出）时同样追加这行标记。
    if turn.status == Some(qcode_core::event::TurnStatus::Cancelled) {
        card = card.child(
            div()
                .px_6()
                .py_1()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .text_size(sp(RESULT_SIZE))
                .line_height(sp(RESULT_LINE))
                .text_color(rgb(0x999999))
                .child(
                    Icon::new(IconName::Ban)
                        .with_size(Size::Small)
                        .text_color(rgb(0x999999)),
                )
                .child(qcode_i18n::tr("gui.transcript.tool_aborted")),
        );
    }
    card.into_any_element()
}

/// 重试指示行：引擎在第一个 token 前失败并正在退避重试时显示在当前 turn 的
/// 正文末端（答案之后、尾部「工作中」指示之上）。倒计时由渲染时 `deadline - now`
/// 重算，turn 运行期间秒级 ticker 每秒重绘，无需额外 spawn。
fn retry_row(shell: &Shell) -> AnyElement {
    let Some(retry) = &shell.ui.app.retry else {
        return div().into_any_element();
    };
    let now = time::OffsetDateTime::now_utc();
    let remaining = (retry.deadline - now).max(time::Duration::ZERO);
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_start()
        .gap_1()
        .px_6()
        .py_1()
        .text_size(sp(SECONDARY_SIZE))
        .text_color(rgb(0xb38000))
        .child(
            Icon::new(IconName::RefreshCw)
                .with_size(Size::Small)
                .text_color(rgb(0xb38000)),
        )
        .child(qcode_i18n::trp(
            "gui.transcript.retry",
            &[
                retry.attempt.to_string(),
                retry.max_attempts.to_string(),
                (retry.max_attempts - retry.attempt).to_string(),
                format_elapsed(remaining),
            ],
        ))
        .into_any_element()
}
pub(crate) fn markdown_segments(text: &str) -> Vec<MarkdownSegment> {
    let mut segments = Vec::new();
    let mut text_buf = String::new();
    let mut code_buf = String::new();
    let mut language = String::new();
    let mut in_code = false;
    for line in text.split_inclusive('\n') {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") {
            if in_code {
                segments.push(MarkdownSegment::Code {
                    language: language.clone(),
                    body: code_buf.trim_end_matches('\n').to_string(),
                });
                code_buf.clear();
                in_code = false;
            } else {
                if !text_buf.is_empty() {
                    segments.push(MarkdownSegment::Text(std::mem::take(&mut text_buf)));
                }
                language = trimmed.trim_start_matches('`').trim().to_string();
                in_code = true;
            }
            continue;
        }
        if in_code {
            code_buf.push_str(line);
        } else {
            text_buf.push_str(line);
        }
    }
    if in_code {
        segments.push(MarkdownSegment::Code {
            language,
            body: code_buf.trim_end_matches('\n').to_string(),
        });
    } else if !text_buf.is_empty() {
        segments.push(MarkdownSegment::Text(text_buf));
    }
    segments
}
/// with the box above it, whose bottom corners are squared off in that case.
pub(crate) fn fold_toggle(key: String, expanded: bool, entity: &Entity<Shell>) -> AnyElement {
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .py_1()
        .rounded_t(px(0.0))
        .rounded_b(px(6.0))
        .bg(rgba(0x7f7f7f08))
        .border_1()
        .border_color(rgba(0x7f7f7f20))
        .cursor_pointer()
        .id(format!("fold-toggle-{key}"))
        .text_color(rgb(0x888888))
        .hover(|style| style.bg(rgba(0x7f7f7f14)))
        .on_click({
            let key = key.clone();
            let entity = entity.clone();
            move |_, _, cx| {
                entity.update(cx, |shell, cx| shell.toggle_code(key.clone(), cx));
            }
        })
        .child(conversation_icon(if expanded {
            IconName::ArrowUp
        } else {
            IconName::ArrowDown
        }))
        .into_any_element()
}

/// 超长内容框底部的「收起」按钮：thinking / tool 输出 / 子代理正文超过
/// [`PROCESS_BOX_MAX_LINES`] 行时挂在框底，点击后把整块收起回折叠态（与
/// 点击 header 同动作）。样式与 `fold_toggle` 一致：方底角与上方内容框拼接
/// 成一体，向上箭头表示收起。
fn collapse_button(
    key: String,
    entity: &Entity<Shell>,
    on_collapse: impl Fn(&mut Shell, &mut gpui_kit::Context<Shell>) + 'static,
) -> AnyElement {
    let entity = entity.clone();
    div()
        .w_full()
        .flex()
        .flex_row()
        .items_center()
        .justify_center()
        .py_1()
        .rounded_t(px(0.0))
        .rounded_b(px(6.0))
        .bg(rgba(0x7f7f7f08))
        .border_1()
        .border_color(rgba(0x7f7f7f20))
        .cursor_pointer()
        .id(format!("collapse-{key}"))
        .text_color(rgb(0x888888))
        .hover(|style| style.bg(rgba(0x7f7f7f14)))
        .on_click(move |_, _, cx| {
            entity.update(cx, |shell, cx| on_collapse(shell, cx));
        })
        .child(conversation_icon(IconName::ArrowUp))
        .into_any_element()
}

/// 执行过程内容框的滚动句柄：按 key 缓存在 [`TaskUi::block_scroll`] 里跨帧
/// 复用。渲染函数只有 `&Shell`，拿不到 `&mut`，所以缓存用 `RefCell` 惰性
/// 建句柄。每次渲染都新建一个 `ScrollHandle` 会把滚动位置重置回顶部，必须
/// 复用同一个实例。
fn process_scroll_handle(shell: &Shell, key: &str) -> ScrollHandle {
    if let Some(handle) = shell.ui.block_scroll.borrow().get(key) {
        return handle.clone();
    }
    let handle = ScrollHandle::new();
    shell
        .ui
        .block_scroll
        .borrow_mut()
        .insert(key.to_string(), handle.clone());
    handle
}

/// 把可滚动内容框包进 `ScrollBounce`：对话展示框的外层 `MessageScroller` 被
/// `ScrollBounce` 包裹，会在 capture 阶段认领滚轮事件并 stop_propagation，
/// 普通 `overflow_y_scroll` 的 div 因此永远收不到滚轮——滚动只会带动整条
/// 对话。内层同样参与认领协议后，指针落在框上时由内层拿走整个滚轮手势，
/// 外层不再滚动。
///
/// `area` 负责构建滚动区本身：需带 `.id(...)` + `.overflow_y_scroll()` +
/// `.track_scroll(&handle)`，handle 由本函数提供。
fn process_scroll_bounce(
    key: String,
    shell: &Shell,
    area: impl FnOnce(&ScrollHandle) -> AnyElement,
) -> AnyElement {
    let handle = process_scroll_handle(shell, &key);
    gpui_kit::base::ScrollBounce::new((ElementId::from(key), "bounce"), &handle, area(&handle))
        .into_any_element()
}
/// The command of a shell call as its own card: a light background, a status
/// dot on the first line, a `$` gutter on every line, and a copy button in the
/// top-right corner.
fn command_card(
    shell: &Shell,
    entity: &Entity<Shell>,
    tool: &qcode_ui_state::ToolEntry,
    command: &str,
    index: usize,
) -> AnyElement {
    let dot = match tool.status {
        Some(ToolStatus::Ok) => rgb(0x4c9a68),
        Some(ToolStatus::Error) => rgb(0xc26464),
        Some(ToolStatus::Cancelled) | Some(ToolStatus::Interrupted) => rgb(0xb08a4a),
        // Still running: the row keeps the neutral colour until it finishes.
        None => rgb(0xa8a8a8),
    };
    // 多行命令超过 15 行时框内纵向滚动，不显示滚动条，避免撑开工具行。
    // 内层用 ScrollBounce 参与滚轮认领协议，否则外层 MessageScroller 会把
    // 滚轮全部拿走（见 process_scroll_bounce 注释）。
    let long_command = command.lines().count() > PROCESS_BOX_MAX_LINES;
    let command_key = format!("command-lines-{index}");
    let handle = process_scroll_handle(shell, &command_key);
    let mut lines = div()
        .id(command_key.clone())
        .flex()
        .flex_col()
        .w_full()
        .pr(px(52.0))
        .when(long_command, |this| {
            this.max_h(sp(RESULT_LINE) * PROCESS_BOX_MAX_LINES as f32)
        })
        .overflow_y_scroll()
        .track_scroll(&handle);
    for (line_index, line) in command.lines().enumerate() {
        // Only the first line carries the status dot; the rest keep the
        // gutter so the `$` column stays straight.
        let gutter = if line_index == 0 {
            div()
                .flex_none()
                .w(px(8.0))
                .h(px(8.0))
                .rounded_full()
                .bg(dot)
                .into_any_element()
        } else {
            div().flex_none().w(px(8.0)).into_any_element()
        };
        lines = lines.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .w_full()
                .font_family(shell.mono_font.clone())
                .text_size(sp(RESULT_SIZE))
                .line_height(sp(RESULT_LINE))
                .child(gutter)
                .child(div().flex_none().text_color(rgb(0x9a9a9a)).child("$"))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_color(rgb(0x333333))
                        .child(line.to_string()),
                ),
        );
    }
    let lines =
        gpui_kit::base::ScrollBounce::new((ElementId::from(command_key), "bounce"), &handle, lines);
    div()
        .relative()
        .w_full()
        .rounded(px(8.0))
        .border_1()
        .border_color(rgb(0xececec))
        .bg(rgb(0xf7f7f7))
        .p(px(12.0))
        .child(lines)
        .child(
            div()
                .absolute()
                .top(px(6.0))
                .right(px(8.0))
                .child(copy_command_button(
                    entity,
                    &tool.call_id,
                    command,
                    index,
                    shell,
                )),
        )
        .into_any_element()
}

/// 「复制」 for a shell command. Copies the raw command (not the rendered
/// lines, so the `$` gutters stay out of the clipboard) and flips to「已复制」
/// for a moment afterwards.
fn copy_command_button(
    entity: &Entity<Shell>,
    call_id: &str,
    command: &str,
    index: usize,
    shell: &Shell,
) -> AnyElement {
    copy_chip(
        SharedString::from(format!("copy-command-{index}")),
        call_id.to_string(),
        qcode_i18n::tr("gui.transcript.copy"),
        command.to_string(),
        shell.copied_recently(call_id),
        entity.clone(),
    )
}

/// One copy chip: the shape every「复制」button in the transcript shares, so a
/// command, a code block, an answer and a whole turn all look and behave the
/// same way.
///
/// `flash` is the id the shell remembers for a moment after a click; that is
/// what flips the label to「已复制」. `text` is the finished clipboard payload —
/// the chip never decides *what* to copy, so the choice stays visible at each
/// call site (and in the pure functions of [`crate::copy_text`]).
fn copy_chip(
    element_id: SharedString,
    flash: String,
    label: std::borrow::Cow<'static, str>,
    text: String,
    copied: bool,
    entity: Entity<Shell>,
) -> AnyElement {
    div()
        .id(element_id)
        .cursor_pointer()
        .rounded(px(5.0))
        .px_2()
        .py_1()
        .text_size(sp(CAPTION_SIZE))
        .text_color(if copied { rgb(0x4c9a68) } else { rgb(0x8a8a8a) })
        .hover(|style| style.bg(rgba(0x7f7f7f14)).text_color(rgb(0x333333)))
        .child(if copied {
            qcode_i18n::tr("gui.transcript.copied")
        } else {
            label
        })
        .on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
            entity.update(cx, |shell, cx| shell.mark_copied(flash.clone(), cx));
        })
        .into_any_element()
}

/// 对话流里的富文本视图：优先复用按 `key` 缓存的长生命周期 `TextViewState`。
///
/// 虚拟列表把行移出渲染树时，行内 `TextView` 自带的 `use_keyed_state` 会被
/// 丢掉；行再进来时状态从零重建，超过 4KB 的 markdown 走后台解析，第一趟布局
/// 文本高度为 0，整行塌成短高度并写进行高树，滚动锚点按短高度落位就会跳到
/// 后面的行。缓存里的状态带着已解析的文档，重新挂载时第一趟就是真实高度。
/// 尚未就绪（还在解析、或文本刚变）时先退回临时 keyed state，等解析完成再切
/// 到缓存状态——两者内容一致，布局高度相同，不会跳动。
fn cached_text_view(shell: &Shell, key: impl Into<String>, text: &str) -> TextView {
    let key = key.into();
    shell.ui.request_text_state(&key, text);
    let ready = shell
        .ui
        .text_states
        .borrow()
        .get(&key)
        .filter(|entry| entry.ready && entry.text == text)
        .map(|entry| entry.state.clone());
    match ready {
        Some(state) => TextView::new(&state),
        None => TextView::markdown(key, text),
    }
}

pub(crate) fn markdown_with_folds(
    index: usize,
    text: &str,
    shell: &Shell,
    entity: &Entity<Shell>,
) -> AnyElement {
    let mut column = div()
        .flex()
        .flex_col()
        .gap_1()
        .w_full()
        // 结果内容右边界比容器窄 5%：长行在容器内折行，右侧留出呼吸空间。
        .max_w(relative(0.95))
        .px_6()
        .py_2();
    for (segment_index, segment) in markdown_segments(text).into_iter().enumerate() {
        match segment {
            MarkdownSegment::Text(body) => {
                column = column.child(
                    cached_text_view(shell, format!("assistant-{index}-{segment_index}"), &body)
                        .text_size(sp(ANSWER_SIZE))
                        .line_height(sp(ANSWER_LINE)),
                );
            }
            MarkdownSegment::Code { language, body } => {
                let line_count = body.lines().count();
                let key = format!("{index}:{segment_index}");
                let expanded = shell.ui.expanded_code.contains(&key);
                let folded = line_count > 20;
                let visible = if expanded || !folded {
                    body.clone()
                } else {
                    body.lines().take(12).collect::<Vec<_>>().join("\n")
                };
                let fence = format!("```{language}\n{visible}\n```");
                // One single code block — no extra wrapping box or header,
                // indented one level from the surrounding answer text. With a
                // fold toggle the code block loses its bottom corners so the
                // toggle below reads as one piece with it.
                let mut block = div().flex().flex_col().gap_0().my_1().pl_4();
                let flash = format!("code-{key}");
                let mut code = cached_text_view(shell, format!("assistant-code-{key}"), &fence)
                    .code_block_actions(code_block_copy_actions(
                        flash.clone(),
                        language.clone(),
                        // The whole block, not `visible`: the fold is a
                        // reading aid, and a copy button that quietly hands
                        // back twelve of forty lines would be a trap. (A
                        // drag-selection is the opposite trade — it copies
                        // what is on screen; see `copy_selection`.)
                        body.clone(),
                        shell.copied_recently(&flash),
                        entity.clone(),
                    ))
                    .text_size(sp(CAPTION_SIZE))
                    .line_height(sp(CODE_LINE));
                if folded {
                    code = code.style(
                        TextViewStyle::default()
                            .code_block(StyleRefinement::default().rounded_b(px(0.0))),
                    );
                }
                block = block.child(code);
                if folded {
                    block = block.child(fold_toggle(key, expanded, entity));
                }
                column = column.child(block);
            }
        }
    }
    column.into_any_element()
}

/// The copy affordances shown inline at a code block's top-right.
///
/// Upstream only suppresses its language label when this hook is set
/// (`TextBlock` paints the language there otherwise), so the hook draws the
/// language itself and puts the chip beside it.
///
/// `copied` is read here, at build time, and not inside the closure: the
/// closure runs while the view tree is being laid out, and reading the shell's
/// own entity then is exactly the borrow the render pass is holding.
fn code_block_copy_actions(
    flash: String,
    language: String,
    body: String,
    copied: bool,
    entity: Entity<Shell>,
) -> impl Fn(&gpui_kit::base::text::CodeBlock, &mut Window, &mut gpui_kit::App) -> AnyElement
+ Send
+ Sync
+ 'static {
    move |_, _, _| {
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .when(!language.is_empty(), |this| {
                this.child(
                    div()
                        .px_1()
                        .text_size(sp(CAPTION_SIZE))
                        .text_color(rgb(0x999999))
                        .child(language.clone()),
                )
            })
            .child(copy_chip(
                SharedString::from(format!("copy-{flash}")),
                flash.clone(),
                qcode_i18n::tr("gui.transcript.copy"),
                body.clone(),
                copied,
                entity.clone(),
            ))
            .into_any_element()
    }
}

/// 答案操作按钮（复制 / Markdown / 整轮）只挂在每轮**最终**结果底部：中间
/// 的结果块（文本穿插在工具批次之间的旧段）不挂按钮。最近一轮的按钮显式
/// 展示；更早的轮次默认隐藏，鼠标悬浮到该轮最终结果上才出现——按钮与结果
/// 内容在同一容器里（一体），移到按钮上不会消失，移出容器才隐藏。
///
/// 按钮行**始终占位**：显隐只切换可见性（`invisible`/`visible`），不增删
/// 布局高度——显现与消失时版面不移动，移出后只是空出一段留白。
fn final_answer_with_actions(
    block: usize,
    turn_index: usize,
    is_latest: bool,
    shell: &Shell,
    entity: &Entity<Shell>,
) -> AnyElement {
    let hovered = shell.hovered_answer_turn == Some(turn_index);
    // id 始终存在：保持元素有状态（on_hover 需要），且按轮次唯一。
    let mut column = div()
        .id(("answer-actions-hover", turn_index))
        .flex()
        .flex_col()
        .w_full();
    if !is_latest {
        column = column.on_hover({
            let entity = entity.clone();
            move |hovered, _window, cx| {
                entity.update(cx, |shell, cx| {
                    if *hovered {
                        shell.hovered_answer_turn = Some(turn_index);
                        cx.notify();
                    } else if shell.hovered_answer_turn == Some(turn_index) {
                        shell.hovered_answer_turn = None;
                        cx.notify();
                    }
                });
            }
        });
    }
    column = column.child(block_row(block, shell, entity));
    if let Some(Block::Assistant(text)) = shell.ui.app.blocks.get(block) {
        column = column.child(answer_actions(
            block,
            text,
            turn_index,
            is_latest || hovered,
            shell,
            entity,
        ));
    }
    column.into_any_element()
}

/// The copy chips under an answer: plain text, the markdown source, and — when
/// the answer belongs to a turn — the whole turn (question included).
///
/// The plain-text chip is the default because that is what survives a paste
/// into a chat window or a document; `Markdown` is there for the other errand,
/// pasting an answer back into something that reads markdown.
///
/// `visible` toggles the row between drawn and undrawn, not between present and
/// absent: the row always occupies its layout space, so showing or hiding it
/// never moves the surrounding page.
fn answer_actions(
    block: usize,
    text: &str,
    turn_index: usize,
    visible: bool,
    shell: &Shell,
    entity: &Entity<Shell>,
) -> AnyElement {
    if text.trim().is_empty() {
        return div().into_any_element();
    }
    // Converted on every frame the row is rendered. The transcript is
    // virtualized, so that is a handful of visible answers, not the whole
    // session — and caching the conversion would have to be invalidated as the
    // answer streams.
    let plain = crate::copy_text::plain_text_from_markdown(text);
    let source = text.trim();
    let source_differs = plain != source;
    let plain_flash = format!("answer-{block}");
    let markdown_flash = format!("answer-md-{block}");
    let mut row = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_start()
        .gap_1()
        // 与结果内容的横向内边距对齐；底部留白对应结果块自身的 py_2。
        .px_6()
        .pb_2()
        // 默认不可见、按 `visible` 显现：占位恒定，版面不动。
        .invisible()
        .when(visible, |this| this.visible());
    if !plain.is_empty() {
        row = row.child(copy_chip(
            SharedString::from(format!("copy-{plain_flash}")),
            plain_flash.clone(),
            qcode_i18n::tr("gui.transcript.copy"),
            plain,
            shell.copied_recently(&plain_flash),
            entity.clone(),
        ));
    }
    // `Markdown` only when it differs from the plain text: an answer with no
    // marks would otherwise offer two buttons that put the same string on the
    // clipboard.
    if source_differs {
        row = row.child(copy_chip(
            SharedString::from(format!("copy-{markdown_flash}")),
            markdown_flash.clone(),
            std::borrow::Cow::Borrowed("Markdown"),
            source.to_string(),
            shell.copied_recently(&markdown_flash),
            entity.clone(),
        ));
    }
    if let Some((_, whole)) = turn_copy_text_for(shell, turn_index) {
        let flash = format!("turn-{turn_index}");
        row = row.child(copy_chip(
            SharedString::from(format!("copy-{flash}")),
            flash.clone(),
            qcode_i18n::tr("gui.transcript.copy_turn"),
            whole,
            shell.copied_recently(&flash),
            entity.clone(),
        ));
    }
    row.into_any_element()
}

/// The turn this answer belongs to, plus the plain text of the whole turn
/// (question then answer).
///
/// A turn may finalise several answers (text interleaved between tool
/// batches); copying the whole turn merges them in order rather than carrying
/// only the block the button hangs on. The caller already knows the turn
/// index, so this is a direct lookup instead of the old linear scan.
fn turn_copy_text_for(shell: &Shell, turn_index: usize) -> Option<(usize, String)> {
    let turn = &shell.ui.app.turns[turn_index];
    let question = turn
        .input_block
        .and_then(|block| shell.ui.app.blocks.get(block))
        .and_then(|block| match block {
            Block::User {
                text,
                question_reply,
                ..
            } => {
                // 迟到回答：复制整轮时用解析后的「问题 → 答案」配对文本，
                // 而不是把原始 JSON 复制进剪贴板。
                if question_reply.is_some()
                    && let Some(payload) =
                        qcode_ui_state::question_reply::parse_question_reply(text)
                {
                    let skipped = qcode_i18n::tr("gui.transcript.question_reply.skipped");
                    Some(qcode_ui_state::question_reply::reply_readable(
                        &payload,
                        skipped.as_ref(),
                    ))
                } else {
                    Some(text.clone())
                }
            }
            _ => None,
        });
    // 一个 turn 可能定稿了多段答案（文本穿插在工具批次之间），复制整个
    // turn 时按顺序合并，而不是只带当前这一块。
    let answer = turn
        .answer_blocks
        .iter()
        .filter_map(|block| match shell.ui.app.blocks.get(*block) {
            Some(Block::Assistant(text)) => Some(text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("\n\n");
    let whole = crate::copy_text::turn_copy_text(question.as_deref(), Some(&answer));
    (!whole.is_empty()).then_some((turn_index, whole))
}

/// 父 `subagent` 工具行的容器形态：持有子代理会话组，内部块（回答文本、
/// 内部工具行）只在点击后展开显示。折叠态只留任务摘要与内部块数量，避免
/// 子代理内容与父会话内容平级展示。展开后整段子代理内容放进一个带边框的
/// 正文框（与 thinking 展开块同款）：超过 [`PROCESS_BOX_MAX_LINES`] 行（或
/// 整体超长）框内纵向滚动，框底挂「收起」按钮收起整个子代理（同点击
/// header）。
fn subagent_container_row(
    index: usize,
    group: &str,
    tool: &qcode_ui_state::ToolEntry,
    shell: &Shell,
    entity: &Entity<Shell>,
) -> AnyElement {
    let label = tool_label(&tool.name);
    let summary = short_preview(&tool.summary, FOLD_SUMMARY_COLS);
    let folded = shell.ui.app.child_group_folded(group);
    let count = shell.ui.app.child_block_count(group);
    let mut row = div().flex().flex_col().w_full().px_6().py_1().items_start();
    let mut header = div()
        .flex()
        .flex_row()
        .items_center()
        .justify_start()
        .w_full()
        .gap_1()
        .id(format!("subagent-{index}"))
        .cursor_pointer()
        .text_size(sp(SECONDARY_SIZE))
        .text_color(rgb(0x888888))
        .on_click({
            let group = group.to_string();
            let entity = entity.clone();
            move |_, _, cx| {
                entity.update(cx, |shell, cx| shell.toggle_child_group(&group, cx));
            }
        })
        .child(header_lead(!folded, tool_icon_name(&tool.name), label))
        .children((!folded && !summary.is_empty()).then(|| {
            // 摘要只在折叠态显示：展开后下方正文框里就是完整内容，再挂一遍
            // 摘要会变成两块同样的文字。
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_color(rgb(0x777777))
                .child(format!("· {summary}"))
        }));
    if count > 0 {
        header = header.child(div().text_color(rgb(0x888888)).child(format!("({count})")));
    }
    row = row.child(header);
    if !folded {
        let mut content = div().flex().flex_col().gap_0().w_full();
        for (child_index, child) in shell.ui.app.blocks.iter().enumerate() {
            if child_group(child) == Some(group) {
                content = content.child(block_row(child_index, shell, entity));
            }
        }
        // 与 thinking 正文框同款：超过 15 行（或单行/整体超长 2000 字符）
        // 框内纵向滚动（滚动条宽度为 0），框底挂「收起」按钮收起整个子
        // 代理。收起按钮只在展开态渲染，滚轮认领协议见 process_scroll_bounce。
        let group_blocks = shell
            .ui
            .app
            .blocks
            .iter()
            .filter(|block| child_group(block) == Some(group))
            .collect::<Vec<_>>();
        let (lines, chars) = child_group_measure(&group_blocks);
        let long = lines > PROCESS_BOX_MAX_LINES || chars > OUTPUT_FOLD_CHARS;
        let body = process_scroll_bounce(format!("subagent-{group}"), shell, |handle| {
            div()
                .id(format!("subagent-body-scroll-{group}"))
                .w_full()
                .rounded(px(6.0))
                .bg(rgba(0x7f7f7f08))
                .border_1()
                .border_color(rgba(0x7f7f7f20))
                .p_2()
                .when(long, |this| {
                    this.rounded_b(px(0.0))
                        .max_h(sp(SECONDARY_LINE) * PROCESS_BOX_MAX_LINES as f32)
                })
                .overflow_y_scroll()
                .track_scroll(handle)
                .child(content)
                .into_any_element()
        });
        // collapse_button 的回调要求 `'static`，group 必须持有所有权（与
        // header 的 on_click 同款：先拷一份 String 再 move 进闭包）。
        let group_owned = group.to_string();
        row = row.child(
            div().w_full().pl_8().pr_6().pb_2().child(
                div()
                    .flex()
                    .flex_col()
                    .gap_0()
                    .w_full()
                    .child(body)
                    .when(long, |this| {
                        this.child(collapse_button(format!("subagent-{group}"), entity, {
                            let group = group_owned.clone();
                            move |shell, cx| shell.toggle_child_group(&group, cx)
                        }))
                    }),
            ),
        );
    }
    row.into_any_element()
}

/// 一次 `ask_user` 调用的问答：每题标题（可带眉题）加一行答案。用户自己输入的
/// 文字原样渲染 —— 里面的换行就是多行，不像原始 JSON 那样显示成 `\n`。
fn ask_result_card(pairs: &[qcode_ui_state::question_reply::AskResultPair]) -> AnyElement {
    let skipped = qcode_i18n::tr("gui.transcript.question_reply.skipped").into_owned();
    let mut list = div().flex().flex_col().gap_2().w_full();
    for pair in pairs {
        let mut item = div().flex().flex_col().gap_0p5();
        if let Some(header) = &pair.header {
            item = item.child(
                div()
                    .text_size(sp(CAPTION_SIZE))
                    .text_color(rgb(0x999999))
                    .child(header.clone()),
            );
        }
        item = item.child(
            div()
                .text_size(sp(SECONDARY_SIZE))
                .line_height(sp(SECONDARY_LINE))
                .text_color(rgb(0x888888))
                .child(pair.question.clone()),
        );
        let answer = if pair.values.is_empty() {
            div()
                .text_size(sp(ANSWER_SIZE))
                .line_height(sp(ANSWER_LINE))
                .text_color(rgb(0x999999))
                .child(skipped.clone())
        } else {
            div()
                .text_size(sp(ANSWER_SIZE))
                .line_height(sp(ANSWER_LINE))
                .child(pair.values.join(", "))
        };
        list = list.child(item.child(answer));
    }
    list.into_any_element()
}

/// 迟到回答（超时后用户提交的 `ask_user` 答案）的问答配对卡片：右对齐用户
/// 气泡，每题一行「问题 → 答案」，跳过的题显示专门文案；payload 不可解析
/// 时回退展示原始文本（现状兜底）。
fn question_reply_bubble(
    index: usize,
    text: &str,
    reply: Option<qcode_ui_state::question_reply::QuestionReplyPayload>,
    shell: &Shell,
    images: &[qcode_ui_state::ImageBlock],
    files: &[qcode_ui_state::FileBlock],
) -> AnyElement {
    let skipped = qcode_i18n::tr("gui.transcript.question_reply.skipped").into_owned();
    let mut column = div().flex().flex_col().items_end().gap_2();
    let body = match reply {
        Some(payload) => {
            // 每题：问题（可带眉题）在上，答案行在下；跳过的问题显示专门
            // 文案而不是空行。
            let mut questions = div().flex().flex_col().gap_1();
            for question in &payload.questions {
                let values =
                    qcode_ui_state::question_reply::reply_answer_values(&payload, &question.id);
                let heading = match (&question.header, question.header.as_ref()) {
                    (Some(header), Some(header_text)) if header_text != &question.question => {
                        Some((header.clone(), question.question.clone()))
                    }
                    _ => None,
                };
                let mut pair = div().flex().flex_col().gap_0p5();
                if let Some((header, question)) = heading {
                    pair = pair.child(
                        div()
                            .text_size(sp(CAPTION_SIZE))
                            .text_color(rgb(0x999999))
                            .child(header),
                    );
                    pair = pair.child(
                        div()
                            .text_size(sp(ANSWER_SIZE))
                            .line_height(sp(ANSWER_LINE))
                            .text_color(rgb(0x1a1a1a))
                            .child(question),
                    );
                } else {
                    pair = pair.child(
                        div()
                            .text_size(sp(ANSWER_SIZE))
                            .line_height(sp(ANSWER_LINE))
                            .text_color(rgb(0x1a1a1a))
                            .child(question.question.clone()),
                    );
                }
                let answer = if values.is_empty() {
                    div()
                        .text_size(sp(ANSWER_SIZE))
                        .line_height(sp(ANSWER_LINE))
                        .text_color(rgb(0x999999))
                        .child(skipped.clone())
                } else {
                    div()
                        .text_size(sp(ANSWER_SIZE))
                        .line_height(sp(ANSWER_LINE))
                        .child(values.join(", "))
                };
                questions = questions.child(pair.child(answer));
            }
            questions.into_any_element()
        }
        None => cached_text_view(
            shell,
            format!("user-{index}"),
            &qcode_ui_state::markdown_text::hard_line_breaks(text),
        )
        .code_block_actions(|_, _, _| div().into_any_element())
        .text_size(sp(ANSWER_SIZE))
        .line_height(sp(ANSWER_LINE))
        .into_any_element(),
    };
    column = column.child(
        div()
            .max_w(px(560.0))
            .bg(rgba(0x7f7f7f18))
            .rounded(px(12.0))
            .px_4()
            .py_2()
            .flex()
            .flex_col()
            .child(body),
    );
    // 附件与普通用户消息同款：图片在气泡下方，文件显示为名字 + 大小的 chip。
    for image in images {
        column = column.child(image_tile(image, shell, index));
    }
    for (slot, file) in files.iter().enumerate() {
        column = column.child(
            div()
                .flex()
                .flex_row()
                .items_center()
                .gap_1()
                .rounded(px(6.0))
                .bg(rgba(0x7f7f7f14))
                .px_2()
                .py_1()
                .child(div().text_size(sp(CAPTION_SIZE)).child(file.name.clone()))
                .child(
                    div()
                        .text_size(sp(CAPTION_SIZE))
                        .text_color(rgb(0x999999))
                        .child(human_bytes(file.bytes)),
                )
                .id(("user-file", index * 32 + slot)),
        );
    }
    div()
        .flex()
        .w_full()
        .justify_end()
        .px_6()
        .py_2()
        .child(column)
        .into_any_element()
}

pub(crate) fn block_row(index: usize, shell: &Shell, entity: &Entity<Shell>) -> AnyElement {
    if index >= shell.ui.app.blocks.len() {
        return div()
            .px_4()
            .py_2()
            .child(
                TextView::markdown(format!("streaming-{index}"), shell.ui.app.streaming.clone())
                    .code_block_actions(|_, _, _| div().into_any_element()),
            )
            .into_any_element();
    }

    match &shell.ui.app.blocks[index] {
        Block::User {
            text,
            images,
            files,
            scheduled,
            question_reply,
        } => {
            // A scheduled-task delivery renders as its own card instead of a
            // typed-message bubble (ADR-0059): a clickable title strip holding
            // the wall-clock time and the task title, collapsing the prompt
            // body by default — click the strip to expand / collapse it.
            if let Some(scheduled) = scheduled {
                let open = shell.ui.scheduled_open.contains(&index);
                let prompt = scheduled.prompt.clone();
                let entity = entity.clone();
                let width = shell.card_content_width();
                let title_lines = estimate_card_lines(&scheduled.title, 14.0, width - 60.0);
                let lines = if open {
                    title_lines + estimate_card_lines(&prompt, BODY_SIZE, width)
                } else {
                    title_lines
                };
                let card_text = CardText::from_lines(lines);
                return div()
                    .flex()
                    .flex_col()
                    .w_full()
                    .px_6()
                    .py_2()
                    .child(
                        div()
                            .w_full()
                            .rounded(px(10.0))
                            .border_1()
                            .border_color(rgba(0x7f7f7f20))
                            .bg(rgb(0xffffff))
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            // title 框：比原来调高（py_1 → py_2p5），字体
                            // 放大一档；默认折叠时只有这一条，点它展开 /
                            // 收缩正文。
                            .child(
                                div()
                                    .id(("scheduled-title", index))
                                    .cursor_pointer()
                                    .bg(rgb(0xf1f5f9))
                                    .px_3()
                                    .py_2p5()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_2()
                                    .on_click(move |_, _, cx| {
                                        entity.update(cx, |shell, cx| {
                                            shell.toggle_scheduled_card(index, cx);
                                        });
                                    })
                                    .child(
                                        div()
                                            .text_size(card_text.size(14.0))
                                            .line_height(card_text.line(22.0))
                                            .text_color(rgb(0x555555))
                                            .child(qcode_i18n::trp(
                                                "gui.transcript.scheduled",
                                                std::slice::from_ref(&scheduled.at),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .text_size(card_text.size(14.0))
                                            .line_height(card_text.line(22.0))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(rgb(0x1a1a1a))
                                            .child(scheduled.title.clone()),
                                    )
                                    .child(
                                        // 展开箭头：与折叠行的 chevron 同款，
                                        // 靠右对齐。
                                        div()
                                            .flex_1()
                                            .h(px(22.0))
                                            .flex()
                                            .flex_row()
                                            .items_center()
                                            .justify_end()
                                            .child(conversation_icon(if open {
                                                IconName::ChevronDown
                                            } else {
                                                IconName::ChevronRight
                                            })),
                                    ),
                            )
                            .when(open, |this| {
                                this.child(
                                    div().px_3().py_2().flex().flex_col().child(
                                        // 展开正文最多 12 行：超长先降一号字号，
                                        // 仍超出再纵向滚动（带滚动条）。
                                        div()
                                            .id(("scheduled-content", index))
                                            .h_auto()
                                            .max_h(card_text.max_h())
                                            .overflow_y_scrollbar()
                                            .child(
                                                cached_text_view(
                                                    shell,
                                                    format!("scheduled-{index}"),
                                                    &qcode_ui_state::markdown_text::hard_line_breaks(
                                                        &prompt,
                                                    ),
                                                )
                                                .code_block_actions(|_, _, _| {
                                                    div().into_any_element()
                                                })
                                                .text_size(card_text.size(BODY_SIZE))
                                                .line_height(card_text.line(BODY_LINE)),
                                            ),
                                    ),
                                )
                            }),
                    )
                    .into_any_element();
            }
            // 迟到回答（超时后用户提交的 `ask_user` 答案）渲染成问答配对
            // 卡片，而不是把 `reply_text` 的原始 JSON 当正文展示。结构化
            // `question_reply` 标记与 text 探测双保险：v9 前的日志没有标记，
            // 但 payload 仍在 text 里（event.rs v9 注释），一样走配对渲染。
            let reply = qcode_ui_state::question_reply::parse_question_reply(text);
            if question_reply.is_some() || reply.is_some() {
                return question_reply_bubble(index, text, reply, shell, images, files)
                    .into_any_element();
            }
            let mut column = div().flex().flex_col().items_end().gap_2();
            column = column.child(
                div()
                    .max_w(px(560.0))
                    .bg(rgba(0x7f7f7f18))
                    .rounded(px(12.0))
                    .px_4()
                    .py_2()
                    // 用户问题与回答正文同字号，视觉上是一层正文。
                    .text_size(sp(ANSWER_SIZE))
                    .line_height(sp(ANSWER_LINE))
                    .child(
                        // 用户自己敲的换行是内容，不是 Markdown 的软换行（见
                        // `hard_line_breaks`）：不补成硬换行的话，段内单换行会被
                        // 渲染成一个空格，看起来像被去掉了。
                        cached_text_view(
                            shell,
                            format!("user-{index}"),
                            &qcode_ui_state::markdown_text::hard_line_breaks(text),
                        )
                        .text_size(sp(ANSWER_SIZE))
                        .line_height(sp(ANSWER_LINE)),
                    ),
            );
            // Pictures sit under the question, inside the same bubble column, so
            // folding the execution process can never hide them.
            for image in images {
                column = column.child(image_tile(image, shell, index));
            }
            // Files get a chip line: the bytes live in the store, so the name
            // and size are all the transcript needs.
            for (slot, file) in files.iter().enumerate() {
                column = column.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .rounded(px(6.0))
                        .bg(rgba(0x7f7f7f14))
                        .px_2()
                        .py_1()
                        .child(div().text_size(sp(CAPTION_SIZE)).child(file.name.clone()))
                        .child(
                            div()
                                .text_size(sp(CAPTION_SIZE))
                                .text_color(rgb(0x999999))
                                .child(human_bytes(file.bytes)),
                        )
                        .id(("user-file", index * 32 + slot)),
                );
            }
            div()
                .flex()
                .w_full()
                .justify_end()
                .px_6()
                .py_2()
                .child(column)
                .into_any_element()
        }
        Block::Assistant(text) => markdown_with_folds(index, text, shell, entity),
        Block::Tool(tool) => {
            // 父 `subagent` 工具行是子代理会话组的容器：点击展开/折叠内部
            // 内容，而不是像普通工具行那样展开输出。
            if !tool.child
                && let Some(group) = &tool.group
            {
                return subagent_container_row(index, group, tool, shell, entity);
            }
            let label = tool_label(&tool.name);
            let summary = short_preview(&tool.summary, FOLD_SUMMARY_COLS);
            let expanded = shell.tool_expanded(&tool.call_id);
            // 手动中断/取消不再在头部挂 "cancelled" 标签：那会混进「执行了命令…」
            // 的摘要行里，改成在执行结果（输出块）里用一行灰字标识（见下）。
            let status = (!matches!(
                tool.status,
                Some(ToolStatus::Ok) | Some(ToolStatus::Cancelled) | Some(ToolStatus::Interrupted)
            ))
            .then(|| tool_status(tool.status));
            let mut row = div().flex().flex_col().w_full().px_6().py_1().items_start();
            let mut header = div()
                .flex()
                .flex_row()
                .items_center()
                .justify_start()
                .w_full()
                .gap_1()
                .id(format!("tool-row-{index}"))
                .cursor_pointer()
                .text_size(sp(SECONDARY_SIZE))
                .text_color(rgb(0x888888))
                .on_click({
                    let call_id = tool.call_id.clone();
                    let entity = entity.clone();
                    move |_, _, cx| {
                        entity.update(cx, |shell, cx| {
                            shell.toggle_tool(&call_id, cx);
                        });
                    }
                })
                .child(header_lead(expanded, tool_icon_name(&tool.name), label))
                .children((!expanded && !summary.is_empty()).then(|| {
                    // 摘要只在折叠态显示：展开后下方就是命令/输出正文，header
                    // 再挂摘要会与正文内容重复成两块同样的文字。
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_color(rgb(0x777777))
                        .child(format!("· {summary}"))
                }))
                .children(tool.source.as_ref().map(|source| {
                    // ADR-0108 §5: the origin of loaded third-party content.
                    div().text_color(rgb(0x8a7fd0)).child(format!("· {source}"))
                }))
                .children(tool.diff.as_ref().map(diff_chips));
            if let Some(status) = status {
                header = header.child(
                    div()
                        .text_size(sp(CAPTION_SIZE))
                        .text_color(rgb(0x999999))
                        .child(status),
                );
            }
            row = row.child(header);
            if expanded {
                let mut details = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .w_full()
                    .pl_8()
                    .pr_6()
                    .pb_2();
                // The change itself, above the command/output box.
                if let Some(state) = shell.inline_diff(&tool.call_id) {
                    // The viewer fills its parent, so the card needs a height:
                    // one row per patch line, capped so a huge rewrite does not
                    // push the rest of the turn off screen.
                    let rows = tool
                        .diff
                        .as_ref()
                        .map(|diff| diff.patch.lines().count())
                        .unwrap_or(0);
                    let height = (rows as f32 * DIFF_ROW_HEIGHT).clamp(96.0, 320.0);
                    details = details.child(
                        div()
                            .w_full()
                            .h(px(height))
                            .rounded(px(6.0))
                            .overflow_hidden()
                            .border_1()
                            .border_color(rgba(0x7f7f7f20))
                            .child(Diff::new(&state)),
                    );
                }
                let command = tool
                    .arguments
                    .get("command")
                    .and_then(|value| value.as_str())
                    .map(str::to_string);
                // `ask_user` 的结果是 `{"answers":[…]}`：用户输入里的换行在 JSON 里
                // 是转义的 `\n`，原样显示会把多行回答压成一行。这里按「问题 → 答案」
                // 渲染，换行还原成真换行（见 ask_result_card）。
                let ask_pairs = (tool.name == "ask_user")
                    .then(|| {
                        qcode_ui_state::question_reply::parse_ask_result(&tool.output).map(
                            |answers| {
                                qcode_ui_state::question_reply::ask_result_pairs(
                                    &tool.arguments,
                                    &answers,
                                )
                            },
                        )
                    })
                    .flatten();
                let output_line_count = match &ask_pairs {
                    Some(pairs) => pairs
                        .iter()
                        .map(|pair| {
                            1 + pair
                                .values
                                .iter()
                                .map(|value| value.lines().count())
                                .sum::<usize>()
                        })
                        .sum(),
                    None => tool.output.lines().count(),
                };
                // 长输出（超过 15 行，或单行/整体超长）在框内纵向滚动，不显示
                // 滚动条，框底挂「收起」按钮收起整块；短输出直接完整展示。
                let long_output = output_line_count > PROCESS_BOX_MAX_LINES
                    || tool.output.chars().count() > OUTPUT_FOLD_CHARS;
                let output_key = format!("{index}:output");
                // The command gets its own card so the block reads like a
                // shell transcript: light background, a status dot on the
                // first line, a `$` gutter on every line, and a copy button.
                if let Some(command) = &command {
                    details = details.child(command_card(shell, entity, tool, command, index));
                }
                if !tool.output.is_empty() {
                    // Long output keeps square bottom corners so the collapse
                    // button below reads as one piece with it.
                    let output_scroll_key = format!("output-scroll-{index}");
                    let content =
                        process_scroll_bounce(output_scroll_key.clone(), shell, |handle| {
                            div()
                                .id(output_scroll_key)
                                .w_full()
                                .rounded(px(6.0))
                                .bg(rgba(0x7f7f7f08))
                                .border_1()
                                .border_color(rgba(0x7f7f7f20))
                                .p_2()
                                .flex()
                                .flex_col()
                                .when(long_output, |this| {
                                    this.rounded_b(px(0.0))
                                        .max_h(sp(RESULT_LINE) * PROCESS_BOX_MAX_LINES as f32)
                                })
                                .overflow_y_scroll()
                                .track_scroll(handle)
                                // 命令输出按原样纯文本渲染（mono 字体 + 固定字号），不走
                                // Markdown：shell / git diff 的输出里常含 `#`、`-`、`+`、
                                // `**` 等字符，交给 Markdown 会出现标题变大、列表圆点、
                                // 加粗、灰色框等错乱。这里是简单的展示，忠实于终端即可。
                                .child(match &ask_pairs {
                                    Some(pairs) => ask_result_card(pairs),
                                    None => div()
                                        .w_full()
                                        .font_family(shell.mono_font.clone())
                                        .text_size(sp(RESULT_SIZE))
                                        .line_height(sp(RESULT_LINE))
                                        .text_color(rgb(0x888888))
                                        .child(tool.output.clone())
                                        .into_any_element(),
                                })
                                .into_any_element()
                        });
                    if long_output {
                        let call_id = tool.call_id.clone();
                        details = details.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_0()
                                .w_full()
                                .child(content)
                                .child(collapse_button(output_key, entity, move |shell, cx| {
                                    shell.toggle_tool(&call_id, cx)
                                })),
                        );
                    } else {
                        details = details.child(content);
                    }
                }
                if tool
                    .diff
                    .as_ref()
                    .is_some_and(|diff| !diff.patch.is_empty())
                    && !shell.diff_broken(&tool.call_id)
                {
                    let call_id = tool.call_id.clone();
                    details = details.child(
                        div().flex().flex_row().pt_1().child(
                            Button::new(SharedString::from(format!("view-diff-{index}")))
                                .label(qcode_i18n::tr("gui.transcript.view_diff"))
                                .on_click({
                                    let entity = entity.clone();
                                    move |_, _, cx| {
                                        let call_id = call_id.clone();
                                        entity.update(cx, |shell, cx| {
                                            shell.open_diff_view(&call_id, cx);
                                        });
                                    }
                                }),
                        ),
                    );
                }
                row = row.child(details);
            }
            row.into_any_element()
        }
        Block::Subagent { text, .. } => div()
            .px_6()
            .py_1()
            .text_size(sp(CODE_SIZE))
            .text_color(rgb(0x888888))
            .child(format!("child › {text}"))
            .into_any_element(),
        // 游离的思考块没有 header/折叠态，只做行数上限：超过 15 行纵向
        // 滚动（不显示滚动条），防止超长正文撑开对话框。
        Block::Reasoning(entry) => {
            let long = entry.text.lines().count() > PROCESS_BOX_MAX_LINES
                || entry.text.chars().count() > OUTPUT_FOLD_CHARS;
            let text = process_scroll_bounce(format!("loose-reasoning-{index}"), shell, |handle| {
                div()
                    .id(format!("loose-reasoning-scroll-{index}"))
                    .w_full()
                    .text_size(sp(SECONDARY_SIZE))
                    .line_height(sp(SECONDARY_LINE))
                    .text_color(rgb(0x999999))
                    .when(long, |this| {
                        this.max_h(sp(SECONDARY_LINE) * PROCESS_BOX_MAX_LINES as f32)
                    })
                    .overflow_y_scroll()
                    .track_scroll(handle)
                    .child(
                        cached_text_view(shell, format!("reasoning-{index}"), &entry.text)
                            .code_block_actions(|_, _, _| div().into_any_element())
                            .text_size(sp(SECONDARY_SIZE))
                            .line_height(sp(SECONDARY_LINE)),
                    )
                    .into_any_element()
            });
            div().px_6().py_1().child(text).into_any_element()
        }
        // The todo_write tool already renders its full content inside the tool
        // row; the separate Todo block would show the same items again in a
        // stray gray box, so it is hidden (loose ones are filtered in
        // display_units too).
        Block::Todo(_) => div().into_any_element(),
        Block::Notice(_) => div().into_any_element(),
        Block::Skill(text) => div()
            .px_6()
            .py_2()
            .text_size(sp(SECONDARY_SIZE))
            .line_height(sp(SECONDARY_LINE))
            .child(
                cached_text_view(shell, format!("skill-{index}"), text)
                    .text_size(sp(SECONDARY_SIZE))
                    .line_height(sp(SECONDARY_LINE)),
            )
            .into_any_element(),
    }
}

/// The `1KB +1 -1` chips after a tool row's summary.
fn diff_chips(diff: &ToolDiff) -> Div {
    let additions: u32 = diff.files.iter().map(|file| file.additions).sum();
    let deletions: u32 = diff.files.iter().map(|file| file.deletions).sum();
    let bytes: u64 = diff.files.iter().map(|file| file.bytes).sum();
    let mut row = div().flex().flex_row().items_center().gap_1();
    if bytes > 0 && additions > 0 && deletions == 0 {
        row = row.child(div().text_color(rgb(0x999999)).child(human_bytes(bytes)));
    }
    if additions > 0 {
        row = row.child(
            div()
                .text_color(rgb(0x4c9a68))
                .child(format!("+{additions}")),
        );
    }
    if deletions > 0 {
        row = row.child(
            div()
                .text_color(rgb(0xc26464))
                .child(format!("-{deletions}")),
        );
    }
    row
}

/// Byte counts as the diff header writes them: `842B`, `1.2KB`, `3.4MB`.
pub(crate) fn human_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let value = bytes as f64;
    if value < KB {
        format!("{bytes}B")
    } else if value < KB * KB {
        format!("{:.0}KB", value / KB)
    } else {
        format!("{:.1}MB", value / (KB * KB))
    }
}

/// 执行过程的进行态摘要（dsh 式折叠条）：取第一个仍在执行（尚无结果）的
/// 工具，拼成「正在运行命令 · <参数摘要>」；标题后的细节让用户在折叠状态
/// 也能看到具体在跑什么命令、读哪个文件。分步模式的 step 与老日志的整体
/// process 都用它。`with_detail` 为 false 时只留「正在运行命令」——展开态
/// 下方正文里就是同样的内容，标题不再重复挂摘要。
fn running_title(shell: &Shell, blocks: &[usize], with_detail: bool) -> String {
    for block in blocks {
        let Some(Block::Tool(tool)) = shell.ui.app.blocks.get(*block) else {
            continue;
        };
        if tool.status.is_none() {
            let verb = tool_label(&tool.name);
            let label = qcode_i18n::trp("gui.transcript.running_doing", &[verb]);
            if with_detail {
                let detail = short_preview(&tool.summary, FOLD_SUMMARY_COLS);
                if !detail.is_empty() {
                    return format!("{label} · {detail}");
                }
            }
            return label;
        }
    }
    thinking_live_title(shell, with_detail)
}

/// 正在思考时的折叠条标题：「正在思考 · <最新一段已完成段落的第一行>」。
/// 滚动摘要为空（刚开始、还没写完一段）时只留标识。`with_detail` 为 false
/// 时只留「正在思考」——展开态下方思考行里就是同样的内容，标题不再重复。
fn thinking_live_title(shell: &Shell, with_detail: bool) -> String {
    let label = qcode_i18n::tr("gui.transcript.thinking_live").into_owned();
    if with_detail {
        let preview = live_reasoning_scroll(&shell.ui.app.reasoning_streaming, true);
        if !preview.is_empty() {
            return format!("{label} · {preview}");
        }
    }
    label
}

/// What a turn did, the way the reference UI summarises it: "已编辑3个文件，
/// 读取1个文件，执行2个命令". The counts are of **successful** calls:
/// a failed tool did not actually write / run / read. `None` when nothing falls
/// into one of those buckets, so the caller can fall back to counting items.
fn process_label(shell: &Shell, blocks: &[usize]) -> Option<String> {
    let mut writes = 0usize;
    let mut shells = 0usize;
    let mut subagents = 0usize;
    let mut reads = 0usize;
    let mut web = 0usize;
    let mut sites = 0usize;
    let mut questions = false;
    for block in blocks {
        let Some(Block::Tool(tool)) = shell.ui.app.blocks.get(*block) else {
            continue;
        };
        // 只统计成功的调用：状态是 `Some(Ok)` 才算（已封口的分组都有确定
        // 状态；运行中的分组不显示宏观摘要，`None` 在这里自然被跳过）。
        if tool.status != Some(qcode_core::event::ToolStatus::Ok) {
            continue;
        }
        match tool.name.as_str() {
            "apply_patch" | "edit_file" | "write_file" => writes += 1,
            "run_shell" => shells += 1,
            "subagent" => subagents += 1,
            "read_file" | "list_dir" | "grep" | "glob" => reads += 1,
            "web_fetch" => sites += 1,
            "web_search" => web += 1,
            "ask_user" => questions = true,
            _ => {}
        }
    }
    let mut parts = Vec::new();
    if writes > 0 {
        parts.push(qcode_i18n::trp(
            "gui.transcript.did.writes",
            &[writes.to_string()],
        ));
    }
    if reads > 0 {
        parts.push(qcode_i18n::trp(
            "gui.transcript.did.reads",
            &[reads.to_string()],
        ));
    }
    if shells > 0 {
        parts.push(qcode_i18n::trp(
            "gui.transcript.did.shells",
            &[shells.to_string()],
        ));
    }
    if subagents > 0 {
        parts.push(qcode_i18n::trp(
            "gui.transcript.did.subagents",
            &[subagents.to_string()],
        ));
    }
    if web > 0 {
        parts.push(qcode_i18n::trp(
            "gui.transcript.did.web",
            &[web.to_string()],
        ));
    }
    if sites > 0 {
        parts.push(qcode_i18n::trp(
            "gui.transcript.did.sites",
            &[sites.to_string()],
        ));
    }
    if questions {
        parts.push(qcode_i18n::tr("gui.transcript.did.questions").into_owned());
    }
    // 分句里不再重复「已」也不带「了」：整句由 `summary` 在中文开头补一个
    // 「已」字（英文原样输出）；分隔符也是译文的一部分：中文用逗号、英文用逗号
    // 加空格。
    let separator = qcode_i18n::tr("gui.transcript.did.separator");
    (!parts.is_empty()).then(|| {
        qcode_i18n::trp(
            "gui.transcript.did.summary",
            &[parts.join(separator.as_ref())],
        )
    })
}

/// The pause card: why the turn stopped, what it got done, and the three ways
/// out. Amber rather than red — nothing failed (ADR-0060 §2.7). Rendered only
/// for cost-budget pauses (`pause_card_visible`); the round limit keeps its
/// popup alert card alone, while a cost pause shows that popup *and* this box.
fn pause_card(
    app: &qcode_ui_state::App,
    index: usize,
    shell: &Shell,
    entity: &Entity<Shell>,
) -> Option<AnyElement> {
    let card = qcode_ui_state::PauseCard::of(app, index)?;
    let amber = rgb(0xd9a441);
    let muted = rgba(0x7f7f7fcc);
    let width = shell.card_content_width();
    let headline_text = qcode_i18n::trp("gui.transcript.paused", &[card.headline.as_str()]);
    let commands_line = if card.commands.is_empty() {
        String::new()
    } else {
        let runs: Vec<&str> = card
            .commands
            .iter()
            .map(|line| line.command.as_str())
            .collect();
        let mut line = qcode_i18n::trp("tui.pause.commands", &[runs.join(" · ")]);
        if card.more_commands > 0 {
            line.push_str(&qcode_i18n::trp(
                "tui.pause.more_commands",
                &[(runs.len() + card.more_commands).to_string()],
            ));
        }
        line
    };
    let mut lines = estimate_card_lines(&headline_text, BODY_SIZE, width);
    if let Some(note) = card.window_note.as_deref() {
        lines += estimate_card_lines(note, CAPTION_SIZE, width);
    }
    if let Some(files) = card.files.as_deref() {
        lines += estimate_card_lines(files, SECONDARY_SIZE, width);
    }
    if let Some(summary) = card.summary.as_deref() {
        lines += estimate_card_lines(summary, BODY_SIZE, width);
    }
    for failure in &card.failures {
        lines += estimate_card_lines(failure, SECONDARY_SIZE, width);
    }
    if !commands_line.is_empty() {
        lines += estimate_card_lines(&commands_line, SECONDARY_SIZE, width);
    }
    let card_text = CardText::from_lines(lines);
    let mut content = div().flex().flex_col().gap_1().child(
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .child(
                div()
                    .text_size(card_text.size(BODY_SIZE))
                    .text_color(amber)
                    .child(headline_text),
            )
            .children(card.window_note.as_ref().map(|note| {
                div()
                    .text_size(card_text.size(CAPTION_SIZE))
                    .text_color(muted)
                    .child(note.clone())
            })),
    );
    if let Some(files) = card.files.as_ref() {
        content = content.child(
            div()
                .text_size(card_text.size(SECONDARY_SIZE))
                .text_color(muted)
                .child(files.clone()),
        );
    }
    if let Some(summary) = card.summary.as_ref() {
        content = content.child(
            cached_text_view(shell, format!("pause-summary-{index}"), summary)
                .text_size(card_text.size(BODY_SIZE))
                .line_height(card_text.line(BODY_LINE)),
        );
    }
    for failure in &card.failures {
        content = content.child(
            div()
                .text_size(card_text.size(SECONDARY_SIZE))
                .text_color(rgb(0xd05050))
                .child(format!("✗ {failure}")),
        );
    }
    if !commands_line.is_empty() {
        content = content.child(
            div()
                .text_size(card_text.size(SECONDARY_SIZE))
                .text_color(muted)
                .child(commands_line),
        );
    }
    let buttons = div()
        .flex()
        .flex_row()
        .items_center()
        .gap_2()
        .pt_1()
        .child(
            Button::new(("pause-continue", index))
                .label(qcode_i18n::tr("gui.transcript.resume"))
                .on_click({
                    let entity = entity.clone();
                    move |_, _, cx| {
                        entity.update(cx, |shell, cx| shell.continue_paused_turn(cx));
                    }
                }),
        )
        .child(
            Button::new(("pause-wrap", index))
                .label(qcode_i18n::tr("gui.transcript.wrap_up"))
                .on_click({
                    let entity = entity.clone();
                    move |_, _, cx| {
                        entity.update(cx, |shell, cx| shell.wrap_up_paused_turn(cx));
                    }
                }),
        )
        .child(
            Button::new(("pause-dismiss", index))
                .label(qcode_i18n::tr("gui.transcript.dismiss"))
                .on_click({
                    let entity = entity.clone();
                    move |_, _, cx| {
                        entity.update(cx, |shell, cx| {
                            shell.dismiss_pause();
                            cx.notify();
                        });
                    }
                }),
        )
        .children((shell.ui.app.status.window > 1).then(|| {
            div()
                .text_size(sp(CAPTION_SIZE))
                .text_color(muted)
                .child(qcode_i18n::trp(
                    "ui.pause.window",
                    &[shell.ui.app.status.window.to_string()],
                ))
        }));
    let body = div()
        .flex()
        .flex_col()
        .gap_1()
        .px_6()
        .py_2()
        .w_full()
        .child(
            // 卡片内容最多 12 行：超长先降一号字号，仍超出再纵向滚动。
            div()
                .id(("pause-card-content", index))
                .h_auto()
                .max_h(card_text.max_h())
                .overflow_y_scrollbar()
                .child(content),
        )
        .child(buttons);
    Some(
        div()
            .mx_6()
            .my_2()
            .rounded(px(8.0))
            .border_1()
            .border_color(rgba(0x7f7f7f30))
            .bg(rgba(0xd9a44112))
            .child(body)
            .into_any_element(),
    )
}

/// One attached picture: the bytes are in the attachment store, the ref only
/// names them.
fn image_tile(image: &qcode_ui_state::ImageBlock, shell: &Shell, index: usize) -> AnyElement {
    let Some(id) = qcode_attachments::AttachmentId::from_hex(&image.id) else {
        return div().into_any_element();
    };
    let path = qcode_attachments::AttachmentStore::object_path_in(&shell.data_dir, id);
    // A wiped data directory or a GC pass can remove the object; say so rather
    // than drawing an empty box.
    if !path.exists() {
        return div()
            .text_size(sp(SECONDARY_SIZE))
            .text_color(rgb(0x999999))
            .child(qcode_i18n::tr("gui.transcript.image_unavailable"))
            .into_any_element();
    }
    // Fit inside a 360×260 box, never scaling up past the original.
    let (width, height) = (image.width.max(1) as f32, image.height.max(1) as f32);
    let scale = (360.0 / width).min(260.0 / height).min(1.0);
    div()
        .id(("image", index))
        .w(px((width * scale).max(1.0)))
        .h(px((height * scale).max(1.0)))
        .rounded(px(12.0))
        .overflow_hidden()
        .border_1()
        .border_color(rgba(0x7f7f7f33))
        .child(img(path).object_fit(ObjectFit::Cover).w_full().h_full())
        .into_any_element()
}

#[cfg(test)]
mod duration_tests {
    // 窄导入，**不要** `use super::*`：那会把 crate 根一起 glob 进来，多出的名字
    // 解析足以把本 crate 的 `#[test]` 展开推过递归上限（与 `render/mod.rs` 的
    // `tests`、`window_icon.rs` 同一个坑）。
    use super::{format_elapsed, format_elapsed_in};
    use time::Duration;

    /// 每种量级对一格，连同两个边界（59/60 秒、59:59 / 1 小时）与「零分量」。
    ///
    /// 走 `format_elapsed_in` 而不是切全局 locale：后者是进程级 `AtomicStr`，并行
    /// 测试里互相污染（ADR-0105 §6）。这里要的正是「两种语言各自的形态」，所以
    /// 必须能同时看到两边。
    fn en(seconds: i64) -> String {
        format_elapsed_in("en", Duration::seconds(seconds))
    }

    fn zh(seconds: i64) -> String {
        format_elapsed_in("zh-CN", Duration::seconds(seconds))
    }

    #[test]
    fn english_uses_spaced_units() {
        assert_eq!(en(0), "0s");
        assert_eq!(en(23), "23s");
        assert_eq!(en(59), "59s");
        // 边界：正好一分。
        assert_eq!(en(60), "1m 0s");
        assert_eq!(en(83), "1m 23s");
        assert_eq!(en(3599), "59m 59s");
        // 边界：正好一小时。
        // 正好一小时：三个分量都写全，不省零（见 `format_elapsed_in` 的注释）。
        assert_eq!(en(3600), "1h 0m 0s");
        assert_eq!(en(3603), "1h 0m 3s");
        assert_eq!(en(3723), "1h 2m 3s");
    }

    #[test]
    fn chinese_keeps_the_same_structure() {
        assert_eq!(zh(0), "0秒");
        assert_eq!(zh(23), "23秒");
        assert_eq!(zh(60), "1分0秒");
        assert_eq!(zh(83), "1分23秒");
        assert_eq!(zh(3600), "1小时0分0秒");
        assert_eq!(zh(3603), "1小时0分3秒");
        assert_eq!(zh(3723), "1小时2分3秒");
    }

    /// 负时长（时钟回拨）当 0 处理，不产出 `-5s`。
    #[test]
    fn negative_duration_clamps_to_zero() {
        assert_eq!(en(-5), "0s");
        assert_eq!(zh(-5), "0秒");
    }

    /// `format_elapsed` 必须跟随进程当前语言 —— 它的存在意义就是替掉原来那个
    /// 「同一视图里两种单位」的写法。
    #[test]
    fn format_elapsed_follows_the_current_locale() {
        qcode_i18n::pin_for_tests();
        for seconds in [0, 59, 60, 83, 3599, 3600, 3603, 3723, 86_400] {
            assert_eq!(
                format_elapsed(Duration::seconds(seconds)),
                zh(seconds),
                "钉到 zh-CN 之后，{seconds}s 处应产出中文形态"
            );
        }
    }
}

#[cfg(test)]
mod summary_tests {
    // 窄导入，不要 `use super::*`（理由见 `duration_tests` 的注释）。
    use super::{FOLD_SUMMARY_COLS, display_cols, short_preview};

    /// 英文摘要保持原口径：76 列 ≈ 76 个拉丁字符，超长才挂省略号。
    #[test]
    fn latin_counts_one_column_per_char() {
        assert_eq!(
            short_preview(&"x".repeat(100), FOLD_SUMMARY_COLS),
            format!("{}…", "x".repeat(76))
        );
        assert_eq!(
            short_preview(&"x".repeat(76), FOLD_SUMMARY_COLS),
            "x".repeat(76)
        );
        assert_eq!(
            short_preview(&"x".repeat(75), FOLD_SUMMARY_COLS),
            "x".repeat(75)
        );
        assert_eq!(short_preview("", FOLD_SUMMARY_COLS), "");
    }

    /// 汉字按 2 列计：76 列 ≈ 38 个汉字，与英文摘要视觉等长。
    #[test]
    fn cjk_counts_two_columns() {
        assert_eq!(
            short_preview(&"中".repeat(100), FOLD_SUMMARY_COLS),
            format!("{}…", "中".repeat(38))
        );
        assert_eq!(
            short_preview(&"中".repeat(38), FOLD_SUMMARY_COLS),
            "中".repeat(38)
        );
        assert_eq!(
            short_preview(&"中".repeat(39), FOLD_SUMMARY_COLS),
            format!("{}…", "中".repeat(38))
        );
    }

    /// 混排按列累加：40 个拉丁字符（40 列）+ 36 个汉字（72 列）恰好到 76 列。
    #[test]
    fn mixed_width_accumulates() {
        let text = format!("{}中{}", "a".repeat(40), "中".repeat(60));
        let expected = format!("{}{}…", "a".repeat(40), "中".repeat(18));
        assert_eq!(short_preview(&text, FOLD_SUMMARY_COLS), expected);
    }

    /// 全角标点同样算宽字符（与 `qcode-core` 的 wide 集一致）。
    #[test]
    fn fullwidth_punctuation_is_wide() {
        assert_eq!(
            short_preview(&"，".repeat(50), FOLD_SUMMARY_COLS),
            format!("{}…", "，".repeat(38))
        );
    }

    /// 空白折叠行为不变：连续空白压成一个空格。
    #[test]
    fn whitespace_is_collapsed() {
        assert_eq!(short_preview("a  b   c", FOLD_SUMMARY_COLS), "a b c");
    }

    /// 列宽按 Unicode 范围归类，而不是按 UTF-8 字节数。
    #[test]
    fn display_cols_does_not_count_bytes() {
        assert_eq!(display_cols("中a"), 3);
        assert_eq!(display_cols("。。"), 4);
        assert_eq!(display_cols("abc"), 3);
    }
}

#[cfg(test)]
mod final_answer_tests {
    // 窄导入，不要 `use super::*`（理由见 `duration_tests` 的注释）。
    use super::final_answer_block;
    use qcode_core::event::{TurnStatus, Usage};
    use qcode_ui_state::Turn;
    use time::OffsetDateTime;

    fn turn(status: Option<TurnStatus>, answers: Vec<usize>, ended: bool) -> Turn {
        let now = OffsetDateTime::now_utc();
        Turn {
            id: 1,
            number: 1,
            started_at: now,
            ended_at: ended.then_some(now),
            status,
            input_block: None,
            process: Vec::new(),
            steps: Vec::new(),
            answer_blocks: answers,
            usage: Usage::default(),
            cost_usd: 0.0,
            pause: None,
            continuation: None,
            superseded: false,
        }
    }

    /// 正常完成：最后一个 answer block 就是最终答案。
    #[test]
    fn completed_turn_has_the_last_answer() {
        assert_eq!(
            final_answer_block(&turn(Some(TurnStatus::Completed), vec![1, 2], true)),
            Some(2)
        );
    }

    /// 老日志没有 status：按完成态兜底（与状态行「运行完成」的兜底一致）。
    #[test]
    fn legacy_turn_without_status_treats_the_last_answer_as_final() {
        assert_eq!(final_answer_block(&turn(None, vec![1, 2], true)), Some(2));
    }

    /// 运行中（ask_user 提问前、工具批次之间）没有最终答案。
    #[test]
    fn running_turn_has_no_final_answer() {
        assert_eq!(final_answer_block(&turn(None, vec![1], false)), None);
    }

    /// 中断的回合没有最终答案：最后一个 answer block 只是中断前的中途结果，
    /// 必须跟随宏观折叠收起，不能外泄成「对话结果」展示到最外层。
    #[test]
    fn cancelled_turn_folds_every_answer() {
        assert_eq!(
            final_answer_block(&turn(Some(TurnStatus::Cancelled), vec![1, 2], true)),
            None
        );
    }

    /// 异常失败与预算暂停同样没有最终答案，全部随过程折叠。
    #[test]
    fn failed_and_paused_turns_fold_every_answer() {
        assert_eq!(
            final_answer_block(&turn(Some(TurnStatus::Failed), vec![1], true)),
            None
        );
        assert_eq!(
            final_answer_block(&turn(Some(TurnStatus::Paused), vec![1], true)),
            None
        );
    }

    /// 没有任何 answer block 时自然没有最终答案。
    #[test]
    fn no_answer_blocks_means_no_final_answer() {
        assert_eq!(
            final_answer_block(&turn(Some(TurnStatus::Completed), Vec::new(), true)),
            None
        );
    }

    /// 被新消息插队（superseded）的旧轮：即使 run 最终状态是 Completed，
    /// 最后一段回答也只是停止前的中途结果，必须随宏观折叠一起收起。
    #[test]
    fn superseded_turn_folds_every_answer() {
        let mut superseded = turn(Some(TurnStatus::Completed), vec![1, 2], true);
        superseded.superseded = true;
        assert_eq!(final_answer_block(&superseded), None);
    }
}

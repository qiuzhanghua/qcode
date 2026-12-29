use super::*;

/// 刻度条的固定几何：**每一轮一根刻度，间距固定不压缩**；放不下时滚动刻度条
/// 本身，而不是抽稀刻度（对齐 dsh 的 turn rail）。
///
/// | 常量 | 值 | 作用 |
/// |---|---|---|
/// | [`RAIL_PITCH`] | 10px | 相邻刻度的固定间距 |
/// | [`RAIL_INSET`] | 6px | 内容上下内边距 |
/// | [`RAIL_MAX_HEIGHT`] | 420px | 可见高度上限；再多就靠滚动 |
/// | [`RAIL_BAND_MARGIN`] | 64px | 可见带上下各让出的余量 |
/// | [`RAIL_FADE`] | 24px | 两端渐变的高度，也是自动跟随的安全带 |
const RAIL_PITCH: f32 = 10.0;
const RAIL_INSET: f32 = 6.0;
const RAIL_MAX_HEIGHT: f32 = 420.0;
const RAIL_BAND_MARGIN: f32 = 64.0;
const RAIL_FADE: f32 = 24.0;
/// 滚轮一行折算的像素：`ScrollDelta::Lines` 乘它。
const RAIL_WHEEL_LINE: f32 = RAIL_PITCH * 2.0;

/// 刻度条的几何：内容多高、可见多高、一屏放几根、最远能滚多少。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct RailGeometry {
    /// 内容总高（px）= 轮数 × 间距 + 上下内边距。
    pub(crate) content: f32,
    /// 可见高度（px）：内容高与上限取小。
    pub(crate) height: f32,
    /// 一屏放得下的刻度数（至少 1）。
    pub(crate) visible: usize,
    /// 最大滚动距离（px）；0 表示不用滚。
    pub(crate) max_scroll: f32,
}

pub(crate) fn rail_geometry(total: usize, band: f32) -> RailGeometry {
    let content = total as f32 * RAIL_PITCH + RAIL_INSET * 2.0;
    let cap = (band - RAIL_BAND_MARGIN).clamp(0.0, RAIL_MAX_HEIGHT);
    let height = content.min(cap);
    let visible = (((height - RAIL_INSET * 2.0).max(0.0) / RAIL_PITCH).floor() as usize).max(1);
    RailGeometry {
        content,
        height,
        visible: visible.min(total.max(1)),
        max_scroll: (content - height).max(0.0),
    }
}

/// 滚到 `scroll`（距内容顶部的像素）时该渲染哪几根刻度。
///
/// 只渲染看得见的那几根（虚拟化）：窗口外的刻度不画，几何由「整列上移
/// `scroll`」表达，不需要 spacer。窗口两端含只露出一部分的刻度。
pub(crate) fn rail_window(
    total: usize,
    geometry: &RailGeometry,
    scroll: f32,
) -> std::ops::Range<usize> {
    if total == 0 {
        return 0..0;
    }
    let scroll = scroll.clamp(0.0, geometry.max_scroll);
    // 第 i 根占 [INSET + i*PITCH, INSET + (i+1)*PITCH)；与 [scroll, scroll+height)
    // 有交集的 i 就是可见窗口。
    let first = (((scroll - RAIL_INSET) / RAIL_PITCH).floor().max(0.0) as usize).min(total - 1);
    let last = ((scroll + geometry.height - RAIL_INSET) / RAIL_PITCH)
        .ceil()
        .max(0.0) as usize;
    first..last.clamp(first + 1, total)
}

/// 自动跟随：当前轮（`active`）离开「安全带」时才滚，把它滚到居中；
/// 已经在安全带内就返回 `None`（不动，免得滚动时刻度条一直抖）。
pub(crate) fn rail_follow_scroll(
    total: usize,
    geometry: &RailGeometry,
    active: usize,
    scroll: f32,
) -> Option<f32> {
    if total == 0 || geometry.max_scroll <= 0.0 {
        return None;
    }
    let active = active.min(total - 1);
    let scroll = scroll.clamp(0.0, geometry.max_scroll);
    let center = RAIL_INSET + active as f32 * RAIL_PITCH + RAIL_PITCH / 2.0;
    // 安全带上下各让出 RAIL_FADE；可见高度不够两条带时退化成整条可见区。
    let band = if geometry.height > RAIL_FADE * 2.0 {
        RAIL_FADE
    } else {
        0.0
    };
    if center >= scroll + band && center <= scroll + geometry.height - band {
        return None;
    }
    let target = (center - geometry.height / 2.0).clamp(0.0, geometry.max_scroll);
    ((target - scroll).abs() > 0.5).then_some(target)
}

/// 滚轮之后的滚动位置。`delta_y` 向下为负（gpui 的约定），所以往下滚是加。
pub(crate) fn rail_scrolled(geometry: &RailGeometry, scroll: f32, delta_y: f32) -> f32 {
    (scroll - delta_y).clamp(0.0, geometry.max_scroll)
}

impl Shell {
    pub(crate) fn render_turn_rail(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Expire any pending rail-popup close timer whose time has come.
        if let Some(at) = self.rail_popup_close_at
            && std::time::Instant::now() >= at
        {
            self.rail_popup = None;
            self.rail_popup_close_at = None;
        }
        if self.ui.app.turns.len() < 2 || window.bounds().size.width.as_f32() < 900.0 {
            return div().into_any_element();
        }
        // 滚动时高亮跟着视口走。MessageScroller 的 ScrollBounce 逐帧 notify
        // 当前视图（Shell），所以每次滚动这里都会重渲染；在渲染里直接从
        // scroller 的当前位置重算高亮轮次。只靠 scrolled 状态翻转的观察者
        // 通知会在滚动中段漏掉——高亮停在原地（或只在几个刻度之间跳一下）。
        self.sync_active_turn_from_scroll(cx);
        let total = self.ui.app.turns.len();
        let active = self.active_turn_index();
        let geometry = rail_geometry(total, self.transcript_height.get());
        // 可见高度连上下内边距都不够（窗口太矮）：宁可不画。
        if geometry.height <= RAIL_INSET * 2.0 {
            return div().into_any_element();
        }
        // 自动跟随：当前轮离开安全带才滚；指针在刻度条上时不抢它的位置。
        if !self.rail_hovered
            && let Some(active) = active
            && let Some(target) = rail_follow_scroll(total, &geometry, active, self.rail_scroll)
        {
            self.rail_scroll = target;
        }
        self.rail_scroll = self.rail_scroll.clamp(0.0, geometry.max_scroll);
        let scroll = self.rail_scroll;
        let visible = rail_window(total, &geometry, scroll);
        // 整列上移：窗口第一根在内容里的顶边是 `RAIL_INSET + first*PITCH`，
        // 平移量就是它与 `scroll` 的差（恒在 `0..PITCH`）。
        let shift = scroll - (RAIL_INSET + visible.start as f32 * RAIL_PITCH);
        let mut column = div()
            .absolute()
            .left_0()
            .top(px(-shift))
            .w_full()
            .flex()
            .flex_col()
            .items_end();
        for index in visible {
            // Right-aligned ticks on a shared edge, like a ruler: every turn is
            // a faint 11×3 hairline, the current one is near-black and grows
            // leftwards to 28×3.5, so the marker reads as a longer dash rather
            // than a different colour.
            let current = active == Some(index);
            let (bar_width, bar_height, bar_color) = if current {
                (28.0, 3.5, rgb(0x141414))
            } else {
                (11.0, 3.0, rgb(0xe2e2e2))
            };
            let show_popover = self.rail_popup == Some(index);
            // The tick is a hairline, so the pointer gets the whole row (pitch
            // tall, rail wide) as its hit target.
            let dot = div()
                .w(px(TURN_RAIL_WIDTH))
                .h(px(RAIL_PITCH))
                .flex()
                .items_center()
                .justify_end()
                .cursor_pointer()
                .id(format!("turn-rail-trigger-{index}"))
                .on_hover(cx.listener(move |this, hovered, _window, cx| {
                    if *hovered {
                        this.rail_popup = Some(index);
                        this.rail_popup_close_at = None;
                    } else if this.rail_popup == Some(index) {
                        // Short grace window only to let the pointer travel
                        // from the dot into the popover. Once the pointer
                        // leaves both, the popover must hide — the popover's
                        // own outer div on_hover(false) handles that path,
                        // and this timer catches the case where the user
                        // jumps straight from dot → nowhere.
                        this.rail_popup_close_at =
                            Some(std::time::Instant::now() + std::time::Duration::from_millis(200));
                    }
                    cx.notify();
                }))
                .on_click(cx.listener(move |this, _, _window, cx| {
                    // 点刻度时顺手关掉悬停预览卡：卡片留在原地会把后续其它
                    // 刻度的点击吞掉（见上方 offset 注释），点了就该消失。
                    this.rail_popup = None;
                    this.rail_popup_close_at = None;
                    this.jump_to_turn(index, cx);
                }))
                .child(
                    div()
                        .w(px(bar_width))
                        .h(px(bar_height))
                        .rounded(px(bar_height / 2.0))
                        .bg(bar_color)
                        .hover(|style| style.bg(rgb(0x9a9a9a))),
                );
            let popup =
                gpui_kit::base::Popup::new(format!("rail-popup-{index}"), dot.into_any_element())
                    // RightCenter + 足够大的 offset：卡片整体落在刻度条左侧。
                    // offset 若太小，卡片会压住刻度条本身（trigger 是整行
                    // 34px 宽，卡片右缘 = 行右缘 ? offset）——卡片的 occlude
                    // 面把下面刻度（包括正要点的那个）的点击抢走，跳到卡片
                    // 所属的那一轮而不是被点的那一轮，整个刻度条都点不动。
                    .anchor(gpui_kit::Anchor::RightCenter)
                    .offset(px(40.0));
            let popup = if show_popover {
                popup.content(self.build_rail_popover(cx, index))
            } else {
                popup
            };
            column = column.child(popup);
        }
        // 还能往上/往下滚时，那一端盖一条从背景色到透明的渐变，作为「还有刻度」
        // 的提示（不画滚动条：刻度条太窄，滚动条比刻度还抢眼）。
        let background = cx.theme().background;
        let transparent = background.opacity(0.0);
        let fade_top = scroll > 0.5;
        let fade_bottom = scroll < geometry.max_scroll - 0.5;
        let frame = div()
            .id("turn-rail-frame")
            .relative()
            .w_full()
            .h(px(geometry.height))
            .overflow_hidden()
            // 指针在刻度条上时暂停自动跟随，别让刻度在指针底下跑掉。
            .on_hover(cx.listener(|this, hovered, _window, cx| {
                if this.rail_hovered != *hovered {
                    this.rail_hovered = *hovered;
                    cx.notify();
                }
            }))
            // 只有真能滚时才吃掉滚轮；全部刻度都放得下时不拦，滚轮照旧滚对话。
            .when(geometry.max_scroll > 0.0, |frame| {
                frame.on_scroll(cx.listener(|this, event: &ScrollEvent, _window, cx| {
                    let total = this.ui.app.turns.len();
                    let geometry = rail_geometry(total, this.transcript_height.get());
                    let delta = event.delta.pixel_delta(px(RAIL_WHEEL_LINE)).y.as_f32();
                    let next = rail_scrolled(&geometry, this.rail_scroll, delta);
                    if next != this.rail_scroll {
                        this.rail_scroll = next;
                        cx.notify();
                    }
                    cx.stop_propagation();
                }))
            })
            .child(column)
            .when(fade_top, |frame| {
                frame.child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .w_full()
                        .h(px(RAIL_FADE))
                        .bg(linear_gradient(
                            180.0,
                            linear_color_stop(background, 0.0),
                            linear_color_stop(transparent, 1.0),
                        )),
                )
            })
            .when(fade_bottom, |frame| {
                frame.child(
                    div()
                        .absolute()
                        .bottom_0()
                        .left_0()
                        .w_full()
                        .h(px(RAIL_FADE))
                        .bg(linear_gradient(
                            180.0,
                            linear_color_stop(transparent, 0.0),
                            linear_color_stop(background, 1.0),
                        )),
                )
            });
        div()
            .w(px(TURN_RAIL_WIDTH))
            .flex()
            .flex_col()
            .items_end()
            .justify_center()
            .child(frame)
            .into_any_element()
    }

    /// Build the hover-popover body for a rail dot: the turn's question and
    /// answer as two message cards, each shaped like the transcript itself —
    /// a bold first line and the remaining lines in muted grey. Clicking
    /// anywhere in the card jumps to that turn.
    ///
    /// The card is allowed half of the *transcript* viewport (not the window:
    /// the composer must keep its space), and the text is fitted to that
    /// budget rather than clipped mid-line.
    pub(crate) fn build_rail_popover(
        &mut self,
        cx: &mut Context<Self>,
        turn_index: usize,
    ) -> gpui_kit::AnyElement {
        let budget = (self.transcript_height.get() * 0.5).clamp(220.0, 620.0);
        // 14px padding top and bottom, two 22px titles, a 13px divider, gaps.
        const CHROME: f32 = 96.0;
        const LINE: f32 = 20.0;
        let body_total = (((budget - CHROME) / LINE).floor() as usize).max(2);
        let question_lines = (body_total * 3 / 5).max(1);
        let answer_lines = body_total.saturating_sub(question_lines).max(1);

        let (question_title, question_body) = match self.ui.app.turns.get(turn_index) {
            Some(turn) => turn
                .input_block
                .and_then(|idx| self.ui.app.blocks.get(idx))
                .and_then(|block| match block {
                    Block::User {
                        text,
                        question_reply,
                        ..
                    } => {
                        // 迟到回答：侧栏预览同样展示解析后的问答配对文本，
                        // 避免把原始 JSON 放进标题/正文。
                        if question_reply.is_some()
                            && let Some(payload) =
                                qcode_ui_state::question_reply::parse_question_reply(text)
                        {
                            let skipped = qcode_i18n::tr("gui.transcript.question_reply.skipped");
                            Some(head_and_body(
                                &qcode_ui_state::question_reply::reply_readable(
                                    &payload,
                                    skipped.as_ref(),
                                ),
                            ))
                        } else {
                            Some(head_and_body(text))
                        }
                    }
                    _ => None,
                })
                .unwrap_or_else(|| {
                    (
                        qcode_i18n::trp("gui.rail.turn", &[turn.number.to_string()]),
                        String::new(),
                    )
                }),
            None => (String::new(), String::new()),
        };
        let (answer_title, answer_body) = match self.ui.app.turns.get(turn_index) {
            Some(turn) => turn
                .answer_blocks
                .last()
                .copied()
                .and_then(|idx| self.ui.app.blocks.get(idx))
                .and_then(|block| match block {
                    Block::Assistant(text) => Some(head_and_body(text)),
                    _ => None,
                })
                .unwrap_or_else(|| {
                    if turn.running() {
                        (
                            qcode_i18n::tr("gui.rail.answering").to_string(),
                            String::new(),
                        )
                    } else {
                        (
                            qcode_i18n::tr("gui.rail.no_answer").to_string(),
                            String::new(),
                        )
                    }
                }),
            None => (String::new(), String::new()),
        };

        div()
            .id(format!("rail-popover-{turn_index}"))
            .w(px(520.0))
            .max_h(px(budget))
            .flex()
            .flex_col()
            .gap_2()
            .p(px(14.0))
            .overflow_hidden()
            .bg(rgb(0xffffff))
            .rounded(px(12.0))
            .border_1()
            .border_color(rgb(0xe6e6e6))
            // The card floats over the transcript; without elevation it reads
            // as part of the conversation.
            .shadow_lg()
            .cursor_pointer()
            .on_hover(cx.listener(move |this, hovered, _window, cx| {
                if *hovered {
                    // Pointer inside the popover — cancel any pending close
                    // so the dot's 200ms grace window doesn't shut us down.
                    this.rail_popup_close_at = None;
                } else {
                    // Pointer fully left the popover. Schedule a zero-delay
                    // close (expires next render) so the card snaps hidden.
                    this.rail_popup_close_at = Some(std::time::Instant::now());
                }
                cx.notify();
            }))
            // A click has to be caught on the way *down*: the popup dismisses
            // itself when the press lands, so an `on_click` on the card would
            // never fire — the element is gone before the button comes up.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _window, cx| {
                    this.rail_popup = None;
                    this.rail_popup_close_at = None;
                    this.jump_to_turn(turn_index, cx);
                }),
            )
            .child(message_section(
                &question_title,
                &question_body,
                question_lines,
                rgb(0x111111),
                rgb(0x6b6b6b),
            ))
            .child(div().h(px(1.0)).flex_none().bg(rgb(0xe8e8e8)))
            .child(message_section(
                &answer_title,
                &answer_body,
                answer_lines,
                rgb(0x333333),
                rgb(0x808080),
            ))
            .into_any_element()
    }

    pub(crate) fn render_floating_actions(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.ui.app.turns.is_empty() {
            return div().into_any_element();
        }
        div()
            .absolute()
            .bottom(px(20.0))
            .right(px(28.0))
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .p_1()
            .rounded(px(10.0))
            .bg(rgba(0x7f7f7f20))
            .border_1()
            .border_color(rgba(0x7f7f7f20))
            .child(
                Button::new("jump-latest")
                    .icon(IconName::ArrowDown)
                    .accessibility_label(qcode_i18n::tr("gui.rail.jump_to_bottom"))
                    .tooltip(qcode_i18n::tr("gui.rail.jump_to_bottom"))
                    .on_click(cx.listener(|this, _, _window, cx| this.jump_to_bottom(cx))),
            )
            .into_any_element()
    }
}

/// Splits a message into a title line and the rest. Only the title loses its
/// markdown noise (`#`, `>`, bullets, leading spaces) — the body stays
/// verbatim, markdown included, because this is a preview and not rendered
/// output.
pub(crate) fn head_and_body(text: &str) -> (String, String) {
    let trimmed = text.trim();
    let mut lines = trimmed.lines();
    let title = lines
        .next()
        .map(|line| {
            line.trim_start_matches(['#', '>', '-', '*', ' '])
                .trim()
                .to_string()
        })
        .unwrap_or_default();
    let body = lines.collect::<Vec<_>>().join("\n");
    (title, body.trim().to_string())
}

/// Fits `text` into `budget` visual lines, appending an ellipsis when it does
/// not fit. A visual line is a rough wrap estimate: 44 characters covers a
/// wide CJK line on a 520px card, and over-estimating only costs a few unused
/// pixels.
pub(crate) fn fit_lines(text: &str, budget: usize) -> String {
    const PER_LINE: usize = 44;
    if text.is_empty() || budget == 0 {
        return String::new();
    }
    let mut kept: Vec<String> = Vec::new();
    let mut used = 0;
    for line in text.lines() {
        let span = line.chars().count().max(1).div_ceil(PER_LINE);
        if used + span <= budget {
            used += span;
            kept.push(line.to_string());
            continue;
        }
        let room = budget.saturating_sub(used);
        if room > 0 {
            let mut clipped: String = line.chars().take(room * PER_LINE - 1).collect();
            clipped.push('…');
            kept.push(clipped.trim_end().to_string());
        } else if let Some(last) = kept.last_mut() {
            last.push('…');
        }
        return kept.join("\n");
    }
    kept.join("\n")
}

/// One message card section: bold first line, muted body.
fn message_section(
    title: &str,
    body: &str,
    body_lines: usize,
    title_color: impl Into<Hsla>,
    body_color: impl Into<Hsla>,
) -> Div {
    let (title_color, body_color) = (title_color.into(), body_color.into());
    let body = fit_lines(body, body_lines);
    div()
        .flex()
        .flex_col()
        .gap_1()
        .min_w_0()
        .child(
            div()
                .text_size(sp(15.0))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(title_color)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(title.to_string()),
        )
        .children((!body.is_empty()).then(|| {
            div()
                .text_size(sp(13.0))
                .line_height(sp(20.0))
                .text_color(body_color)
                .child(body)
        }))
}

#[cfg(test)]
mod tests {
    use super::{
        RAIL_FADE, RAIL_INSET, RAIL_MAX_HEIGHT, RAIL_PITCH, RailGeometry, rail_follow_scroll,
        rail_geometry, rail_scrolled, rail_window,
    };

    /// 少轮数时整条就是内容高度、不用滚；多轮数时高度封顶，超出的靠滚动。
    #[test]
    fn geometry_caps_the_height_and_counts_visible_ticks() {
        let few = rail_geometry(3, 800.0);
        assert_eq!(few.content, 3.0 * RAIL_PITCH + RAIL_INSET * 2.0);
        assert_eq!(few.height, few.content, "放得下就不封顶");
        assert_eq!(few.visible, 3);
        assert_eq!(few.max_scroll, 0.0);

        let many = rail_geometry(100, 800.0);
        assert_eq!(many.height, RAIL_MAX_HEIGHT);
        assert_eq!(many.visible, 40, "(420 - 12) / 10");
        assert_eq!(many.max_scroll, many.content - RAIL_MAX_HEIGHT);

        // 可见带比上限还矮时，封顶跟着可见带走。
        let short = rail_geometry(100, 200.0);
        assert_eq!(short.height, 200.0 - 64.0);
        assert_eq!(short.visible, 12);

        // 窗口矮到连内边距都不够：高度 0，渲染侧据此不画。
        assert_eq!(rail_geometry(100, 50.0).height, 0.0);
    }

    /// 窗口只覆盖看得见的刻度：滚到顶是前 42 根，滚到底是最末 42 根。
    #[test]
    fn the_window_follows_the_scroll_offset() {
        let geometry = rail_geometry(100, 800.0);
        assert_eq!(rail_window(100, &geometry, 0.0), 0..42);
        assert_eq!(rail_window(100, &geometry, geometry.max_scroll), 58..100);
        assert_eq!(rail_window(100, &geometry, 100.0), 9..52);
        // 全部放得下时就是全部。
        let few = rail_geometry(3, 800.0);
        assert_eq!(rail_window(3, &few, 0.0), 0..3);
        // 越界的滚动位置按夹紧后的算。
        assert_eq!(rail_window(100, &geometry, 99_999.0), 58..100);
    }

    /// 自动跟随：当前轮在安全带内不动；出了带才滚，且滚完一定在带内。
    #[test]
    fn follow_scrolls_only_when_the_active_tick_leaves_the_safe_band() {
        let geometry = rail_geometry(100, 800.0);
        // active=20 的中心 211 落在 [24, 396] 内：不动。
        assert_eq!(rail_follow_scroll(100, &geometry, 20, 0.0), None);
        // active=50 的中心 511 超出安全带：滚到让它居中。
        let target = rail_follow_scroll(100, &geometry, 50, 0.0).expect("要滚");
        assert_eq!(target, 511.0 - geometry.height / 2.0);
        // 滚过去之后就该稳定下来，不再要求移动。
        assert_eq!(rail_follow_scroll(100, &geometry, 50, target), None);
        // 滚到底时当前轮回到第一根：要滚回顶部。
        assert_eq!(
            rail_follow_scroll(100, &geometry, 0, geometry.max_scroll),
            Some(0.0)
        );
        // 放得下（不能滚）时永远不动。
        let few = rail_geometry(3, 800.0);
        assert_eq!(rail_follow_scroll(3, &few, 0, 0.0), None);
        // 可见高度不足两条渐变带时安全带退化成整条可见区：在可见区里的不动，
        // 出了可见区照样滚到居中。
        let tiny = RailGeometry {
            content: 1000.0,
            height: RAIL_FADE,
            visible: 1,
            max_scroll: 1000.0 - RAIL_FADE,
        };
        assert_eq!(rail_follow_scroll(100, &tiny, 0, 0.0), None);
        assert_eq!(
            rail_follow_scroll(100, &tiny, 5, 0.0),
            Some(61.0 - RAIL_FADE / 2.0)
        );
    }

    /// 滚轮：向下（delta 为负）是往下滚，两端夹紧。
    #[test]
    fn the_wheel_moves_the_rail_and_clamps_at_both_ends() {
        let geometry = rail_geometry(100, 800.0);
        assert_eq!(rail_scrolled(&geometry, 0.0, -60.0), 60.0);
        assert_eq!(rail_scrolled(&geometry, 0.0, 60.0), 0.0, "往下滚过头夹在顶");
        assert_eq!(
            rail_scrolled(&geometry, geometry.max_scroll, -60.0),
            geometry.max_scroll,
            "往下滚过头夹在底"
        );
    }
}

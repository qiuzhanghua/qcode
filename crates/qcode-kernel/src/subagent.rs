//! Engine-backed sub-agent runner.
//!
//! A `subagent` tool call creates a fresh session and runs a nested turn loop
//! with the same provider, policy and approver. The child tool registry is the
//! parent's registry minus `subagent`, so nesting stops at depth one. Child
//! events go to their own JSONL file; the parent gets only the final answer.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;
use qcode_core::approval::Approver;
use qcode_core::cost::Pricing;
use qcode_core::engine::{RunOptions, TurnContext, run_turn};
use qcode_core::event::{Event, SessionStarted};
use qcode_core::network::SharedNetwork;
use qcode_core::policy::Policy;
use qcode_core::provider::Provider;
use qcode_core::snapshot::SnapshotStore;
use qcode_core::store::SessionStore;
use qcode_core::tool::{ToolContext, ToolRegistry};
use qcode_tools::subagent::{SubagentOutcome, SubagentRequest, SubagentRunner};
use tokio_util::sync::CancellationToken;

/// Receives child events for live progress in a frontend.
pub type ChildEventSink = Arc<dyn Fn(&Event) + Send + Sync>;

pub struct EngineSubagent {
    store: SessionStore,
    provider: Arc<dyn Provider>,
    tools: ToolRegistry,
    policy: Policy,
    approver: Arc<dyn Approver>,
    workspace: PathBuf,
    model: String,
    context_window: Option<u64>,
    pricing: Option<Pricing>,
    network: Option<SharedNetwork>,
    snapshots: Option<SnapshotStore>,
    on_event: Option<ChildEventSink>,
    /// Parent `AGENTS.md` snapshot, handed to the child so it works under the
    /// same project rules as the parent.
    agents_md: Option<String>,
    /// Parent `# Skills` index snapshot; the child's `skill` tool loads bodies
    /// on demand from the same registry it already has.
    skills: Option<String>,
}

/// Build the runner used by the `subagent` tool. The caller extends the parent
/// registry with `SubagentTool::new(runner)`; `tools` here is the *child*
/// registry (no subagent tool). `agents_md` / `skills` are the parent's
/// instruction snapshots, copied into the child's system prompt so a delegation
/// works under the same rules. `on_event` forwards child progress to the
/// frontend; headless runs pass `None`.
#[allow(clippy::too_many_arguments)]
pub fn build(
    store: &SessionStore,
    provider: Arc<dyn Provider>,
    tools: ToolRegistry,
    policy: &Policy,
    approver: Arc<dyn Approver>,
    workspace: &Path,
    model: &str,
    context_window: Option<u64>,
    pricing: Option<Pricing>,
    network: Option<SharedNetwork>,
    snapshots: Option<SnapshotStore>,
    agents_md: Option<String>,
    skills: Option<String>,
    on_event: Option<ChildEventSink>,
) -> Arc<dyn SubagentRunner> {
    Arc::new(EngineSubagent {
        store: store.clone(),
        provider,
        tools,
        policy: policy.clone(),
        approver,
        workspace: workspace.to_path_buf(),
        model: model.to_string(),
        context_window,
        pricing,
        network,
        snapshots,
        on_event,
        agents_md,
        skills,
    })
}

#[async_trait]
impl SubagentRunner for EngineSubagent {
    async fn run(
        &self,
        parent: &ToolContext,
        request: SubagentRequest,
        cancel: CancellationToken,
    ) -> Result<SubagentOutcome, String> {
        // The child inherits the parent's root set verbatim (ADR-0087): same
        // directories, same labels, same read-only flags. `create_task` would
        // have derived a single root from `self.workspace`, which is right only
        // when the parent's root *is* its working directory — true for `qc run`
        // and the TUI, wrong for a GUI task with several configured roots.
        let roots = parent.roots.clone();
        // Which session spawned this one. Empty when the call came from outside
        // a turn (a test), which is not worth recording.
        let parent_id = (!parent.session_id.is_empty()).then(|| parent.session_id.clone());
        // A turn with no roots (a GUI draft) still has one: the engine hands it
        // a private turn temp dir. The child gets the same treatment implicitly
        // by inheriting the empty set, so keep `create_task`'s cwd-derived root
        // only when the parent genuinely has none.
        let meta = SessionStarted {
            model: self.model.clone(),
            provider: self.provider.name().to_string(),
            cwd: self.workspace.display().to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            parent: parent_id,
        };
        let created = if roots.is_empty() {
            self.store.create_task(&meta)
        } else {
            self.store.create_task_with_roots(&meta, roots)
        }
        .map_err(|err| qcode_i18n::trp("kernel.err.subagent_session", &[err.to_string()]))?;
        let session_id = created.id;
        // 子代理继承父任务的权限预设（不覆写它逐字继承来的 roots 读写标记）。
        // 不继承的话，完全访问下的子代理会在工作区围栏内跑，与父任务的授权
        // 不一致，而模型看不到这层差别。
        if parent.preset != qcode_core::task::AccessPreset::WorkspaceWrite
            && let Err(error) = self.store.inherit_access_preset(&session_id, parent.preset)
        {
            tracing::warn!(%error, session = %session_id, "sub-agent preset inheritance failed");
        }
        // Forward the task open events too so the parent sees the child id and
        // its initial root configuration before the first tool call.
        if let Some(sink) = &self.on_event {
            sink(&created.started);
            sink(&created.configured);
        }

        let options = RunOptions {
            session_id: &session_id,
            model: &self.model,
            input: request.task,
            cwd: self.workspace.clone(),
            max_turns: request.max_turns,
            cancel,
            // Child cost is not folded into the parent turn; the child session
            // records its own usage.
            // Child usage/cost is folded into the parent turn by the engine.
            pricing: self.pricing,
            max_cost_usd: None,
            on_delta: None,
            context_window: self.context_window,
            // The child works under the parent's rules: the `AGENTS.md` and
            // skills-index snapshots taken when the parent's turn started.
            agents_md: self.agents_md.clone(),
            skills: self.skills.clone(),
            network: self.network.clone(),
            // The child never receives images: its task is text.
            attachments: Vec::new(),
            inbox: None,
            // A child never continues a pause itself: spending more of the
            // parent's budget is the parent's (or the user's) call.
            continuation: None,
            scheduled: None,
            goal_round: None,
        };

        let sink = self.on_event.clone();
        let outcome = run_turn(
            TurnContext {
                store: &self.store,
                provider: self.provider.as_ref(),
                tools: &self.tools,
                policy: &self.policy,
                approver: self.approver.as_ref(),
                snapshots: self.snapshots.as_ref(),
                scheduler: None,
                // 子代理不登记定时任务（注册表已剔除该组工具），
                // 驱动状态同样无从谈起。
                driver: qcode_core::scheduler::DriverStatus::Unknown,
                questioner: None,
            },
            options,
            move |event| {
                if let Some(sink) = &sink {
                    sink(event);
                }
            },
        )
        .await
        .map_err(|err| err.to_string())?;

        // A child that ran out of budget is not finished. Say so in the text the
        // parent reads, or the parent will treat a half-done task as done
        // (ADR-0060 §2.10).
        let text = match &outcome.pause {
            Some(pause) => format!(
                "{}\n\n[child paused: {} — the task above is incomplete; \
                 either continue it yourself or report this to the user]",
                outcome.text,
                match pause.limit {
                    qcode_core::event::PauseLimit::Turns(limit) =>
                        format!("used {}/{} turns", pause.used.turns, limit),
                    qcode_core::event::PauseLimit::Usd(limit) =>
                        format!("cost ${:.2} of ${limit:.2}", pause.used.cost_usd),
                }
            ),
            None => outcome.text,
        };

        Ok(SubagentOutcome {
            text,
            session_id,
            turns: outcome.turns,
            cancelled: outcome.cancelled,
            usage: outcome.usage,
            cost_usd: outcome.cost_usd,
        })
    }
}

#[cfg(test)]
mod tests {
    use qcode_core::approval::AutoApprove;
    use qcode_core::event::EventKind;
    use qcode_providers::MockProvider;

    use super::*;

    #[tokio::test]
    async fn runs_a_child_turn_in_its_own_session() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = SessionStore::new(dir.path());
        let workspace = tempfile::tempdir().expect("workspace");
        let provider: Arc<dyn Provider> = Arc::new(MockProvider::text("child answer"));
        let tools = ToolRegistry::default();
        let policy = Policy::default();
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = {
            let seen = seen.clone();
            Arc::new(move |event: &Event| {
                seen.lock().expect("event lock").push(event.clone());
            }) as ChildEventSink
        };

        let runner = build(
            &store,
            provider,
            tools,
            &policy,
            Arc::new(AutoApprove),
            workspace.path(),
            "mock-1",
            Some(128_000),
            Some(Pricing {
                input_usd_per_mtok: 1.0,
                output_usd_per_mtok: 2.0,
                ..Pricing::default()
            }),
            None,
            None,
            // 继承行为由 `tests/subagent_inherits.rs` 端到端覆盖；这里用的是
            // 「什么都没有」那一路，与改动前的盲跑语义一致。
            None,
            None,
            Some(sink),
        );

        let outcome = runner
            .run(
                &ToolContext::for_roots(Vec::new()),
                SubagentRequest {
                    task: "investigate the bug".to_string(),
                    max_turns: 4,
                },
                CancellationToken::new(),
            )
            .await
            .expect("subagent run");

        assert_eq!(outcome.text, "child answer");
        assert_eq!(outcome.turns, 1);
        assert!(!outcome.cancelled);
        assert_eq!(outcome.usage.input_tokens, Some(12));
        assert!(outcome.cost_usd > 0.0, "child cost should be priced");

        let forwarded = seen.lock().expect("event lock");
        assert!(
            matches!(forwarded[0].kind, EventKind::SessionStarted(_)),
            "first forwarded event should open the child session"
        );
        assert_eq!(forwarded[0].session, outcome.session_id);
        assert!(forwarded.iter().any(|event| matches!(
            &event.kind,
            EventKind::AssistantMessage(message)
                if message.blocks.iter().any(|block| matches!(
                    block,
                    qcode_core::event::ContentBlock::Text { text } if text == "child answer"
                ))
        )));

        let events = store.load(&outcome.session_id).expect("child session");
        assert!(matches!(events[0].kind, EventKind::SessionStarted(_)));
        assert!(events.iter().any(|event| matches!(
            &event.kind,
            EventKind::UserMessage(message) if message.text == "investigate the bug"
        )));
        assert!(events.iter().any(|event| matches!(
            &event.kind,
            EventKind::AssistantMessage(message)
                if message.blocks.iter().any(|block| matches!(
                    block,
                    qcode_core::event::ContentBlock::Text { text } if text == "child answer"
                ))
        )));

        // ADR-0087: a child session names its parent, so the GUI can keep it out
        // of the task sidebar instead of listing every sub-agent as a peer.
        match &events[0].kind {
            EventKind::SessionStarted(started) => assert!(started.parent.is_none()),
            _ => panic!("first event should open the session"),
        }
    }

    /// A child works in the *parent turn's* roots, and those roots are re-keyed
    /// to the child: a root id always names the session that owns it.
    #[tokio::test]
    async fn a_child_inherits_the_parent_roots_under_its_own_ids() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = SessionStore::new(dir.path());
        let workspace = tempfile::tempdir().expect("workspace");
        let provider: Arc<dyn Provider> = Arc::new(MockProvider::text("child answer"));
        let runner = build(
            &store,
            provider,
            ToolRegistry::default(),
            &Policy::default(),
            Arc::new(AutoApprove),
            workspace.path(),
            "mock-1",
            Some(128_000),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let parent = store
            .create_task(&SessionStarted {
                model: "mock-1".to_string(),
                provider: "mock".to_string(),
                cwd: workspace.path().display().to_string(),
                version: "0.0.0".to_string(),
                parent: None,
            })
            .expect("parent session");
        let second = qcode_core::task::Root {
            id: format!("{}-docs", parent.id),
            label: "docs".to_string(),
            path: workspace.path().join("docs"),
            access: qcode_core::task::RootAccess::ReadOnly,
            primary: false,
        };
        let mut parent_roots = store.task(&parent.id).expect("parent task").roots;
        parent_roots.push(second);
        let mut ctx = ToolContext::for_roots(parent_roots.clone());
        ctx = ctx.with_session_id(&parent.id);

        let outcome = runner
            .run(
                &ctx,
                SubagentRequest {
                    task: "look at the docs".to_string(),
                    max_turns: 4,
                },
                CancellationToken::new(),
            )
            .await
            .expect("subagent run");

        let child = store.task(&outcome.session_id).expect("child task");
        // Same directories, same labels, same access; the child's own ids.
        let shape = |roots: &[qcode_core::task::Root]| {
            roots
                .iter()
                .map(|root| {
                    (
                        root.label.clone(),
                        root.path.clone(),
                        root.access,
                        root.primary,
                    )
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(shape(&child.roots), shape(&parent_roots));
        for root in &child.roots {
            assert!(
                root.id.starts_with(&format!("{}-", outcome.session_id)),
                "root id {} should belong to the child session",
                root.id
            );
        }

        let events = store.load(&outcome.session_id).expect("child log");
        match &events[0].kind {
            EventKind::SessionStarted(started) => {
                assert_eq!(started.parent.as_deref(), Some(parent.id.as_str()));
            }
            _ => panic!("first event should open the session"),
        }
    }
}

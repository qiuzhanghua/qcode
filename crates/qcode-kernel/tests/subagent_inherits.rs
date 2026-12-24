//! Sub-agent instruction inheritance: the child session's system prompt
//! carries the parent's `AGENTS.md` and skills-index snapshots, so a
//! delegation works under the same rules instead of blind.

use std::sync::Arc;

use qcode_core::approval::AutoApprove;
use qcode_core::event::{ContentBlock, Usage};
use qcode_core::policy::Policy;
use qcode_core::provider::{Role, StopReason, StreamEvent};
use qcode_core::scheduler::DriverStatus;
use qcode_core::store::SessionStore;
use qcode_core::tool::{ToolContext, ToolRegistry};
use qcode_providers::MockProvider;
use qcode_tools::subagent::SubagentRequest;
use tokio_util::sync::CancellationToken;

#[tokio::test]
async fn child_session_carries_the_parent_instructions() {
    let dir = tempfile::tempdir().expect("temp dir");
    let store = SessionStore::new(dir.path());

    // One child call, plain text; the provider records every request so the
    // test can inspect the system prompt the child actually received.
    let provider = MockProvider::scripted(vec![vec![
        StreamEvent::Started,
        StreamEvent::TextDelta("child ok".to_string()),
        StreamEvent::Usage(Usage {
            input_tokens: Some(12),
            output_tokens: Some(6),
            ..Usage::default()
        }),
        StreamEvent::Ended {
            stop_reason: StopReason::EndTurn,
        },
    ]]);

    let runner = qcode_kernel::subagent::build(
        &store,
        Arc::new(provider.clone()),
        ToolRegistry::default(),
        &Policy::default(),
        Arc::new(AutoApprove),
        dir.path(),
        "mock-1",
        None,
        None,
        None,
        None,
        Some("use tabs; no TODOs".to_string()),
        Some("# Skills\n\n- `x` (user): y".to_string()),
        None,
    );

    let parent = ToolContext {
        roots: Vec::new(),
        temp_dir: None,
        cancel: CancellationToken::new(),
        interrupt: CancellationToken::new(),
        network: None,
        scheduler: None,
        driver: DriverStatus::Unknown,
        questioner: None,
        call_id: String::new(),
        session_id: String::new(),
        approval_mode: qcode_core::approval::ApprovalMode::Manual,
        preset: qcode_core::task::AccessPreset::WorkspaceWrite,
        grant: qcode_core::tool::ApprovalGrant::default(),
        model: String::new(),
    };

    let outcome = runner
        .run(
            &parent,
            SubagentRequest {
                task: "child task".to_string(),
                max_turns: 2,
            },
            CancellationToken::new(),
        )
        .await
        .expect("child turn");

    assert_eq!(outcome.text, "child ok");

    // The child ran exactly once: the skills index stays in the system prompt,
    // and the parent's AGENTS.md arrives as the leading guidance user message.
    let requests = provider.requests();
    assert_eq!(requests.len(), 1, "one child provider call expected");
    assert!(
        requests[0].system.contains("# Skills"),
        "child system prompt lacks the skills index:\n{}",
        requests[0].system
    );
    let lead = &requests[0].messages[0];
    assert_eq!(
        lead.role,
        Role::User,
        "AGENTS.md must lead as a user message"
    );
    let lead_text = match &lead.blocks[0] {
        ContentBlock::Text { text } => text,
        other => panic!("leading message must be text, got {other:?}"),
    };
    assert!(
        lead_text.contains("use tabs; no TODOs"),
        "child messages lack the parent AGENTS.md:\n{lead_text}"
    );
}

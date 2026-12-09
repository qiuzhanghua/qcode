use super::*;

/// Appends events for one session while keeping `seq` and `turn` consistent.
pub struct SessionWriter<'a> {
    pub(crate) store: &'a SessionStore,
    pub(crate) session_id: String,
    pub(crate) seq: u64,
    pub(crate) turn: u32,
    /// 当前步骤号：随后 `append` 写入的事件继承它。0 = 非 process 事件。
    pub(crate) step: u32,
    /// Held for the lifetime of the turn; two writers cannot share a session.
    pub(crate) _lock: SessionLock,
}

/// 取本回合的会话锁，容忍「别人只是短暂占一下」。
///
/// 会话锁要回答的是「**另一个 turn** 正在写这个会话吗」，所以 `SessionStore::lock`
/// 是抢不到立刻报 `Locked`。但有一个*合法*的短暂占用者：会话标题生成。标题任务在
/// 回合开始前就启动（设计上让模型调用与回合重叠，见 `title.rs`），它落盘时要拿同一
/// 把锁——一次 `load` + `append`，几毫秒。如果这几毫秒正好落在回合抢锁的窗口里，
/// 回合就把「标题写了个标题」当成「另一个进程在跑这个会话」直接失败：
/// `error: 会话已经以写入方式打开：<id>`，用户看到的是一次莫名其妙的中断。
///
/// 所以这里给 `Locked` 一个很短的宽限：真正的并发 turn 会一直占着锁，宽限过后照旧
/// 报 `Locked`（行为不变，只是晚了 300ms）；而标题那种毫秒级占用会被让过去。
fn take_the_turn_lock(store: &SessionStore, session_id: &str) -> Result<SessionLock, StoreError> {
    use std::time::{Duration, Instant};

    const GRACE: Duration = Duration::from_millis(300);
    const STEP: Duration = Duration::from_millis(10);

    let deadline = Instant::now() + GRACE;
    loop {
        match store.lock(session_id) {
            Err(StoreError::Locked(_)) if Instant::now() < deadline => {
                std::thread::sleep(STEP);
            }
            other => return other,
        }
    }
}

impl<'a> SessionWriter<'a> {
    pub fn resume(store: &'a SessionStore, session_id: &str) -> Result<Self, StoreError> {
        let lock = take_the_turn_lock(store, session_id)?;
        // A previous run may have died between `tool_call` and `tool_result`.
        store.repair_interrupted(session_id)?;
        let events = store.load(session_id)?;
        let seq = events.last().map(|event| event.seq).unwrap_or(0);
        let turn = events.last().map(|event| event.turn).unwrap_or(0);
        Ok(Self {
            store,
            session_id: session_id.to_string(),
            seq,
            turn,
            step: 0,
            _lock: lock,
        })
    }

    /// Set the step number for the current model round; later `append` calls
    /// inherit it. `0` means "not a process event" and is the default.
    pub fn set_step(&mut self, step: u32) {
        self.step = step;
    }

    /// Record the shell-environment sample for a session that is about to run
    /// (ADR-0064). Lives outside `run_turn` because the snapshot comes from the
    /// tool layer: the caller samples, then hands the report here, so the event
    /// lands before the turn it describes.
    pub fn record_shell_audit(
        store: &'a SessionStore,
        session_id: &str,
        audit: crate::event::ShellEnvSampled,
    ) -> Result<(), StoreError> {
        if audit.is_quiet() {
            return Ok(());
        }
        let mut writer = Self::resume(store, session_id)?;
        writer.append(crate::event::EventKind::ShellEnvSampled(audit), &mut |_| {})?;
        Ok(())
    }

    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    pub fn append(
        &mut self,
        kind: EventKind,
        sink: &mut dyn FnMut(&Event),
    ) -> Result<Event, StoreError> {
        let seq = self.seq + 1;
        let mut event = Event::new(seq, &self.session_id, self.turn, kind);
        event.step = self.step;
        self.store.append(&event)?;
        self.seq = seq;
        sink(&event);
        Ok(event)
    }

    pub fn begin_turn(
        &mut self,
        input: &str,
        continuation: Option<Continuation>,
        attachments: &[qcode_attachments::AttachmentRef],
        scheduled: Option<crate::schedule::ScheduledMessage>,
        goal_round: Option<crate::goal::GoalRound>,
        sink: &mut dyn FnMut(&Event),
    ) -> Result<(), StoreError> {
        self.turn += 1;
        self.append(
            EventKind::TurnStarted(TurnStarted {
                input: input.to_string(),
            }),
            sink,
        )?;
        self.append(
            EventKind::UserMessage(UserMessage {
                starts_segment: false,
                queued_id: None,
                text: input.to_string(),
                attachments: attachments.to_vec(),
                continuation,
                question_reply: None,
                scheduled,
                goal_round,
            }),
            sink,
        )?;
        Ok(())
    }

    pub fn turn(&self) -> u32 {
        self.turn
    }
}

#[cfg(test)]
mod shell_audit_tests {
    use super::*;
    use crate::event::{EventKind, SessionStarted, ShellEnvSampled};
    use crate::store::SessionStore;

    fn session(store: &SessionStore) -> String {
        let meta = SessionStarted {
            model: "mock-1".to_string(),
            provider: "mock".to_string(),
            cwd: "/tmp".to_string(),
            version: "0.0.0".to_string(),
            parent: None,
        };
        store.create_task(&meta).expect("create task").id
    }

    #[test]
    fn the_sample_is_written_before_the_turn_it_belongs_to() {
        // ADR-0064: the log says what the agent's shell saw.
        let dir = tempfile::tempdir().expect("temp dir");
        let store = SessionStore::new(dir.path());
        let id = session(&store);

        SessionWriter::record_shell_audit(
            &store,
            &id,
            ShellEnvSampled {
                program: "/bin/zsh".to_string(),
                count: 126,
                added: vec!["JAVA_HOME".to_string()],
                removed: Vec::new(),
                duration_ms: 725,
                cached: false,
                error: None,
            },
        )
        .expect("record");

        let events = store.load(&id).expect("load");
        let audit = events
            .iter()
            .find_map(|event| match &event.kind {
                EventKind::ShellEnvSampled(audit) => Some(audit),
                _ => None,
            })
            .expect("the audit event is in the log");
        assert_eq!(audit.program, "/bin/zsh");
        assert_eq!(audit.count, 126);
        assert_eq!(audit.added, vec!["JAVA_HOME".to_string()]);
        assert_eq!(audit.duration_ms, 725);
        assert!(!audit.cached);
    }

    /// 会话标题在回合之前启动，它落盘要拿同一把会话锁——几毫秒，却可能正好落在
    /// 回合抢锁的窗口里。以前那几毫秒会让回合以为「另一个进程在跑这个会话」而
    /// 直接失败（`qc run` 偶发 `error: 会话已经以写入方式打开`，并行跑测试时尤其
    /// 明显）。这里用一个真的短暂占用者把那个窗口造出来。
    #[test]
    fn a_brief_foreign_lock_holder_does_not_kill_the_turn() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = SessionStore::new(dir.path());
        let id = session(&store);

        let holder = std::thread::spawn({
            let store = SessionStore::new(dir.path());
            let id = id.clone();
            move || {
                // 50ms：远超「标题 load + append」，远短于 GRACE。
                let lock = store.lock(&id).expect("the title writer gets the lock");
                std::thread::sleep(std::time::Duration::from_millis(50));
                drop(lock);
            }
        });
        std::thread::sleep(std::time::Duration::from_millis(5));

        SessionWriter::resume(&store, &id).expect("the turn waits out a millisecond holder");
        holder.join().expect("holder");
    }

    /// 真正的并发 turn 会一直占着锁，宽限过后仍然要报 `Locked`——否则
    /// 「两个 turn 不许同时写一个会话」这条不变量就被磨掉了。
    #[test]
    fn a_turn_that_never_lets_go_is_still_reported() {
        let dir = tempfile::tempdir().expect("temp dir");
        let store = SessionStore::new(dir.path());
        let id = session(&store);

        let held = store.lock(&id).expect("first lock");
        let error = match SessionWriter::resume(&store, &id) {
            Ok(_) => panic!("a held lock must refuse the turn"),
            Err(error) => error,
        };
        assert!(matches!(error, StoreError::Locked(_)), "{error:?}");
        drop(held);
    }

    #[test]
    fn a_quiet_sample_leaves_no_trace() {
        // Sampling off, or a first attempt that produced nothing: no row.
        let dir = tempfile::tempdir().expect("temp dir");
        let store = SessionStore::new(dir.path());
        let id = session(&store);
        let before = store.load(&id).expect("load").len();

        SessionWriter::record_shell_audit(
            &store,
            &id,
            ShellEnvSampled {
                program: "/bin/zsh".to_string(),
                count: 0,
                added: Vec::new(),
                removed: Vec::new(),
                duration_ms: 0,
                cached: false,
                error: None,
            },
        )
        .expect("record");

        assert_eq!(store.load(&id).expect("load").len(), before);
    }
}

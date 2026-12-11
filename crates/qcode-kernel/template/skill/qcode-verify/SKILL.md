---
name: qcode-verify
description: 完成/提交前的验证清单：目标 crate 的 check/test、fmt/clippy 影响面、夹具与快照回归、跨 crate 用 make check。
---

# qcode 完成前验证

按改动面选择验证命令：

- **单 crate**：`cargo check -p <crate>` 保证编译；`cargo test -p <crate>` 跑该 crate 测试。
- **fmt / clippy**：`cargo fmt --check` 与 `cargo clippy -D warnings` 覆盖改动文件；
  跨 crate 时跑 `make check` 全量。
- **夹具与快照**：改动影响 `eval/fixtures/`、TUI/GUI 快照或会话事件格式时，
  跑对应 `tests/snapshots` 与 `qcode-eval` 相关用例；夹具是评测输入，不改夹具去迎合结果。
- **真实 API / 事件格式**：改动会话事件、provider 契约或 MCP 面时，跑对应 e2e 与
  快照回归。
- **全量门禁**：跨 crate 改动在提交前跑 `make check`；报告实际跑过的命令。

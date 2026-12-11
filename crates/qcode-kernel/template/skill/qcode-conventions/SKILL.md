---
name: qcode-conventions
description: 本仓库编码约定：注释语言随文件、公共签名稳定、typed error 与局部化文案、改动配测试、设计先读 docs/design。
---

# qcode 编码约定

- **设计先读文档**：任何跨 crate 行为改动前，先读 `docs/design/` 里对应的设计文档与
  `DECISIONS.md`，按其约束实现；不存在的场景先写设计再动手。
- **注释随文件现状**：中文或英文均可，与所在文件一致；不解释显而易见的代码。
- **公共签名稳定**：不改动已发布 crate 的公共项签名，除非任务明确要求；
  跨 crate 引用用 crate 名而非路径。
- **错误处理**：用 typed error（`thiserror`）与 `qcode_i18n::trp` 局部化文案；
  不写裸 `panic` / `unwrap` 于库代码路径。
- **改动配测试**：行为改动带单测；跨 crate 或模型可见改动带端到端 / 快照覆盖。
- **文案进字典**：用户可见文案一律进 `qcode-i18n/locales/`，代码不硬编码。

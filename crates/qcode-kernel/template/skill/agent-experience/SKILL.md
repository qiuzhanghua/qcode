---
name: agent-experience
description: Use when writing or changing a model-facing tool definition (name, description, parameter schema, or system-prompt section), and when designing skills, context loading, or multi-step workflows — to make information discoverable and use context efficiently.
---

# Agent Experience Design

Make the model's interface cheap to navigate: keep the context it must read small, make every deferred resource discoverable, and put each rule where the model will look for it.

## Context-loading principles

- **Start with minimal context:** expose purpose, available actions, and constraints first; load detailed instructions when needed.
- **Make discovery explicit:** every deferred resource needs a clear description and a reliable way to retrieve it. In qcode, a skill's bundled files are read by relative path through the `skill` tool's `file` parameter.
- **Keep critical constraints visible:** permissions, destructive effects, and required validation should appear before the relevant action.
- **Prefer bounded outputs:** return concise results with identifiers or paths for retrieving details; avoid dumping entire logs or documents.
- **Use locality:** include a bounded amount of likely-needed adjacent context with an operation's result. Mark omissions and truncation explicitly, and provide a way to retrieve more.
- **Evaluate total work:** saving context is useful only if it does not cause more searches, repeated reads, or mistakes.

## Tool definitions

- **Delete obvious constraints.** Omit rules the model learns from the call result, such as a missing file failing to read or a failed send not being delivered.
- **Describe behavior, not implementation.** State what the tool does and returns; omit internal mechanisms and the output markers the model sees in results.
- **Put parameter rules on the parameter.** Defaults, ranges, pairing, and when-to-set rules belong in that parameter's description or schema.
- **Say each fact once.** Do not repeat the tool definition in its system-prompt section, a parameter description in the tool description, or one tool's rules in another tool.
- **Measure the change.** Compare first-turn prompt tokens before and after a tool-definition change.

## Skill design

A qcode skill is a directory containing `SKILL.md` (YAML frontmatter with `name` + `description`, then a Markdown body) plus optional bundled files. Only `name` and `description` enter the system prompt; the body loads only when the model calls the `skill` tool.

- **`description` is a trigger, not a summary.** State when to use the skill; do not summarize its process — a workflow summary invites the model to follow the summary instead of reading the body.
- **Directory name must equal `name`.** Only lowercase letters, digits, and hyphens are allowed.
- **Push detail into bundled files.** Keep `SKILL.md` small and reference `references/…` so detail loads only on demand.
- **Make bundled files addressable.** Reference them by path relative to the skill root via the `skill` tool's `file` parameter, never by a host-specific path.
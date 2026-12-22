# qcode tool equivalents

These skills are written against a generic agent tool set. In qcode, map each
tool named in a skill to the following. Where a skill names something that does
not exist here (notably "enter plan mode"), adapt the instruction rather than
invent a tool.

| Generic / skill text | qcode tool | Notes |
|---|---|---|
| `Skill` tool, "invoke the X skill" | `skill` | Pass the skill `name`; request a bundled file by its relative path |
| `Task` tool, subagent, implementer, reviewer | `subagent` | Same workspace, own session log; cannot spawn another subagent; default 20 turns |
| `TodoWrite` | `todo_write` | |
| `Read` | `read_file` | |
| `Write` | `write_file` | |
| `Edit` (exact-string replace) | `edit_file` | |
| `apply_patch` | `apply_patch` | same name |
| `Glob` | `glob` | |
| `Grep` | `grep` | |
| `Bash`, run a command | `run_shell` | |
| `WebFetch` | `web_fetch` | |
| `WebSearch` | `web_search` | |
| `AskUserQuestion` | `ask_user` | |
| `EnterPlanMode` / `ExitPlanMode` | (none) | qcode has no plan mode; adapt the branch to "write the plan" / "start implementing" |

The file tools and `run_shell` still go through qcode's approval policy. Naming
a tool in a skill only describes what the model may ask for; it grants no
permission by itself.
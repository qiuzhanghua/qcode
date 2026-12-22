# Recall batteries

Probes for [the taxonomy](../SKILL.md#taxonomy). Every hit needs semantic judgment — the batteries over-match by design, and they under-match by nature, so pair them with an unpatterned read of the densest prose in scope.

## Invocation rules

- Add `--hidden --glob '!.git/**'` so dot-directories are searched; ripgrep skips dot-directories by default.
- Exclusions go last so a later include cannot re-admit them: `--glob '!vendor/**' --glob '!node_modules/**'`, plus recorded fixture and snapshot directories in scope and the skill's own directory (it quotes leaked wording as calibration). The owning reference (`../SKILL.md`) also self-hits through its quoted evidence; judge it as evidence, not usage.
- Natural-language lines carry `-i` so sentence-initial capitals hit ("This PR adds…", "Probably fine…"); the first line, which matches code patterns, stays case-sensitive — `-i` would turn `\bT\d\b` and `\bP-I\b` into noise.
- Bound complete phrases. `\bthis PR\b` must match "this PR adds" without matching "this project", "this process", or "this provider".
- A zero-hit pattern proves nothing until it matches a known positive, and a noisy pattern proves nothing until it rejects a near-miss negative. Calibrate both before trusting a corpus result.
- Target authoring-language probes at the opposite-language surface: search one language's residue in prose whose language is otherwise another, and skip generic ASCII searches that are too noisy around code and identifiers.

## English battery

```sh
rg -n --hidden '\(decision \d|\(audit [A-Z]\d|design §|plan §|design ledger|\(B ruling|\bP-I\b|\bW\d\b|\bT\d\b' ...
rg -n --hidden -i '\bthis PR\b|\bthis branch\b|\bthis stack\b|\blater PRs?\b|\bprevious commits?\b|\bthis commit\b' ...
rg -n --hidden -i '\bused to\b|\bno longer\b|\bpreviously\b|\bthe old\b|\bwas renamed\b|\bwas moved\b' ...
rg -n --hidden -i '\bv1\b|this cut|\bcut \d|\btoday\b|\bfor now\b|roadmap' ...
rg -n --hidden -i 'rejected in review|review round|reviewer|as of v\d' ...
rg -n --hidden -i 'probably |should be enough|should suffice|it simply|is safe —|is safe --' ...
rg -n --hidden '§\d' ...
```

## Authoring-language batteries

Search foreign-language residue in prose whose language is otherwise another, for example Chinese slips in an English codebase (and the reverse). Extend per project:

```sh
# Authoring-language slips in otherwise-English Markdown.
rg -n --hidden '设计稿|评审|旧版|不再|以前|遗留|私有' --glob '*.md' ...
```

## Known false-positive families

- **Instrumental "used to"** — "the key used to sign requests" is instrumental, not temporal.
- **Runtime old/new** — "the old connection drains before the new one accepts" names live objects during handover, not repo states.
- **"This PR" in process docs** — documentation *about* PR workflow legitimately says "PR"; the ban is on a doc adopting one PR's vantage about the code.
- **`v1` as protocol or path segment** — `/v1/chat` endpoints are identifiers, not version stamps.
- **`§N` with a committed owner** — external standards and committed docs that own their §-numbering stay citable by section.
- **Runtime "today" and recorded timestamps** — natural time, not a repository version stamp.
- **Alternatives-considered sections** — "rejected" inside a decision record's Alternatives slot is the sanctioned home, not review choreography.
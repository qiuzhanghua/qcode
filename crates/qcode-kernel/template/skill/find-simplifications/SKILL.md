---
name: find-simplifications
description: Find evidence-backed simplifications in code, APIs, configuration, tests, and prose; write or consolidate proposals, identify small inline cleanups, or assess simplifications from another branch. Use for removing dead, duplicated, speculative, or unnecessarily maintained behavior and infrastructure.
---

# Finding Simplifications

Find changes that remove maintained obligations: APIs, representations, lifecycle states, configuration paths, dependencies, tests, or documentation. Prefer a few well-supported candidates over a count of deletions. This is guidance, not a checklist; keep the user's scope and distinguish a survey from permission to implement its proposals.

## Establish scope and constraints

Read the project's architecture and testing guidance before judging a module. Consult existing design documents and decision records for intentional choices; archived records are historical examples, not current authority. Do not propose deleting an intentional seam (a twin adapter, a persistence abstraction) unless the user explicitly overrides that constraint. Unused members within a protected design remain candidates when their removal preserves its purpose.

For broad requests, divide independent domains among subagents (for example persistence, model/tool assembly, UI, execution, build/scripts/tests/documentation). Give each agent a bounded domain and require consumer evidence and rejected alternatives. Inspect substantial production machinery as well as obvious unused symbols.

## Search for removable obligations

Use these questions to guide discovery. Requirements, checks, and design records introduced by the code under review are design choices to assess, not independent evidence that its distinctions are necessary.

- **Does a declared feature have a complete effect path?** Trace producer, transformations, provider or endpoint support, and observable result. A field copied everywhere may still have no setter, no reader, or only implementations that reject it. Follow authoritative reads and precedence to find forwarded values that are shadowed before use.
- **Which distinctions change a consumer's action?** First ask whether the distinction, field, or adapter is needed at all. Consider deleting a distinction separately from relocating its declaration. Several internal states may require one model-facing status or one usable identifier. Preserve required authorization, residency, durability, and ownership behavior.
- **Could a smaller explicit behavior remove the subsystem?** Fixed intervals or caller-supplied arguments can eliminate generalized schedulers, persisted defaults, or automatic rollback. Name the capability given up and the machinery deleted. A production caller makes this a behavior decision, not an automatic rejection.
- **Can a consumer read the authoritative value when needed?** Look for copied histories, promotion ledgers, invalidation events followed by reads, and feature caches beside a shared projection. Derivation or reuse may delete subscriptions, retained data, and recovery paths together.
- **Is composition being mistaken for policy?** Optional service presence or a provider method can express availability without deciding deployment behavior. Explicit configuration or a caller-intent operation may remove registries and dependency checks.
- **What owns the complete maintenance cost?** Trace duplicate application trees, demo launchers used by products, and installation helpers with their own upgrade lifecycle. Compare the entire removed system with the replacement, including residual glue.

## Prove reachability and the trade-off

Search exact symbols, property reads and writes, discriminants, event and wire strings, config keys, package names, and both `.method(` and `method(` forms. Tests and declarations can show a contract without proving a shipped producer or consumer. Include production sources, runtime scripts, shipped config, manifests and exports, generated assets, and installed-package consumers. A public third-party extension path can be intentional despite zero repository call sites.

For each candidate, record the current owner, effective producer/consumer path, what disappears, what remains, capability and compatibility effects, and the strongest reason to retain it. Distinguish removal of unreachable or unread behavior from a narrower public behavior with an explicit loss, and reject a candidate that breaks a retained obligation, merely relocates the same complexity, or has no meaningful reduction. Small local improvements belong in actionable `TODO`/`FIXME` comments, not standalone design records.

## Preserve ownership and failure semantics

For copies, freezes, validators, and callback captures, name the value's origin, next owner, and trust boundary. Parsers, config loaders, queues, durable files, workers, processes, and wire decoders own or validate their inputs. A frozen root does not prove its descendants immutable, and equal ids do not prove object identity.

For asynchronous machinery, map each promise, flag, cancellation path, disposer, and reservation to its owner and transition. Collapse mechanisms only when they express the same fact. Preserve synchronous publication and rollback, callback containment, first-terminal-outcome arbitration, worker/process ownership, and dispose-to-quiescence where required.

## Replace infrastructure only for a net reduction

Search existing dependencies before adding a package. Identify the exact implementation and dedicated tests the replacement deletes, its maintenance and transitive cost, and every residual behavior the glue must preserve. Exercise the mismatches most likely to defeat the replacement: protocol truncation, cancellation and teardown, configured bounds, deterministic test clocks, platform packaging, and source versus built entry points. A library that covers framing but still requires rebuilding the same framing to enforce a limit is not a simplification.

## Record, consolidate, and validate

When prose is in scope, remove code-restating or remotely owned explanations while preserving local behavior, timing, ownership, and failure obligations. Update affected docs, model-visible catalogs, configuration, and generated files with their owning change.

A substantial proposal states: Problem, Proposal, Alternatives considered, Acceptance criteria, and Risks, with concrete consumer evidence, the removed maintenance cost, the capability given up, and observable acceptance conditions. Update an existing decision record when the decision is the same; do not create duplicate records. Preserve partial decisions and current durable, compatibility, or rejected-alternative obligations.

When folding another branch, compare its independent diff against the target base, port only supported non-overlapping proposals, and consolidate overlapping rationale. Closing another PR requires authorization or clear ownership of that housekeeping.
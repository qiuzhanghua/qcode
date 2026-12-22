---
name: error-handling
description: Apply error-handling principles when designing or reviewing failures, error classes and codes, tool failures, recovery, retries, background tasks, and user-visible error reports.
---

# Error Handling

Define failures, their owners, and what remains safe after failure.

## Typed, structured failures

Expected failures need declared types, stable discriminants, and handling-relevant details. Reuse the codebase's error conventions, preserve causes, and separate machine identity from display text. Never route handling by parsing messages. Unexpected defects may remain plain errors; containment must never turn them into success.

Every failure a caller may act on should carry a stable, machine-addressable identity — a type or code — kept distinct from the human-readable message. A code names the failure class its consumers act on, not the call site; add a code rather than reuse one whose meaning differs. Preserve structure across layers: never re-wrap a typed error in a plain error, store only its message for a later rethrow, or drop its identity while redacting text. A process or worker boundary transports the identity and reconstructs the error.

Convert foreign failures where the dependency is owned: OS errno, SDK, protocol, native, and cross-process errors become the owning module's error with the original as the `cause`; a foreign numeric or vendor code belongs in the message, not in the stable code.

## Tool failures

The tool layer should preserve a failure's identity so retry policy, UI, and analytics can route on it rather than on message text. Every failure a tool can reach should carry a structured identity; a bare string that callers parse means the failure cannot be acted on reliably.

A denial whose reasons the caller must distinguish supplies structured detail (name/code), not just text. A failure the model must not treat as success is an error result; a successful domain outcome in a non-ideal state, such as a non-zero exit or no matches, stays a success value, and a success-shaped failure value is allowed only when the output schema documents it. Tests assert the identity of each expected failure path, not only the message.

## Catch, recover, or stop

For each failure, define handling and reporting owners, containment, and guarantees: valid invariants, absent/partial/committed/unknown effects, and cleanup responsibility. Background work retains these obligations.

Catching limits exception propagation, not mutations. Only the affected state's owner can establish safe continuation. Otherwise stop dependent work, discard invalid state or instances, or escalate. Logging alone is not recovery. Retries require safe repetition, cancellation, and an explicit owner; finite operations need budgets, while continuing supervision needs lifecycle ownership and observable degradation.

### Empty catch clauses

An empty `catch` discards every failure its `try` raises. Use one only when every such failure leaves the owner's state valid and no caller could act on it, such as failing to remove a temporary file that nothing reads. A `catch` that logs, reports, rethrows, or returns a fallback is not empty.

Three rules make an empty catch defensible:

1. **The `try` holds one statement.** One statement means one syntactic statement, however many lines it spans. With several statements, the reason covers one expected failure while the clause also discards the others — including defects — and a failure in an early statement skips the later ones while the caller sees success. When several statements each tolerate a failure, give each its own `try` and reason.
2. **The binding names the expected failure.** Write `catch (cleanupFailed)`, not a bare catch or `catch (_)`; a bare `_` names nothing.
3. **A comment states why discarding the failure is safe.** Say which failure is expected and why the state stays valid; `// ignore` or `// expected` merely restates the empty block.

Accept only some failures by testing them. When only some failures are safe — a missing file is fine, a permission error must still surface — write a non-empty `catch` that tests the error's code or type and rethrows the rest.

## Localized, actionable, visible reports

Every final report needs a readable summary, affected operation, and safe next action. Localize through the receiving application's locale mechanism where one exists; other diagnostics use their existing output language. Keep sensitive internal details out of user-facing text.

Untrusted state or unknown outcomes must be visible through UI or default-enabled, accessible logs: report the impact, uncertainty, system disposition, and safe next step. Persistent invalid state needs persistent visibility. Never claim success, rollback, or safe retry without guarantees. Reporting failures need an independent fallback.

Verify resulting state and visible outcomes, not merely that an exception was caught.

## Foundations

Meyer's *Object-Oriented Software Construction* (1997): contracts and invariants; Sutter's *Exceptional C++* (1999): exception safety guarantees; Armstrong's thesis (2003): isolation and supervision.
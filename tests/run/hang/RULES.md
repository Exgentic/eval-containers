# Hang test rules

**Status:** Active
**Date:** November 2026

## Abstract

The hang category verifies that a task stops holding its pod well before
`EVAL_TIMEOUT`: the agent ends it by itself when a shell command never returns
or the endpoint refuses every call, and compacts and exits 0 when a call is
rejected as too long; the launcher ends it when no model call moves, or when
grading passes its limit (#744, #785, #895, #899). These rules fix what a
passing run must show; they pair with `test.rs` and `mock.py`.

## Terminology

The key words **MUST**, **MUST NOT**, **REQUIRED**, **SHALL**, **SHALL NOT**,
**SHOULD**, **SHOULD NOT**, **RECOMMENDED**, **MAY**, and **OPTIONAL** are to be
interpreted as described in BCP 14, RFC 2119 and RFC 8174.

A *run* is one agent's `evals/agents-smoke--<name>` image against the mock
model. In a *command run* the mock asks for a shell command that never returns;
in a *budget run* it answers every call with LiteLLM's spent-budget error; in an
*overflow run* it answers the agent's first own turn, then rejects its own turns
as too long until the agent compacts. An agent's *own turn* is a call that offers
the shell tool and does not ask for a summary. An agent's *bound* is how long
the agent waits on a command that never returns before it hands the model a
result for the call. In a *stall run* the mock holds every call that offers the
shell tool open and never answers it, and `EVAL_IDLE_TIMEOUT` is shorter than
the agent's own wait on one call, since a retry is a new call. In an *answered
run* a stub agent makes one call, prints its answer, and stays alive with no
call in flight. In a *silent run* a stub agent never calls the model. In a
*late run* a stub agent never calls the model and ignores the stop signal, and
`EVAL_IDLE_TIMEOUT` comes due after `EVAL_TIMEOUT` but within the 30 seconds
`EVAL_TIMEOUT`'s stop allows before it kills the agent. In a *slow run* the mock
answers the agent's first own turn with its final answer, streamed for longer
than `EVAL_IDLE_TIMEOUT` with every gap between chunks shorter than it. In a *grading run* a stub agent ends at once and a
stub verifier never returns, under a `VERIFIER_TIMEOUT` the launch sets, the
run's *verifier limit*. A run's *record* is the launcher's record of the
processes running at a stop.

## Requirements

1. A command run **MUST** pass only if the command's result reaches the mock model no sooner than the agent's bound.
2. A command run **MUST** pass only if that result says what the agent did with the command.
3. A command run **MUST** pass only if the agent then exits 0 before `EVAL_TIMEOUT`.
4. A command run **MUST** pass only if the agent's stdout carries the mock model's final answer.
5. The mock model **MUST NOT** make an upstream call.
6. The category **MUST NOT** add an image.
7. The category's tests **MUST** be `#[ignore]`.
8. The category's tests **MUST** run in scheduled verification.
9. A budget run **MUST** pass only if the agent tries its own turn at least once.
10. A budget run **MUST** pass only if the agent then exits non-zero before `EVAL_TIMEOUT`.
11. An overflow run **MUST** pass only if the agent asks for a summary of the conversation after a rejection and before the mock model's final answer.
12. An overflow run **MUST** pass only if the agent then exits 0 before `EVAL_TIMEOUT`.
13. An overflow run **MUST** pass only if the agent's stdout carries the mock model's final answer.
14. A stall run **MUST** pass only if the agent's own turn reached the mock model.
15. A stall, answered or silent run **MUST** pass only if the agent was ended no sooner than `EVAL_IDLE_TIMEOUT` after the latest arrival the edge's activity mark holds ([edge](../../../.agents/edge/RULES.md) 23), or after the agent's start when that is later.
16. A stall, answered or silent run **MUST** pass only if the agent was ended before half of `EVAL_TIMEOUT`.
17. A stall, answered or silent run **MUST** pass only if the attempt is errored `idle`.
18. A stall run **MUST** pass only if its record names the agent's launch.
19. An answered run **MUST** pass only if the stub agent's stdout carries its answer.
20. An answered run **MUST** pass only if its record names the process the stub agent left.
21. A slow run **MUST** pass only if the agent's own turn reached the mock model.
22. A slow run **MUST** pass only if the agent ended after the mock model's reply finished streaming.
23. A slow run **MUST** pass only if the attempt is scored, with no record of an idle stop.
24. A slow run **MUST** pass only if the agent's stdout carries the mock model's final answer.
25. A grading run **MUST** pass only if the attempt is errored `verifier timeout`.
26. A grading run **MUST** pass only if its test phase ended no sooner than the verifier limit after it started and within two minutes after that.
27. A grading run **MUST** pass only if its record names the process the stub verifier was running.
28. A silent run **MUST** pass only if no call reached the mock model.
29. A silent run **MUST** pass only if its record names the process the stub agent was running.
30. A late run **MUST** pass only if the attempt is not errored `idle`.
31. A late run **MUST** pass only if it has no record of an idle stop.
32. A late run **MUST** pass only if the attempt is errored.

## References

- [Verification](../../../.agents/verification/RULES.md): the parent strategy;
  its rule 7 (no API keys) and rule 16 (scheduled verification is unselected).
- [Agents](../../../.agents/agents/RULES.md): rule 9, `EVAL_TIMEOUT` as the
  run's wall clock.
- [Benchmarks](../../../.agents/benchmarks/RULES.md): rules 14a-14n, the idle
  and grading bounds and the record at a stop.
- [Edge](../../../.agents/edge/RULES.md): rule 23, the activity mark the idle
  bound reads.
- `test.rs`, `mock.py`: the paired test code; `.github/workflows/nightly-hang.yml`
  runs it.
- RFC 2119, RFC 8174 (BCP 14).

## Changelog

| Date | Change |
|------|--------|
| 2026-11-24 | Initial version: an agent whose shell command never returns must still end the task by its own bound, before `EVAL_TIMEOUT` (#744). |
| 2026-11-26 | Added budget runs (9–10) and overflow runs (11–13), and scoped 1–4 to command runs, which is all they ever covered (#785). A permanent provider error must end the run, not be retried until `EVAL_TIMEOUT` (opencode 1.4.3 retried a spent budget for 4 h), and non-zero, since nothing was answered; 9 asks only that the run reached the agent's own turn, so an agent that recognises a spent budget and stops at once passes. A call rejected as too long must leave a run that compacts and finishes scored: exit 0, as opencode 1.19's exit 1 after a recovered overflow recorded it as errored. Requirement 11 is the overflow run's counterpart of 1: the agent must have compacted, so a run that only retried cannot pass. |
| 2026-12-14 | Added stall, answered, silent, late, slow and grading runs (14–32) for the framework's bounds ([benchmarks](../../../.agents/benchmarks/RULES.md) 14a–14n, #895, #899). A stall run is the idle bound's own case: nothing moves through the edge, so only the bound can end it (14–18). An answered run is the reported hang's shape, an agent that answered and stayed alive with nothing in flight; a stub agent, since no agent tested here stays alive once it has answered (15–17, 19–20). A silent run is an agent that hangs before its first call: the clock starts with the agent, so the bound must end it too (15–17, 28–29). A late run is the two bounds' race: `EVAL_TIMEOUT` fires first and its stop takes the whole grace, during which the idle bound comes due; the bound that fired first keeps the stop ([benchmarks](../../../.agents/benchmarks/RULES.md) 14f; 30–32). The idle bound must come due inside that grace, or the bounds never race and 30–31 hold trivially, and 32 asks for an errored attempt, so a run with no result cannot pass; which label a KILL after the grace gets is #900's. Rule 15 counts from the latest arrival the edge's mark holds, not from a call's start or end, since the mark is what the bound reads. A slow run is the bound's false alarm: a reply that keeps streaming past the bound is the agent working, so it must finish scored (21–24). A grading run is a verifier that never returns, which the grading bound must end, errored and recorded (25–27). One agent each: the bounds are the launcher's, the same for every agent. The abstract now names the launcher's bounds beside the agent's own. |

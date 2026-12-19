# Harness coverage

This is the adapter-by-adapter audit from #106. It complements the generated support matrix:
the matrix says whether a harness has any CI evidence, while this table says which status
paths the driver and fixture corpus actually exercise.

Statuses are `SessionState.activity` values plus the permission/mode, multi-tool, usage/cost,
title and helper/branch behavior that feed them. "Driver" means a scenario under
`harness-ci/driver/scenarios`; "CI" means it is listed in `harness-ci/ci/scenarios-*.txt`.
Fixtures under `fixtures/` run in `status_fixtures`, whether or not a driver exists.

| Adapter | Now covered | Still missing / deferred | Priority |
|---|---|---|---|
| **GitHub Copilot CLI** | CI: plain/`done`, single tool/`running_tool`, hard-kill mid-tool/`running_tool` then `idle`, unattended permission denial/firm `awaiting_approval`, a live TUI write-permission wait frozen and woken, parallel tools, terminal `session.error`/`errored`, and a usage-limit `session.error` with `stop_reason: "usage_limit"`. 1.0.114 auto-approves the old `sleep 2` probe, so the approval scenario now uses a write that still persists `permission.requested`; the 1.0.114 fixture records the new approval metadata and the auto-approved-sleep change. Fixtures cover approved/user-denied completions, `abort`/`interrupted` followed by routine shutdown, usage totals, idle, the SIGKILL silent-death shape (no execution_complete/abort/shutdown), an interleaved background helper that keeps the parent at `background_work` after its turn ends, and SIGSTOP/SIGCONT wake fixtures for done and approval with the dropped-connection/hour-jump variant for done. | Live TUI deny and ask-user captures remain missing (handmade user-denied fixture remains); unobserved ask-user tool. | High → core and helper covered, TUI write-approval covered |
| **Pi** | CI: plain/`done`, single tool/`running_tool`, hard-kill mid-tool/`running_tool` then `idle`, parallel tools, failing tool result recovery, terminal API error/`errored`, a usage-limit stop with `stop_reason: "usage_limit"`, and SIGSTOP/SIGCONT wake from done (normal and dropped-connection/hour-jump). Fixtures cover abandoned branches, parallel pending-then-thinking transitions, usage/cost totals, `aborted`/`interrupted`, the SIGKILL silent-death shape (no toolResult/aborted row), compaction on the active branch, an unknown entry type that still ends the turn, idle, and wake. | A `deferred` stop reason has no real session, so no fixture claims it. Helpers/approval are unsupported by design. | High → covered core |
| **Claude Code** | CI: plain, approval/pending/bypass, API errors, non-ASCII, long output, ask-user, plan exit, mid-tool interrupt, hard-kill mid-tool, accept-edits, direct background-agent, a usage-limit stop with a reset time, and SIGSTOP/SIGCONT wake from done, ask-user and approval, including a mid-question drop-connection/hour-jump variant. Fixtures: approval stall, background helpers, firm turn ends, late prompt, rejected tool/interrupt, a hard-kill capture that stays `running_tool` and then falls to `idle` without an interrupt row, a real 2.1.319 auto-mode long tool that stays `running_tool` (inferred after the stall) instead of `awaiting_approval`, cost/idle checkpoints, wake checkpoints, and 2.1.314 `ScheduleWakeup`/`CronCreate` captures with `pending_wakeups` asserted before and after a fire, including a recurring cron that fires twice and stays pending (with an unknown due time) through the idle window, and two one-shot crons where the first fire leaves the second pending until its own fire. The 2.1.322 drift captures drop `ai-title`; the title falls back to the opening prompt, and the new assistant fields are tolerated (the API-error flag only accompanies rows that are already `errored`). The 2.1.327 captures add `madeBy: "model"` to ordinary assistant rows and `apiErrorType` to the synthetic API-error rows (`overloaded_error` for the 529, `rate_limit_error` for the usage limit); both are metadata, so the plain, API-error and usage-limit checkpoints keep their existing states. Local drivers also cover resume, compaction and mode/model. | A dedicated multi-tool fixture is still missing. A nested background helper is not in the driver: 2.1.281 counted it in the parent's pending count while 2.1.310 did not, so the CI scenario uses one direct helper; nesting stays in the fixture/unit corpus. | Medium |
| **Codex** | Pinned 0.160.1 and 0.179.0 (all fifteen scenarios pass on both; 0.179.0 fixtures under `fixtures/codex/0.179`). CI: plain, token usage, on-request inferred approval, never running, hard-kill mid-tool/`running_tool` then `idle`, ask-user, parallel tools, abort, task error, resume, a usage-limit stop with `stop_reason: "usage_limit"`, and SIGSTOP/SIGCONT wake from done, ask-user and approval, including a mid-question drop-connection/hour-jump variant. Fixtures cover approval modes, resumed sessions, wake checkpoints, and a SIGKILL rollout that ends on a pending `function_call` with no output or `turn_aborted`. | Idle checkpoint and a committed unknown-record fixture. | Low |
| **Antigravity CLI** | CI (1.6.1, print mode and TUI): plain/`done`, single and parallel tools/`running_tool`, a 25 s tool that becomes a background task, background command and subagent/firm `background_work`, a `schedule` timer/pending wakeup, 429/`errored` with `stop_reason: "usage_limit"`, a non-retried 529/`errored` from the database, permission prompt waiting/firm `awaiting_approval`, declined in the TUI and in print mode/`interrupted`, `ask_question`/firm `awaiting_answer`, Esc mid-tool and Esc while thinking/`interrupted`, print-mode resume, hard-kill mid-tool/`running_tool`, the resume after it/`interrupted`, and SIGSTOP/SIGCONT wake from done (normal and dropped-connection/hour-jump), approval and answer. Every one has a fixture; the hand captures add the default eight-attempt 429 with a reset time and the three-stage kill, resume, prompt sequence. | macOS is run in CI but no macOS fixture is committed. A subagent's own state is not surfaced on its parent. `swarm`/`run_workflow`, MCP tools, recurring `schedule` crons, `--mode plan`/`auto` and `--sandbox` were not captured. Esc during streamed text is assumed to behave as Esc while thinking. | Medium |
| **Gemini CLI** | CI: plain, completed-tool and multi-tool turns, hard-kill mid-tool, a usage-limit rewind that now reads firm `errored`, and SIGSTOP/SIGCONT wake from done (normal and dropped-connection/hour-jump). Fixtures: `error` exercises the adapter's terminal `type:error` mapping; `multi-tool` is a real 0.65.0 journal with two completed calls in one `toolCalls` array and two function responses; hard-kill pins the pre-tool journal that actually reached disk (`thinking` / `prompt_sent`, no `toolCalls`); wake fixtures pin done before/after the gap. | No real `type:error` driver path: 0.65.0 rewinds the prompt on an API failure. No interrupted fixture: no real journal shape was found, and hard-kill is deliberately not turned into an interrupt. | Medium |
| **OpenCode** | CI: plain, tool, hard-kill mid-tool, usage-limit turns, SIGSTOP/SIGCONT wake from done (normal and dropped-connection/hour-jump), and a live `question` wait. Fixtures: live `tool-running`/inferred approval, the SIGKILL silent-death shape (a running tool part with no `step-finish`), pending `question`/firm `awaiting_answer` (including a freeze-time snapshot before the row was rewritten), `step-finish aborted`/interrupted, `step-finish error`/errored, parallel tool parts with one pending call, and a child-session/background parent. | A live interactive TUI approval is still uncaptured; only the pending/running tool part is on disk, so it stays inferred after the stall. | Medium |
| **Claude Desktop** | Offline Xvfb stand-in; fixtures cover plain, tool-turn, tool-stall, terminal error and `terminal_reason: aborted_streaming` interruption. | No committed redacted live Desktop capture: none was already on disk or in artifacts in this lane, and the live Jev path needs its Actions secret. The adapter stays `ported-unverified`. | Medium |
| **Cursor** | Handmade transcript covers thinking, running, done, errored, pending `AskUserQuestion`/awaiting-answer and user-stop interruption. Synthetic `state.vscdb` covers waiting/approved/denied decisions. Donated Cursor 3.27.12 Mac snapshots under `fixtures/cursor/3.27.12/macos/` pin `run_terminal_command_v2` waiting with `status: loading`/`additionalStatus: pending` while `composer.status` is `aborted`, then `success`/`completed` after approve and `rejected` after deny. Run Mode was Allowlist (empty). | Cursor CLI stays out of the mock matrix by design; CI keeps the synthetic `state.vscdb` and transcript fixtures and does not add a Cursor Desktop stand-in or live login. | Low/Medium |

## Scheduled wakeups across harnesses

The same `SessionState.pending_wakeups` field is used wherever a harness has a built-in
scheduled/deferred wakeup. Claude Code and Antigravity CLI have one; the others were checked
against their actual tool roster at the pinned versions and have no equivalent.

| Harness | Version checked | Evidence | Equivalent? |
|---|---|---|---|
| Claude Code | 2.1.314 | Harness captures of `ScheduleWakeup` and `CronCreate`, including a recurring cron fired twice and two one-shots fired in turn (fixtures under `fixtures/claude-code/2.1.314/linux/scheduled-wakeup*`), plus 2.1.312 real sessions on disk | **Yes**: dynamic `/loop` `ScheduleWakeup`, fixed `/loop` / cron jobs through `CronCreate`/`CronDelete`; recurring crons stay pending after a fire, while the one-shot whose `cron` and `prompt` match the fire clears and unrelated one-shots stay pending. See the fixture NOTES |
| Codex | 0.160.1 | Offline `harness-driver` run against the mock; declared tools were `exec_command`, `write_stdin`, `apply_patch`, `request_user_input`, `view_image`, agent/goal tools. `codex queue` queues a message for a session, not a timed wakeup | No |
| GitHub Copilot CLI | 1.0.103 | Offline run; declared tools were `bash`, `edit`, `view`, `grep`, `glob`, `task`, `skill`, `sql`, `dynamic_workflows_manage`/`run_dynamic_workflow`, and agent tools. Dynamic workflows are not scheduled wakeups | No |
| Pi | 1.4.0 | Offline run; declared tools were `bash`, `edit`, `read`, `write` (core disables extensions/skills in the harness lane) | No built-in scheduler |
| OpenCode | 1.19.4 | Offline run; declared tools were `bash`, `edit`, `read`, `write`, `glob`, `grep`, `skill`, `task`, `todowrite`, `webfetch` | No built-in scheduler; a plugin could add one, which would need its own captured artifact |
| Gemini CLI | 0.65.0 | Offline run; declared tools were shell/file/search/web, `invoke_agent`, skills/plan-mode and background-process readers | No timed wakeup; background processes are read, not scheduled |
| Antigravity CLI | 1.6.1 | Harness capture of the `schedule` tool (`fixtures/antigravity/1.6.1/linux/schedule`): a `RUNNING` row `Task Description: Timer: 6s, Prompt: …`, then a `SYSTEM_MESSAGE` from the task id when it fires | **Yes**: a one-shot timer is a `loop` wakeup due at the tool's start plus `DurationSeconds`; a `CronExpression` is a recurring `cron` wakeup (mapped from the tool's arguments, not captured firing) |

The rows that say No record absence only. No synthetic "scheduled" record was added to their
fixtures, and their adapter behavior is unchanged. Claude's `claude_schedule_wakeup`,
`claude_cron_schedule`, `claude_cron_fire_recurring` and `claude_cron_fire_one_shots` driver scenarios are committed for
local capture and future matrix work; they are intentionally not in the pinned stable list,
whose 2.1.281/2.1.310 baselines predate the captured 2.1.314 shapes.

## Deferred after #108

These are deliberate, evidence-backed gaps rather than silent skips:

- **Pi `deferred` stop reason:** no real session was found in the local Pi corpus, so the
  adapter keeps it as `Meta` and no fixture claims a terminal state.
- **Gemini interrupted:** 0.65.0 rewinds a failed prompt and does not write a pending tool
  call. No real journal shape exists for an interrupted turn, so no driver expectation was
  invented. The hard-kill scenario pins what a SIGKILL actually leaves (pre-tool
  `thinking` / `prompt_sent`), not an interrupt. Multi-tool is filled from a real 0.65.0
  journal and runs in the matrix.
- **Nested Claude Code background helper in the driver:** the stable scenario uses one direct
  helper. Pinned 2.1.281 includes a nested background helper in the parent's
  `pendingBackgroundAgentCount` (2) while 2.1.310 counts only the launched helper (1), so an
  outer task notification alone cannot clear the nested count. Nested helper linkage remains
  covered by fixtures and observation units rather than a version-gated driver.
- **Claude Desktop live capture:** the offline stand-in and handmade fixtures are committed,
  but no redacted live Jev capture was already available; starting an auth-dependent Desktop
  chase is out of scope for this lane.
- **Cursor live login in CI:** the approval snapshots are filled by the committed Cursor
  3.27.12 Mac dumps, but CI still keeps the synthetic `state.vscdb` and transcript fixtures
  and does not add a Cursor Desktop stand-in or live login. Cursor CLI stays out of the mock
  matrix by design.

## Known behavior fixed by this audit

The Copilot abort/error fixtures exposed a real reducer-visible bug: 1.0.103 writes
`assistant.turn_end`, then `abort` or `session.error`, then a routine `session.shutdown`.
The adapter previously treated the routine shutdown as another normal turn end, so a final
status read `done` instead of `interrupted`/`errored`. The Copilot parser now marks a
terminal record and keeps it through that shutdown; both sequences have fixtures and a unit
test.

Copilot writes helper records into the parent's `events.jsonl` with a top-level `agentId`.
The adapter now keeps those records in a separate helper state and uses
`subagent.started`/`subagent.completed` as the launch/end markers. Previously a helper
prompt could become the parent's title or reset its turn flags, and the parent looked `done`
while its helper was still running. The `subagent-helper` fixture pins both transitions.

## Adding a case

1. Add a mock scenario and driver scenario, then list the scenario in `harness-ci/ci/`.
2. Or add a fixture with `input/session.jsonl`, `meta.toml`, checkpoints and regenerated
   `expected/events.jsonl`.
3. Run `agent-tail fixture scan`, `cargo test`, and the offline runner.
4. Regenerate the support matrix when fixture metadata or CI lists change.

# Design decisions

This is the public decision log for `agent-tail`. It records the choices that shape the
library, CLI, fixture corpus, and release process. It is intentionally shorter than a design
document: the code, [spec/](spec/), and [docs/](docs/) are the source of truth for behavior.

## Product and release

- **Name: `agent-tail`.** Prose, repository, binary, and documentation use `agent-tail`.
  Rust package names use the same spelling with hyphens: `agent-tail` for the library and
  `agent-tail-cli` for the CLI package. The installed binary is `agent-tail`.
- **Licence: MIT.** The workspace and both packages declare `license = "MIT"`; the repository
  contains the standard [MIT licence](LICENSE).
- **Go public: yes.** The repository is prepared as a public open-source project, with no
  private service integration, customer-specific vocabulary, or internal operations notes in
  public paths.
- **Repository URL:** <https://github.com/tsconfigdotjson/agent-tail>.
- **No crates.io publication yet.** `publish = false` remains set for both packages until a
  separate release decision. Users build or install from the repository.
- **Downstream display mapping is deferred.** This repository exposes machine-readable
  activities, certainty, and reasons. Mapping them to a particular dashboard, TV, label set,
  colour set, or product vocabulary belongs to that consumer and is not part of this project.
- **Environment variable rename is a clean break.** The pre-release environment-variable
  prefix was replaced by `AGENT_TAIL_*` as part of the full rename. There is no compatibility
  alias; the old names were only used by repository tooling.

## Scope

- **Read-only and local.** No network, no subprocesses, no hooks, and no writes to harness
  directories. The only writes are private, read-only database snapshots in the system temp
  folder, removed before a read returns.
- **Transcripts are the source of truth.** `agent-tail` does not ask agents to instrument
  themselves. It reads the files and databases they already write.
- **Status first, events underneath.** The headline API is a reduced `SessionState`. The event
  layer is a general-purpose base, but v0.1 models only what status, title, usage, and recent
  activity need.
- **Support is evidence-based.** A harness is never claimed as supported without a real
  artifact or a real harness run. Evidence levels and versions are generated into
  [docs/support-matrix.md](docs/support-matrix.md).
- **No pricing guesses.** Cost is passed through only where the harness records it. Token
  counts are reported as the harness reports them and are never estimated.

## Architecture

- **Sans-IO core.** `SessionReducer` takes bytes plus provenance (`offset`, file `mtime`,
  path) and never reads the clock or filesystem. Filesystem discovery and tailing live behind
  the optional `fs` feature, on by default.
- **Injected time.** Every status call takes `now`. State is a pure function of the bytes fed
  and that time, which keeps timelines deterministic and testable.
- **Bounded memory.** The reducer keeps a small state per session, never the raw transcript,
  plus the start of an incomplete line. The `Lean` parse mode shortens oversized strings
  before parsing and reports the cut count; `Full` is lossless and is what event dumps use.
- **Layouts are data.** Harness roots, depth, helper folders, ask-user tool names, permission
  vocabulary, timestamp rules, and observed quirks live in `spec/discovery/*.toml` and are
  embedded at build time. A local walk and a remote loop can use the same layout.
- **One event pipeline.** Parsing emits normalized events; the reducer folds those events.
  A status and an event dump therefore cannot disagree. Unknown or malformed records are kept
  as `unknown`, never silently dropped.
- **Helpers are tracked.** Subagent and background transcripts feed `background`, and a
  finished turn with helpers still running is `background_work`, not `done`. A harness's own
  count or metadata can make that firm; a helper transcript alone is inferred.
- **Only the active branch moves Pi status.** Pi session files form a tree. Events from
  abandoned branches are emitted with `off_chain` and ignored by the reducer.
- **Time is `f64` seconds since the Unix epoch** for v0.1. It matches the canonical JSON and
  remote-frame format. Entries without their own timestamp are dated by transcript write time,
  never read time.
- **Database reads use snapshots.** Cursor and OpenCode databases are copied with their
  WAL/shared-memory sidecars, opened read-only, and deleted. They are never opened in place.

## Status model

- **Approval is only possible when the mode allows it.** A pending tool in bypass/never-ask
  mode, an SDK entry point, or an AI-approval reviewer is firm `running_tool`, regardless of
  timing. An unknown mode keeps the stall inference and marks it `inferred`. Auto mode is a
  special case: its classifier approves nearly every tool, and Claude writes no transcript
  record while a fallback permission prompt is up, so a stalled tool without a firm approval
  record stays `running_tool` with inferred certainty rather than becoming
  `awaiting_approval`. Default mode keeps the inferred stall, and a harness that persists a
  permission request still reports firm `awaiting_approval` first.
- **A missing Copilot permission request is still evidence.** Copilot 1.0.114 auto-approves
  short safe commands such as `sleep 2`: it writes `tool.execution_start` then
  `tool.execution_complete` with no `permission.requested`. Write commands still persist the
  manual request, so the approval-wake scenario uses a write instead of the old sleep probe.
  Both 1.0.103 and 1.0.114 therefore produce a real firm `awaiting_approval`; the adapter does
  not infer approval from a pending Copilot tool when the request is absent.
- **Firm turn ends beat timing.** Harness-specific records for normal completion, interruption,
  errors, and helper termination move status before the idle-age rule applies. A usage/rate-limit
  stop is firm `errored` with `stop_reason: "usage_limit"` and `resets_at` when recorded;
  the next turn clears both. The activity enum does not grow per stop cause.
- **An unread session is `unknown`, not `idle`.** `idle` means the session has recognizable
  state and no writes for the idle window.
- **Coarse classes are not wording.** The library exposes `Activity::class()` (`needs-you`,
  `working`, `done`, `idle`), but labels and display choices belong to the consumer.
- **A pending wakeup is state, not a new activity.** A turn that armed a scheduled wakeup is
  still `done`; `SessionState.pending_wakeups` records the `loop`/`cron` kind, due time,
  optional reason, certainty and whether it recurs. A recurring cron stays armed after a
  fire with an unknown next due time, while the one-shot cron that fired (matched by its
  cron expression and prompt) or a dynamic loop is consumed. It is derived only from
  transcript tool calls/results and clearing records, never from a process registry.
- **Thresholds are configurable.** The approval stall and idle window are options; defaults
  are 20 seconds and 15 minutes, respectively.

## Antigravity CLI: what the transcript cannot tell

Antigravity CLI's step log (`brain/<id>/.system_generated/logs/transcript.jsonl`) is the
source of truth, but it is silent on these. Callers should know which answers come from
somewhere else, and which do not come at all. Evidence is 1.6.1; see
[docs/formats/antigravity.md](docs/formats/antigravity.md).

- **The working directory.** No line carries a cwd. The tracker fills `meta.cwd` from
  `cache/last_conversations.json`, which maps each cwd to its **newest** conversation only, and
  otherwise from the workspace URI in the conversation database. A `SessionReducer` fed bytes
  alone reports an empty cwd until the caller gives it one (`set_cwd`, or
  `set_antigravity_conversation`). An older conversation whose database is gone has no cwd.
- **The session id.** No line carries it. It is the conversation's folder name, taken from the
  path, so the reducer needs the real path (or `set_path`) to report one. A new
  conversation's id cannot be chosen in advance: there is no flag for it. To follow one you
  started, look up your cwd in `cache/last_conversations.json` after it starts.
- **The permission mode.** `--dangerously-skip-permissions`, `--mode` and `--sandbox` are
  flags and are written nowhere. `SessionState.permission` and `sandbox` are always `None`.
- **Waiting for approval versus running.** The tool call is written before the tool runs, and
  a permission prompt writes nothing more. The transcript alone gives firm `running_tool`,
  then the usual inferred `awaiting_approval` after the stall threshold.
- **Esc while the model is thinking.** No row. The transcript alone stays `thinking` until the
  idle window. There is no event for it either way; with the database it is a state change.
- **An API error that ends the turn.** A 400, 500 or 529 leaves no row; a 429 or 503 leaves a
  row per attempt but none for giving up. Each attempt row is reported `errored`, which is
  right once the CLI has stopped and early while it is still retrying (up to about two
  minutes); a retry that works puts the session back at work.
- **A structured usage limit.** There is no limit kind and no reset field. `stop_reason:
  "usage_limit"` comes from the 429 / quota text of the error, and `resets_at` only from a time
  the provider's message happens to state.
- **A turn left open by a kill, and its resume.** The file ends on the open tool call and
  nothing ever closes it: `--conversation <id>` with no prompt appends nothing. Only the
  database marks the step canceled. A step that lives only in the database also leaves a gap
  in `step_index`, so the indexes in the file are not consecutive.
- **Which result belongs to which call.** Calls have no id and results name none. They are
  paired by order, and the adapter's call ids (`step-<n>-<i>`) are its own.
- **What a subagent is doing.** A subagent is a separate conversation. The parent's file says
  it was created and, later, that it went idle. The tracker folds the child into the parent
  as a background helper and does not surface the child's own state.
- **Whether the process is alive.** `presence/<id>.lock` survives a SIGKILL, so it is not
  read.

**The database is read for three states and two facts, and nothing else.** The rule was not to
depend on `conversations/<id>.db` unless the JSONL cannot say enough. It cannot say that a
permission prompt is up, that the user pressed Esc while the model was thinking, or that an
API error ended the turn; those are resting states a consumer acts on, so they are read from
the database's step status and last execution record, and reported firm with reason
`composer_status`. It also supplies the cwd and a subagent's parent. Everything else,
including every event, comes from the transcript, and a database verdict is dropped as soon as
the transcript has a later step. The database is copied and opened read-only like Cursor's
and OpenCode's; with the `sqlite` feature off, or the file unreadable, the adapter degrades to
the transcript-only answers listed above rather than failing.

**An interrupt is a `turn_end`, when there are bytes for one.** Esc during a tool and a
declined permission prompt each write a row and produce a `turn_end` event with reason
`interrupted`. Esc while thinking produces no event, because events are made only from
transcript bytes. A consumer that counts interrupts from events will miss those; one that
watches `activity` will not.

## Fixtures and conformance

- **Fixtures are versioned per harness, version, OS, and scenario.** Each scenario has an
  `input/`, expected events and statuses, `meta.toml`, and optionally a redaction report.
- **Redaction is deterministic and structure-preserving.** The same secret gets the same
  placeholder. Reports name placeholders and categories, never original secrets or home paths.
- **Fixtures are never captured unredacted.** The pre-commit hook and CI scan committed
  fixtures for secrets and real home paths.
- **The conformance contract is language-neutral.** `events` and `status` use canonical JSON
  and the schemas in [spec/schema/](spec/schema/), so a port does not need Rust or access to
  library internals.
- **Shape drift is visible.** `agent-tail survey --drift` compares observed transcripts with
  the committed baselines and fails on new record types, discriminators, content types, or
  tool names.

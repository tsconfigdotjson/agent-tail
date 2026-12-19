# Antigravity CLI

Antigravity CLI is Google's terminal coding agent (`agy`; the binary is `antigravity`). This
lane follows **1.6.1** on Linux, run offline against the harness mock on 2026-12-19. Facts
marked **firm** were seen on disk in those runs; **inferred** facts are read from the binary's
names or from one run and are not claimed as general behaviour.

Run with no account, as the CI lane does:

```sh
GEMINI_API_KEY=x GOOGLE_GEMINI_BASE_URL=http://127.0.0.1:<port> \
  agy --no-server --settings '{"modelProvider":"gemini"}' --dangerously-skip-permissions -p "say hi"
```

`--no-server` keeps the language server in the CLI's own process. Requests are Gemini's
`streamGenerateContent` (SSE).

## Paths and layout

```text
~/.gemini/antigravity-cli/
  brain/<conversation-id>/.system_generated/
    logs/transcript.jsonl               the step log this adapter reads
    logs/transcript_full.jsonl          the same steps, nothing truncated
    logs/chunks/transcript/00000000.jsonl, 00000001.jsonl, …
    logs/chunks/transcript_full/…
    steps/<n>/output.txt                a tool's full output
    tasks/task-<n>.log                  a background task's log
    messages/
  conversations/<conversation-id>.db    SQLite, with -wal and -shm
  presence/<conversation-id>.lock       while the conversation is open
  subagents/<child-conversation-id>.json
  cache/last_conversations.json         {"<cwd>": "<newest conversation id>"}
  cache/onboarding.json
  settings.json                         {"trustedWorkspaces": ["<cwd>", …]}
  conversation_summaries.db, history.jsonl, log/, cli.log
```

**Firm.** A conversation is a folder named by its id (a UUID) below `brain/`. The discovery
spec's root is `.gemini/antigravity-cli/brain`, the session file is the one named exactly
`transcript.jsonl`, four folders down. A subagent's conversation is a folder of its own beside
its parent's, not below it.

**Firm.** There is no flag to choose the id of a new conversation; `--conversation <id>`
(`-r`, `--resume`) resumes one, and `-c` continues the newest.

No environment variable that moves this folder was verified. The binary names
`ANTIGRAVITY_GEMINI_DIR` and `ANTIGRAVITY_APP_DATA_DIR` (**inferred**, untested); the spec
records only the default.

## Which file is read

**Firm.** `transcript.jsonl` is authoritative for this adapter: it is the complete,
append-only log, written a whole line at a time.

- `chunks/transcript/NNNNNNNN.jsonl` are the same bytes again, cut every **102400 bytes**
  whatever falls there, so a chunk can start and end mid-line. Concatenated in name order they
  equal `transcript.jsonl` byte for byte (checked on a 1.9 MB, 437-line conversation, 19
  chunks). They roll over by size only; nothing is rewritten or removed. Reading them would
  add nothing and would need lines joined across files.
- `transcript_full.jsonl` has the same steps with nothing cut. `transcript.jsonl` shortens a
  large field and lists it: `"truncated_fields": ["content"]`. It also differs in tool
  arguments: `transcript.jsonl` writes each argument as a JSON-encoded string
  (`"WaitMsBeforeAsync": "10000"`, `"CommandLine": "\"sleep 1\""`), `transcript_full.jsonl`
  writes real values. The adapter decodes either form, and reads the truncated file because
  status needs no more than a field's first line.

Lean mode cuts strings over 4 KiB on lines over 16 KiB. Everything the adapter looks at is at
the start of a field (`Created At:`/`Completed At:`, the task id line, the `sender=` of a
system message, the first line of a prompt), and an argument cut short is still decoded as the
start of its value.

## Step catalogue

One JSON object per line, keyed by step:

```json
{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE",
 "created_at":"2026-12-19T19:32:02Z","model":"gemini-3.1-pro-low",
 "input_tokens":11,"cache_read_tokens":0,"output_tokens":6,
 "content":"Running it now.",
 "tool_calls":[{"name":"run_command","args":{"CommandLine":"\"sleep 1; printf ok\"","WaitMsBeforeAsync":"5000"}}]}
```

| `type` | `source` | what it is | events |
|---|---|---|---|
| `USER_INPUT` | `USER_EXPLICIT` | A prompt the user sent. `content` is `<USER_REQUEST>\n…\n</USER_REQUEST>` followed by `<ADDITIONAL_METADATA>` and, on the first prompt, `<USER_SETTINGS_CHANGE>`. | `user_prompt` (the text inside `<USER_REQUEST>`) |
| `PLANNER_RESPONSE` | `MODEL` | One model generation: `model`, token counts, optional `content`, `thinking`, `tool_calls[{name,args}]`. Written **before** its tools run. | `model_change`, `usage`, `reasoning`, `assistant_text`, one `tool_call` per call; with no calls, `turn_end` |
| `GENERIC` | `MODEL` | One tool's result. `content` opens `Created At: …\nCompleted At: …`. Status `DONE`, `ERROR` (+ `error`), `CANCELED` (`Step was canceled`) or `RUNNING` (moved to a background task). | `tool_result`; then by status, see below |
| `SYSTEM_MESSAGE` | `SYSTEM` | Something the system tells the model: a background task's report, a timer firing, a subagent going idle, a subagent's task, a restart notice. | `meta`, sometimes `helper_end`/`wakeup_cleared`, `turn_start` |
| `ERROR_MESSAGE` | `SYSTEM` | One failed API attempt: `error: "API error (attempt N): …"`, `error_code`. | `turn_end` with the error |

**Firm.**

- No line carries a conversation id or a cwd.
- `created_at` is whole seconds, UTC. On a `GENERIC` row it is when the tool **started**; the
  adapter dates the result by `Completed At:`.
- `tool_calls` carry no id and a `GENERIC` row names no call. Results are paired with calls in
  order. With two calls in one generation the two rows arrive in call order
  (`fixtures/antigravity/1.6.1/linux/parallel-tools`, one capture: **inferred** as a rule).
  The adapter's ids are `step-<n>-<i>`.
- `step_index` is the database's step number and is **not** consecutive in the file: a step
  that only the database holds (a tool left running by a kill, an error step) is skipped.
- A type or status the adapter does not know becomes an `unknown` event, never dropped.

## Status signals

What the transcript says, by itself:

| on disk | state |
|---|---|
| `USER_INPUT` | `thinking` (`prompt_sent`) |
| `PLANNER_RESPONSE` with `tool_calls` | `running_tool`; `awaiting_answer` if the call is `ask_question` |
| `GENERIC`/`DONE`, or `ERROR` that goes back to the model | `thinking` (`tool_result_in`) |
| `GENERIC`/`CANCELED` | `interrupted`: Esc while the tool ran |
| `GENERIC`/`ERROR` with `user denied permission` | `interrupted`: the permission prompt was declined, and the turn ends there |
| `GENERIC`/`RUNNING` | a background task or a timer; see [Background work](#background-work) |
| `PLANNER_RESPONSE` with no `tool_calls` | `done`; `background_work` while a task or subagent is still out |
| `ERROR_MESSAGE` | `errored`; `stop_reason: "usage_limit"` for a 429 / quota message |

**Firm.** These are all firm, and all resting states have a row, with three exceptions that
leave nothing in the transcript. They are read from the
[conversation database](#conversation-database):

1. **A permission prompt.** While `Requesting permission for: … Run this command?` is up, the
   transcript has the `PLANNER_RESPONSE` with the call and nothing else, exactly as while the
   tool runs. Without the database the pending call is firm `running_tool` and, after the 20 s
   stall threshold, **inferred** `awaiting_approval`.
2. **Esc while the model is thinking** (or streaming text). No row.
3. **An API error the CLI does not retry**, and the moment it gives up on one it does.

`ask_question` needs no database: the pending call names the ask-user tool. Its answer is the
tool's `GENERIC`/`DONE` row (`A1: Red`).

`--dangerously-skip-permissions`, `--mode` and `--sandbox` are command-line flags and are
written nowhere in the transcript. `SessionState.permission` is always `None`.

The user-input events a consumer can count:

- **A prompt that starts a turn** is a `user_prompt` event, one per `USER_INPUT` row. A
  `SYSTEM_MESSAGE` also starts a generation (a task report, a timer, a subagent's task) but is
  not typed by the user: it is `meta` + `turn_start`, never `user_prompt`.
- **An interrupt** is a `turn_end` event with reason `interrupted`: Esc while a tool runs
  (`CANCELED`) and a declined permission prompt. Print mode run without
  `--dangerously-skip-permissions` also cancels the tool step, with nobody pressing anything
  (`fixtures/antigravity/1.6.1/linux/permission-denied-print`). Esc while thinking produces
  **no event**: there are no bytes to make one from. It shows only as the state changing to
  `interrupted` with reason `composer_status`.

## Conversation database

`conversations/<id>.db` is SQLite. The tracker copies it with its `-wal`/`-shm` files into a
private temporary folder, opens the copy read-only and deletes it (as for Cursor and OpenCode).
It does so for the sessions it follows, only when the database files have changed, and at most
once a second per conversation. `SessionReducer` users call
`read_antigravity_db` and `set_antigravity_conversation` themselves.

**Firm**, 1.6.1:

- `steps(idx, step_type, status, metadata, …)`. Types: 14 `USER_INPUT`, 15
  `PLANNER_RESPONSE`, 17 `ERROR_MESSAGE`, 101 `SYSTEM_MESSAGE`, 132 a tool. Status: 2
  `RUNNING`, 3 `DONE`, 6 `CANCELED`, 7 `ERROR`, 9 `WAITING`, 12 `INTERRUPTED`. `metadata` is
  protobuf: field 1 the creation time, field 4 the tool call (1 id, 2 name, 3 arguments).
- `executor_metadata.data`, one row per finished execution (protobuf): field 1 the termination
  reason (1 error, 2 canceled by the user, 3 invocation limit, 4 no tool call, the normal
  end), field 3 the last step's index, field 12 the error text.
- `trajectory_metadata_blob`, id `main`: field 7 the workspace as `file://<cwd>`, field 5 the
  parent conversation's id for a subagent.

What is taken from it, and nothing else:

| database | state | reason |
|---|---|---|
| last step is past the transcript and `WAITING` | firm `awaiting_approval`; `awaiting_answer` for `ask_question` | `composer_status` |
| last step is past the transcript, a tool, `RUNNING` | firm `running_tool`, so a long tool is not guessed to be waiting | `composer_status` |
| last step is past the transcript and `CANCELED`/`INTERRUPTED` | firm `interrupted` (closed on resume after a kill) | `composer_status` |
| last execution ended `canceled by the user`, nothing newer | firm `interrupted` | `composer_status` |
| last execution ended in `error`, nothing newer | firm `errored` with the error text | `composer_status` |
| last execution ended at the `invocation limit`, nothing newer | firm `errored`, "stopped at the invocation limit". **Not captured**: the reason is named by the binary's enum, and the transcript would end on a tool result | `composer_status` |
| workspace URI | `SessionState.meta.cwd` | |
| parent id | the conversation is a subagent | |

A verdict is matched to the transcript by step index, not by time: a call's step is dated when
its generation was dispatched, which for the second of two calls is before the first one's
result. A background task or subagent stays listed across a new prompt, until its own report
or the restart notice; and a subagent at work keeps a parent that has gone quiet in the
tracker's window (a tracker started after the parent went quiet reads it on its second poll).

A database verdict stops applying as soon as the transcript has a step at or past it, and
follows the same 15-minute idle rule as a transcript state. The reason is `composer_status`,
the one already used for a status read from a harness's database.

Without the `sqlite` feature, or when the database cannot be read, the adapter works from the
transcript alone, with the three gaps above.

## Background work

**Firm.**

- **A background command.** `run_command` stays in the foreground for `WaitMsBeforeAsync`,
  and for at most **10 s** whatever was asked. Past that its row is written `RUNNING`:
  `Tool is running as a background task with task id: <conversation>/task-<n>` (`created_at`
  is still the tool's start). The model is told and carries on. When the command exits, a
  `SYSTEM_MESSAGE` from `sender=<conversation>/task-<n>` arrives (`Task id "…" finished with
  result: …`) and starts a new generation.
- **A subagent.** `invoke_subagent` returns `GENERIC`/`DONE` with `Created the following
  subagent:` and a JSON object whose `conversationId` is the child's folder. The child's step
  0 is a `SYSTEM_MESSAGE` from `sender=<parent id>` with its task. The parent later gets
  `sender=system … Subagent <id> has gone idle. …`.
- **A timer.** `schedule` returns `RUNNING` with `Task Description: Timer: 6s, Prompt: …` and
  later fires as a `SYSTEM_MESSAGE` from its task id carrying the prompt.

A turn that ends while a background command or subagent is still out is firm
`background_work`; the helper is listed in `SessionState.background` by task id or child
conversation id, and its report ends it. A timer is a pending wakeup, not background work:
the turn is `done` with `pending_wakeups` holding a `loop` entry (due at the tool's start plus
`DurationSeconds`) or a recurring `cron` one, cleared when it fires.

The tracker does not list a subagent's conversation as a session. Its writes count as the
parent's helper activity. What the subagent itself is doing (a tool, a permission wait inside
it) is not surfaced on the parent.

## Errors

**Firm**, default settings, mock returning the status on every attempt:

| response | attempts | transcript | exit |
|---|---|---|---|
| 429, 503, a dropped connection | up to 8, about two minutes of backoff | one `ERROR_MESSAGE` per attempt, as it fails; nothing when it gives up | 3 |
| 400, 500, 529 | 1 | **nothing** | 3 |

- Each `ERROR_MESSAGE` is reported as firm `errored` while it is the last row. A retry that
  works writes a `PLANNER_RESPONSE` and the session is back at work.
- A 429 row reads `API error (attempt N): Error 429, Message: …, Status: RESOURCE_EXHAUSTED,
  Details: []` with `error_code: 429`. It becomes `stop_reason: "usage_limit"`; `resets_at` is
  set only when the provider's message states a time (`Quota will reset at
  2026-12-20T03:50:00Z.`). No structured reset time or limit kind is recorded anywhere.
- The terminal error is a step in the database only (type 17), plus an `executor_metadata` row
  with reason 1 and `execution error: generating and executing: Error 529, …`. The next
  transcript row therefore skips a `step_index`.
- `AGY_CLI_MODEL_API_MAX_RETRIES` caps the attempts; the CI driver sets it to 1.

## Resume

**Firm.**

- `agy --conversation <id>` with **no prompt appends nothing** to the transcript, however
  long the TUI stays open.
- `agy --conversation <id> -p "…"`, or a prompt typed after resuming, appends to the same
  file: `USER_INPUT`, then a `SYSTEM_MESSAGE` from `sender=system` (`[Notice] All your
  subagents and background tasks have been stopped due to server restart. …`), then the
  answer. The notice is written after the first prompt of every resumed conversation and
  clears any background helper the reducer still held.
- **A turn left open by a kill is not closed in the transcript.** After SIGKILL mid-tool the
  file ends on the `PLANNER_RESPONSE` with the call; the database's tool step stays `RUNNING`
  and `presence/<id>.lock` stays behind. Opening the conversation again marks that step
  `CANCELED` in the database only. The next prompt's `USER_INPUT` takes the step index after
  it. With the database: firm `running_tool` after the kill, firm `interrupted` after the
  resume. From the transcript alone: `running_tool`, then inferred `awaiting_approval` after
  20 s, then `idle` after 15 minutes.
- SIGSTOP/SIGCONT: a stopped process writes nothing, and after `SIGCONT` the same conversation
  carries on in the same file, including across dropped provider connections.

## Fixtures

Under `fixtures/antigravity/1.6.1/linux/`, all real captures against the mock:

| fixture | shows |
|---|---|
| `plain-qa`, `tool`, `parallel-tools` | the ordinary turn shapes |
| `long-tool`, `background-command`, `subagent`, `subagent-child`, `schedule` | background tasks, subagents, timers |
| `interrupt-tool`, `interrupt-thinking` | Esc with and without a transcript row |
| `permission-prompt`, `permission-denied`, `permission-denied-print` | the prompt waiting, declined, and with nobody to ask |
| `ask-question` | `awaiting_answer` and the answer row |
| `api-error`, `usage-limit`, `ci-antigravity_usage_limit` | no-row errors and per-attempt rows |
| `resume`, `hard-kill-resume`, `ci-antigravity_hard_kill_mid_tool` | what a resume and a kill leave |
| `ci-antigravity_sigstop_wake_*` | freeze at done, approval and answer, then wake |

A checkpoint with `"conversation_db": "<file>"` applies that database dump (the JSON printed by
`agent-tail fixture conversation-db`) before it checks; a checkpoint without it is the
transcript alone.

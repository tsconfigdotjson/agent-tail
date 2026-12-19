# SIGSTOP/SIGCONT wake capture

Captured from **Antigravity CLI 1.6.1** on Linux through
`harness-ci/driver/scenarios/antigravity_sigstop_wake_approval.json` and the local mock-server rig.

- The TUI runs without `--dangerously-skip-permissions`. Freeze line: `2` (the
  `PLANNER_RESPONSE` with the `run_command` call); wake line: `2`; stopped for `3000` ms.
- `input/db-frozen.json` is the database as it was during the stop: the tool step
  is `WAITING`. The transcript did not change while the process was stopped.
- Observed after wake: Enter approves; line 3 is the tool's `GENERIC`/`DONE` row and line 4 the
  answer. `input/conversation-db.json` is the database at the end.
- Disk evidence only: no PID list is committed. Redaction replaced the home path; record order
  and shape are unchanged.

## Antigravity CLI reachability

- **done** (short and long-gap variants): the first TUI turn ends, the live process is stopped,
  and a prompt typed after `SIGCONT` is recorded as the next `USER_INPUT` in the same file.
- **awaiting_approval**: the TUI permission prompt. The transcript has only the
  `PLANNER_RESPONSE` with the call; the conversation database has the tool step `WAITING`, so
  the status is firm `awaiting_approval` (`composer_status`).
- **awaiting_answer**: the `ask_question` dialog. The pending call names the ask-user tool, so
  the transcript alone is firm `awaiting_answer`; the database's `WAITING` step agrees.

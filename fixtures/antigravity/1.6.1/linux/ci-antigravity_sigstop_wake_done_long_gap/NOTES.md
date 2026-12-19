# SIGSTOP/SIGCONT wake capture

Captured from **Antigravity CLI 1.6.1** on Linux through
`harness-ci/driver/scenarios/antigravity_sigstop_wake_done_long_gap.json` and the local mock-server rig.

- As the short variant, but the mock's open connections are dropped at the
  freeze and the reducer's clock jumps one hour at the wake, as after a VM restore. The session
  is `idle` across the gap (`no_writes_for`).
- Observed after wake: the CLI opened a new connection for the next request; lines 3 and 4 are
  the next `USER_INPUT` and its answer, with no error row.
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

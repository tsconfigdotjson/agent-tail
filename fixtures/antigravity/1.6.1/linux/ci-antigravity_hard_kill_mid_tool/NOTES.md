# Hard kill mid-tool

Captured from **Antigravity CLI 1.6.1** on Linux through
`harness-ci/driver/scenarios/antigravity_hard_kill_mid_tool.json`: print mode with
`--dangerously-skip-permissions`, `run_command` running `sleep 60`, SIGKILL to the process
group 8 s after launch.

- `input/session.jsonl` is everything the CLI wrote: `USER_INPUT` and the `PLANNER_RESPONSE`
  with the call. The call is written before the tool runs, so it is on disk at the kill. There
  is no `GENERIC` row, no `CANCELED` row and no error row.
- `input/conversation-db.json` is the database after the kill: step 2, the tool step, still has
  status `2` (`RUNNING`). Nothing rewrites it until the conversation is opened again.
- With the database the state is firm `running_tool` (`composer_status`) and stays so past the
  20 s stall threshold. Without it the pending call is firm `running_tool` for 20 s and then
  inferred `awaiting_approval`, as for any harness with no permission record.
- Either way the session falls to `idle` after 15 minutes without a write.
- `presence/<id>.lock` is left behind by the kill, so the lock file is not evidence of a live
  process.

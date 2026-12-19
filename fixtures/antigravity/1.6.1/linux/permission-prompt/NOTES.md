# A permission prompt

The TUI is started without `--dangerously-skip-permissions` and the prompt (`Requesting
permission for: … Run this command?`) is left unanswered.

- `input/session.jsonl`: `USER_INPUT`, then the `PLANNER_RESPONSE` with the `run_command` call.
  Nothing says a prompt is up, and nothing in any row says which permission mode the session
  is in. A transcript-only reader sees a running tool, and after the 20 s stall threshold
  infers `awaiting_approval`.
- `input/conversation-db.json`: step 2 is the tool step with status `9` (`WAITING`). With it
  the state is firm `awaiting_approval` (`composer_status`) straight away.
- Approving writes the tool's `GENERIC`/`DONE` row when the command finishes (see the
  SIGSTOP wake approval capture beside this fixture); declining writes `GENERIC`/`ERROR` (see
  `permission-denied`).

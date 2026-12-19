# Esc while thinking

The mock holds its first token for 20 s and Esc is pressed 4 s in.

- `input/session.jsonl` is the whole transcript: the `USER_INPUT` row. Antigravity CLI 1.6.1
  writes no row for the interrupt, so the transcript alone reads `thinking` until the 15-minute
  idle fallback.
- `input/conversation-db.json` is the conversation database after the Esc
  (`agent-tail fixture conversation-db`): one `executor_metadata` row whose termination reason
  is `2` (canceled by the user) and whose last step is `0`. With it the state is firm
  `interrupted` (`composer_status`).
- A later prompt appends `USER_INPUT` with the next step index; the database verdict stops
  applying once the transcript has a step past the canceled execution.

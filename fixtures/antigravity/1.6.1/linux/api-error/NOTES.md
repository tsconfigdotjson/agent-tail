# An API error that is not retried

The mock answers the only request with HTTP 529.

- `input/session.jsonl` is the whole transcript: the `USER_INPUT` row. Antigravity CLI 1.6.1
  retries 429, 503 and network failures, writing one `ERROR_MESSAGE` row per attempt (see
  `usage-limit`); 400, 500 and 529 are not retried and leave **no** row. The error step exists
  only in the database (step 1, type 17), so the next row the transcript gets skips a
  `step_index`.
- `input/conversation-db.json`: the `executor_metadata` row has termination reason `1` (error)
  and the text `execution error: generating and executing: Error 529, …`. With it the state is
  firm `errored` with that text; without it the transcript reads `thinking`.
- Print mode exits with status 3 after printing the error to stderr.

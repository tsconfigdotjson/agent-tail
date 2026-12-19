# A usage-limit stop

Captured by hand in print mode (`-p "say hello"`) against the local mock, with the default
retry settings. The CI scenario caps the CLI at one attempt instead; its capture is the
`ci-…usage_limit` fixture beside this one.

The mock answers every request with HTTP 429 and a Gemini-shaped body: `status:
RESOURCE_EXHAUSTED`, message `You exceeded your current quota. Quota will reset at
2026-12-20T03:50:00Z.`.

- Lines 2 to 9 are `ERROR_MESSAGE` rows, `error: "API error (attempt N): Error 429, Message: …,
  Status: RESOURCE_EXHAUSTED, Details: []"` with `error_code: 429`, written as each attempt
  fails over about two minutes of backoff. Each is reported as firm `errored` with
  `stop_reason: "usage_limit"` and `resets_at` parsed from the message; a later
  `PLANNER_RESPONSE` (a retry that worked) would return the session to work.
- There is no row for giving up. After attempt 8 the CLI prints the error and exits with status
  3; the transcript just stops. The database then has the terminal error step and an
  `executor_metadata` row with termination reason `1`, which keeps the same verdict.
- Antigravity CLI records no structured reset time or limit kind: `resets_at` is present only
  when the provider's message states one, as here.

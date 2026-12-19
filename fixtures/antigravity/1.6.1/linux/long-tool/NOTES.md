# A long-running tool

`run_command` asked for `WaitMsBeforeAsync: 60000` and a 25 s sleep. Antigravity CLI 1.6.1 keeps
a command in the foreground for at most 10 s:

- line 2, `PLANNER_RESPONSE`: the call, written before the command starts.
- line 3, `GENERIC`/`RUNNING`, written 10 s later: `Tool is running as a background task with
  task id: <conversation>/task-2`. Its `created_at` is the tool's start, not when the row was
  written. For those 10 s the transcript shows only the pending call.
- line 4: the model's answer to that. The turn is over with the task still out: firm
  `background_work`.
- line 5, `SYSTEM_MESSAGE` from `sender=<conversation>/task-2`: `Task id "…" finished with
  result: …`. It ends the background task and starts a generation; line 6 ends the turn.

So a foreground `run_command` is never pending for more than 10 s, and the 20 s stall inference
(`awaiting_approval`, inferred) is reached only by a real permission wait or by a tool other
than `run_command`. With the conversation database read, neither is a guess.

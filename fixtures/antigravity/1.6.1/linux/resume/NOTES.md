# Resuming a finished conversation

Phase 1 is `agy … -p "say hello"`; phase 2 is `agy … --conversation <id> -p "say hello again"`.

- The second run appends to the same `transcript.jsonl`; there is no new file and no id change.
- line 3: the new `USER_INPUT`. It starts the turn.
- line 4: a `SYSTEM_MESSAGE` from `sender=system`, `[Notice] All your subagents and background
  tasks have been stopped due to server restart. …`. The CLI writes it after the first prompt
  of every resumed conversation, whether or not anything was running. It does not start or end
  a turn of its own.
- Opening a conversation with `--conversation <id>` and **no** prompt appends nothing at all
  (see `hard-kill-resume`).

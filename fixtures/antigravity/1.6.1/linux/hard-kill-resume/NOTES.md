# What a resume writes after a hard kill

Captured by hand in three stages, copying the conversation database after each:

1. `agy … --dangerously-skip-permissions -p "sleep"`, SIGKILL to its process group 5 s in, while
   `run_command` (`sleep 60`) is in the foreground.
2. `agy … --conversation <id>` in the TUI, no prompt, left for a few seconds.
3. `carry on` typed into that TUI.

What is on disk:

- After the kill (`db-killed.json`): the transcript is lines 1 and 2, `USER_INPUT`
  and the `PLANNER_RESPONSE` with the call. No result row, no interrupt row. The database's
  step 2 is the tool step, status `2` (`RUNNING`), and stays so: nothing closes it. The
  `presence/<id>.lock` file also stays. Firm `running_tool`.
- After the resume with no prompt (`db-resumed.json`): the transcript is **byte
  for byte unchanged**. The database's step 2 is now status `6` (`CANCELED`). The TUI shows
  `Interrupted · What should Antigravity CLI do instead?`. With the database the state is firm
  `interrupted`; the transcript alone still shows the open call.
- After the prompt: line 3 is `USER_INPUT` with `step_index: 3`. Index 2 is never written to
  the transcript, so a reader must not expect consecutive indexes. Line 4 is the `sender=system`
  restart notice, line 5 the answer.

The command itself (`sleep 60`) outlives the killed CLI; it is not in the CLI's process group.

# A subagent

`invoke_subagent` starts a conversation of its own: a second `brain/<id>/` folder with its own
transcript and database (the `subagent-child` fixture), not a file under the parent.

- line 3, `GENERIC`/`DONE`: `Created the following subagent:` and a JSON object whose
  `conversationId` is the child's folder name. That id is the background helper's id.
- line 4: the parent's answer. The turn is over with the subagent out: firm `background_work`.
- line 5, `SYSTEM_MESSAGE` from `sender=system`: `Subagent <id> has gone idle. …`. It ends the
  helper and starts a generation; line 6 ends the turn.

The tracker hides the child conversation from its session list and counts the child's writes
as the parent's helper activity. These checkpoints feed the parent alone.

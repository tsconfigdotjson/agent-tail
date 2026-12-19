# Harness shape drift: claude_code

- Baseline: `2.1.327` (linux)
- Current: `2.1.353` (linux)
- Shape changed: **yes**

The survey compares record types, field paths, content-block types and small
vocabularies. Ids, timestamps and free-text values are deliberately not surveyed, so
value-only changes are not drift.

### Added record types

- `ai-title`
- `api-request-route`
- `call-started`

### Added field paths in `ai-title`

- `aiTitle`
- `sessionId`
- `type`

### Added field paths in `api-request`

- `echoWireToolInputs`
- `thread`
- `thread.type`

### Added field paths in `api-request-route`

- `credential`
- `provider`
- `sessionId`
- `type`

### Added field paths in `assistant`

- `apiErrorParams`
- `apiErrorParams.server_message`
- `toolLimits`
- `toolLimits.tools`

### Added field paths in `attachment`

- `toolLimits`
- `toolLimits.tools`

### Added field paths in `call-started`

- `input`
- `lastRowUuid`
- `name`
- `promptUuid`
- `sessionId`
- `timestamp`
- `toolUseId`
- `type`

### Added field paths in `user`

- `brief`
- `rowSource`
- `sentAtMs`
- `toolCallEnded`
- `toolLimits`
- `toolLimits.tools`
- `toolResultParts`
- `toolResultParts[]`
- `toolResultParts[].kind`
- `toolResultParts[].length`
- `toolResultScreened`
- `toolResultWriteKind`
- `turnPromptId`

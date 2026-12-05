# Harness shape drift: claude_code

- Baseline: `2.1.327` (linux)
- Current: `2.1.337` (linux)
- Shape changed: **yes**

The survey compares record types, field paths, content-block types and small
vocabularies. Ids, timestamps and free-text values are deliberately not surveyed, so
value-only changes are not drift.

### Added record types

- `ai-title`
- `api-request-route`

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

- `toolLimits`
- `toolLimits.tools`

### Added field paths in `attachment`

- `toolLimits`
- `toolLimits.tools`

### Added field paths in `user`

- `rowSource`
- `sentAtMs`
- `toolLimits`
- `toolLimits.tools`
- `toolResultScreened`
- `turnPromptId`

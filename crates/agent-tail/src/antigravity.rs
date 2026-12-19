//! Antigravity CLI's per-conversation database, `~/.gemini/antigravity-cli/conversations/
//! <conversation-id>.db`: what the step log (`transcript.jsonl`) can't say.
//!
//! The transcript gets a row only when a step is final. Three states a user is left
//! looking at therefore have no row of their own (checked against Antigravity CLI 1.6.1):
//!
//! - the permission prompt and an unanswered `ask_question`: the tool's step exists in the
//!   database in status `WAITING`, and only the call that asked is in the transcript;
//! - Esc while the model is thinking: nothing is appended at all;
//! - an API error the CLI gave up on: the terminal error step is database-only.
//!
//! The database has all three. `steps` has one row per step with its type and status as
//! plain columns; `executor_metadata` gets one row each time an execution (one run of the
//! agent loop, from a prompt or system message until it stops) ends, with why it ended.
//! Everything else is protobuf, of which this reads four fields by number: a step's tool
//! name and creation time, an execution's reason, last step and error text, and the
//! conversation's workspace URI and parent.
//!
//! Like Cursor's `state.vscdb`, the database is never opened in place: it is copied with its
//! `-wal` and `-shm` to a private temporary folder and opened read-only.

use crate::error::Error;
use crate::sqlite::Snapshot;
use crate::state::Activity;
use crate::time::Timestamp;
use rusqlite::{Connection, OpenFlags};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// `steps.step_type` for the terminal (and per-attempt) API error step.
const STEP_ERROR_MESSAGE: i64 = 17;
/// `steps.status` values (`CORTEX_STEP_STATUS_*` in the CLI).
const STATUS_RUNNING: i64 = 2;
const STATUS_CANCELED: i64 = 6;
const STATUS_WAITING: i64 = 9;
const STATUS_INTERRUPTED: i64 = 12;
/// `EXECUTOR_TERMINATION_REASON_*`: why an execution ended.
const REASON_ERROR: u64 = 1;
const REASON_USER_CANCELED: u64 = 2;
const REASON_INVOCATION_LIMIT: u64 = 3;

/// Where the database of the conversation whose transcript is at `transcript` is:
/// `…/antigravity-cli/brain/<id>/.system_generated/logs/transcript.jsonl` is beside
/// `…/antigravity-cli/conversations/<id>.db`.
pub fn antigravity_db_path(transcript: &Path) -> Option<PathBuf> {
    let mut up = transcript.ancestors();
    let id = up.nth(3)?.file_name()?.to_str()?;
    let home = up.nth(1)?;
    Some(home.join("conversations").join(format!("{id}.db")))
}

/// One row of `steps`.
#[derive(Clone, Debug, PartialEq)]
pub struct AntigravityStep {
    /// `idx`: the transcript's `step_index`.
    pub index: u64,
    /// `step_type`: 14 user input, 15 planner response, 17 error message, 101 system
    /// message, 132 a tool's step.
    pub step_type: i64,
    /// `status`: 2 running, 3 done, 6 canceled, 7 error, 9 waiting, 12 interrupted.
    pub status: i64,
    /// The tool a tool step runs, from its metadata.
    pub tool: Option<String>,
    /// When the step was created, from its metadata.
    pub created_at: Option<Timestamp>,
}

/// One row of `executor_metadata`: an execution that ended.
#[derive(Clone, Debug, PartialEq)]
pub struct AntigravityExecution {
    /// The termination reason: 1 error, 2 canceled by the user, 4 the model stopped calling
    /// tools (a normal end).
    pub reason: u64,
    /// The last step the execution wrote, not counting the error step appended after it.
    pub last_step: u64,
    /// The error that ended it, when the reason is an error.
    pub error: Option<String>,
}

/// What one conversation's database says.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AntigravityConversation {
    pub steps: Vec<AntigravityStep>,
    pub executions: Vec<AntigravityExecution>,
    /// The workspace folder (the cwd `agy` was started in). No transcript line has it.
    pub workspace: Option<String>,
    /// The conversation that started this one as a subagent.
    pub parent: Option<String>,
    /// When the database was last written (the newest of the file's and its `-wal`'s
    /// modification times) as of the read. An execution's row carries no time of its own.
    pub written_at: Option<Timestamp>,
}

/// A state the database is firm about, for the transcript rules to defer to.
#[derive(Clone, Debug, PartialEq)]
pub struct AntigravityStatus {
    pub activity: Activity,
    /// When that state began, as nearly as the database dates it.
    pub at: Timestamp,
    /// The error text, for [`Activity::Errored`].
    pub error: Option<String>,
    /// The transcript step that replaces this status once it is read: the waiting or running
    /// step itself, or the first step of the next execution.
    pub until_step: u64,
}

impl AntigravityConversation {
    /// What the database says that the transcript doesn't, given the highest `step_index`
    /// the transcript has (`None`: nothing read yet). `None` means the transcript's own
    /// rules decide: the turn is running or ended normally, or this snapshot is older than
    /// the transcript.
    pub fn status(&self, transcript_last_step: Option<u64>) -> Option<AntigravityStatus> {
        let last = self.steps.last()?;
        let read = transcript_last_step.map_or(-1, |step| step as i64);
        let index = last.index as i64;
        if index < read {
            return None;
        }
        let since = last.created_at.or(self.written_at);
        // A step that isn't final has no transcript row yet. WAITING is the permission
        // prompt, or `ask_question` waiting for its answer; RUNNING is the tool at work.
        if index > read {
            let activity = match last.status {
                STATUS_WAITING if last.tool.as_deref() == Some("ask_question") => Some(Activity::AwaitingAnswer),
                STATUS_WAITING => Some(Activity::AwaitingApproval),
                STATUS_RUNNING if last.tool.is_some() => Some(Activity::RunningTool),
                // Left running by a kill, and closed when the conversation was opened again.
                STATUS_CANCELED | STATUS_INTERRUPTED => Some(Activity::Interrupted),
                _ => None,
            };
            if let Some(activity) = activity {
                let at = if activity == Activity::Interrupted { self.written_at.or(since) } else { since };
                return Some(AntigravityStatus { activity, at: at?, error: None, until_step: last.index });
            }
        }
        // Otherwise the last execution's verdict, unless a newer execution has started: a
        // step after its last one, other than the error step appended when it gave up.
        let execution = self.executions.last()?;
        let newer = self
            .steps
            .iter()
            .filter(|step| step.index > execution.last_step)
            .any(|step| step.step_type != STEP_ERROR_MESSAGE);
        if newer {
            return None;
        }
        let (activity, error) = match execution.reason {
            REASON_USER_CANCELED => (Activity::Interrupted, None),
            REASON_ERROR => (Activity::Errored, Some(execution.error.clone().unwrap_or_else(|| "error".into()))),
            // Stopped by the CLI after too many model calls: the transcript ends on a tool
            // result with no answer after it. Not seen in a capture; the enum names it.
            REASON_INVOCATION_LIMIT => (
                Activity::Errored,
                Some(execution.error.clone().unwrap_or_else(|| "stopped at the invocation limit".into())),
            ),
            _ => return None,
        };
        Some(AntigravityStatus { activity, at: self.written_at.or(since)?, error, until_step: last.index + 1 })
    }

    /// The conversation as one JSON object: the reviewable form fixtures commit
    /// (`input/conversation-db.json`), read back by [`from_json`](Self::from_json).
    pub fn to_json(&self) -> Value {
        // Whole milliseconds, so a value read back is the value written.
        let millis = |at: Option<Timestamp>| at.map(|at| (at.as_secs_f64() * 1000.0).round() as i64);
        json!({
            "steps": self.steps.iter().map(|step| json!({
                "index": step.index,
                "step_type": step.step_type,
                "status": step.status,
                "tool": step.tool,
                "created_at_ms": millis(step.created_at),
            })).collect::<Vec<_>>(),
            "executions": self.executions.iter().map(|execution| json!({
                "reason": execution.reason,
                "last_step": execution.last_step,
                "error": execution.error,
            })).collect::<Vec<_>>(),
            "workspace": self.workspace,
            "parent": self.parent,
            "written_at_ms": millis(self.written_at),
        })
    }

    /// Read back what [`to_json`](Self::to_json) wrote. Anything missing is left empty.
    pub fn from_json(bytes: &[u8]) -> Result<Self, Error> {
        let source = Path::new("conversation-db.json");
        let value: Value = serde_json::from_slice(bytes)
            .map_err(|error| Error::Sqlite { path: source.into(), message: error.to_string() })?;
        let time = |value: &Value| value.as_f64().map(|millis| Timestamp::from_secs_f64(millis / 1000.0));
        let text = |value: &Value| value.as_str().filter(|text| !text.is_empty()).map(String::from);
        Ok(AntigravityConversation {
            steps: value["steps"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|step| AntigravityStep {
                    index: step["index"].as_u64().unwrap_or_default(),
                    step_type: step["step_type"].as_i64().unwrap_or_default(),
                    status: step["status"].as_i64().unwrap_or_default(),
                    tool: text(&step["tool"]),
                    created_at: time(&step["created_at_ms"]),
                })
                .collect(),
            executions: value["executions"]
                .as_array()
                .into_iter()
                .flatten()
                .map(|execution| AntigravityExecution {
                    reason: execution["reason"].as_u64().unwrap_or_default(),
                    last_step: execution["last_step"].as_u64().unwrap_or_default(),
                    error: text(&execution["error"]),
                })
                .collect(),
            workspace: text(&value["workspace"]),
            parent: text(&value["parent"]),
            written_at: time(&value["written_at_ms"]),
        })
    }
}

/// Read one conversation's database from a private copy of it.
pub fn read_antigravity_db(path: &Path) -> Result<AntigravityConversation, Error> {
    let error = |error: &dyn std::fmt::Display| Error::Sqlite { path: path.into(), message: error.to_string() };
    // Stamped before the copy, so a write during the read is seen as newer next time.
    let written_at = [path.to_path_buf(), sidecar(path, "-wal")]
        .iter()
        .filter_map(|file| std::fs::metadata(file).and_then(|meta| meta.modified()).ok())
        .max()
        .map(Timestamp::from);
    let snapshot = Snapshot::copy_as(path, "conversation.db", "agent-tail-antigravity")?;
    let connection =
        Connection::open_with_flags(&snapshot.path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(|e| error(&e))?;

    let mut steps = Vec::new();
    {
        let mut statement = connection
            .prepare("SELECT idx, step_type, status, metadata FROM steps ORDER BY idx")
            .map_err(|e| error(&e))?;
        let rows = statement
            .query_map([], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, i64>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, Option<Vec<u8>>>(3)?,
                ))
            })
            .map_err(|e| error(&e))?;
        for row in rows {
            let (index, step_type, status, metadata) = row.map_err(|e| error(&e))?;
            let metadata = metadata.unwrap_or_default();
            // Step metadata: 1 = created (seconds, nanos); 4 = the tool call (2 = its name).
            let created_at = bytes_field(&metadata, 1).and_then(timestamp);
            let tool = bytes_field(&metadata, 4).and_then(|call| string_field(call, 2));
            steps.push(AntigravityStep { index: index.max(0) as u64, step_type, status, tool, created_at });
        }
    }

    let mut executions = Vec::new();
    {
        let mut statement =
            connection.prepare("SELECT data FROM executor_metadata ORDER BY idx").map_err(|e| error(&e))?;
        let rows = statement.query_map([], |row| row.get::<_, Option<Vec<u8>>>(0)).map_err(|e| error(&e))?;
        for row in rows {
            let data = row.map_err(|e| error(&e))?.unwrap_or_default();
            // Executor metadata: 1 = termination reason; 3 = last step index; 12 = error.
            executions.push(AntigravityExecution {
                reason: varint_field(&data, 1).unwrap_or_default(),
                last_step: varint_field(&data, 3).unwrap_or_default(),
                error: string_field(&data, 12),
            });
        }
    }

    // Trajectory metadata: 7 = the workspace URI; 5 = the parent conversation of a subagent.
    // An older or newer build without the table is read as having neither.
    let blob: Option<Vec<u8>> = connection
        .query_row("SELECT data FROM trajectory_metadata_blob WHERE id = 'main'", [], |row| row.get(0))
        .ok()
        .flatten();
    let blob = blob.unwrap_or_default();
    let workspace = string_field(&blob, 7).and_then(|uri| file_uri_path(&uri));
    let parent = string_field(&blob, 5);
    Ok(AntigravityConversation { steps, executions, workspace, parent, written_at })
}

fn sidecar(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

/// The path of a `file://` URI, percent-decoded.
fn file_uri_path(uri: &str) -> Option<String> {
    let path = uri.strip_prefix("file://")?;
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let hex = |byte: u8| (byte as char).to_digit(16).map(|digit| digit as u8);
        match (bytes[at], bytes.get(at + 1).copied().and_then(hex), bytes.get(at + 2).copied().and_then(hex)) {
            (b'%', Some(high), Some(low)) => {
                out.push(high * 16 + low);
                at += 3;
            }
            (byte, _, _) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8(out).ok().filter(|path| !path.is_empty())
}

/// One protobuf field's value.
enum Field<'a> {
    Varint(u64),
    Bytes(&'a [u8]),
    Other,
}

/// The top-level fields of a protobuf message, in order. A message that doesn't parse ends
/// the walk where it broke: what was read so far is still returned.
fn fields(mut data: &[u8]) -> Vec<(u64, Field<'_>)> {
    let mut out = Vec::new();
    while !data.is_empty() {
        let Some((key, rest)) = varint(data) else { break };
        let (number, wire) = (key >> 3, key & 7);
        if number == 0 {
            break;
        }
        let (field, rest) = match wire {
            0 => match varint(rest) {
                Some((value, rest)) => (Field::Varint(value), rest),
                None => break,
            },
            1 if rest.len() >= 8 => (Field::Other, &rest[8..]),
            2 => match varint(rest) {
                Some((length, rest)) if length as usize <= rest.len() => {
                    (Field::Bytes(&rest[..length as usize]), &rest[length as usize..])
                }
                _ => break,
            },
            5 if rest.len() >= 4 => (Field::Other, &rest[4..]),
            _ => break,
        };
        out.push((number, field));
        data = rest;
    }
    out
}

fn varint(data: &[u8]) -> Option<(u64, &[u8])> {
    let mut value = 0u64;
    for (index, &byte) in data.iter().enumerate().take(10) {
        value |= u64::from(byte & 0x7f) << (7 * index);
        if byte < 0x80 {
            return Some((value, &data[index + 1..]));
        }
    }
    None
}

fn bytes_field(data: &[u8], number: u64) -> Option<&[u8]> {
    fields(data).into_iter().find_map(|(n, field)| match field {
        Field::Bytes(bytes) if n == number => Some(bytes),
        _ => None,
    })
}

fn varint_field(data: &[u8], number: u64) -> Option<u64> {
    fields(data).into_iter().find_map(|(n, field)| match field {
        Field::Varint(value) if n == number => Some(value),
        _ => None,
    })
}

fn string_field(data: &[u8], number: u64) -> Option<String> {
    let bytes = bytes_field(data, number)?;
    std::str::from_utf8(bytes).ok().filter(|text| !text.is_empty()).map(String::from)
}

/// A protobuf `Timestamp`: 1 = seconds, 2 = nanos.
fn timestamp(data: &[u8]) -> Option<Timestamp> {
    let seconds = varint_field(data, 1)?;
    let nanos = varint_field(data, 2).unwrap_or_default();
    Some(Timestamp::from_secs_f64(seconds as f64 + nanos as f64 / 1e9))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use rusqlite::params;

    fn put_varint(out: &mut Vec<u8>, mut value: u64) {
        while value >= 0x80 {
            out.push((value as u8 & 0x7f) | 0x80);
            value >>= 7;
        }
        out.push(value as u8);
    }

    fn put_number(out: &mut Vec<u8>, number: u64, value: u64) {
        put_varint(out, number << 3);
        put_varint(out, value);
    }

    fn put_bytes(out: &mut Vec<u8>, number: u64, bytes: &[u8]) {
        put_varint(out, number << 3 | 2);
        put_varint(out, bytes.len() as u64);
        out.extend_from_slice(bytes);
    }

    fn step_metadata(seconds: u64, tool: Option<&str>) -> Vec<u8> {
        let mut created = Vec::new();
        put_number(&mut created, 1, seconds);
        put_number(&mut created, 2, 500_000_000);
        let mut out = Vec::new();
        put_bytes(&mut out, 1, &created);
        put_number(&mut out, 3, 2);
        if let Some(tool) = tool {
            let mut call = Vec::new();
            put_bytes(&mut call, 1, b"call_0");
            put_bytes(&mut call, 2, tool.as_bytes());
            put_bytes(&mut call, 3, b"{}");
            put_bytes(&mut out, 4, &call);
        }
        out
    }

    /// A database in the 1.6.1 shape: `steps` rows `(type, status, tool)` and
    /// `executor_metadata` rows `(reason, last_step, error)`.
    pub(crate) fn database(
        dir: &Path,
        steps: &[(i64, i64, Option<&str>)],
        executions: &[(u64, u64, Option<&str>)],
    ) -> PathBuf {
        database_at(dir, 1_797_706_854, steps, executions)
    }

    /// [`database`], with step `n` created at `base + n` seconds.
    pub(crate) fn database_at(
        dir: &Path,
        base: u64,
        steps: &[(i64, i64, Option<&str>)],
        executions: &[(u64, u64, Option<&str>)],
    ) -> PathBuf {
        let path = dir.join("conversations").join("c1.db");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let _ = std::fs::remove_file(&path);
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE steps (idx integer, step_type integer NOT NULL DEFAULT 0, status integer NOT NULL DEFAULT 0, \
                 metadata blob, step_payload blob, PRIMARY KEY (idx));
                 CREATE TABLE executor_metadata (idx integer, data blob, PRIMARY KEY (idx));
                 CREATE TABLE trajectory_metadata_blob (id text DEFAULT 'main', data blob, PRIMARY KEY (id));",
            )
            .unwrap();
        for (index, (step_type, status, tool)) in steps.iter().enumerate() {
            connection
                .execute(
                    "INSERT INTO steps (idx, step_type, status, metadata) VALUES (?1, ?2, ?3, ?4)",
                    params![index as i64, step_type, status, step_metadata(base + index as u64, *tool)],
                )
                .unwrap();
        }
        for (index, (reason, last_step, text)) in executions.iter().enumerate() {
            let mut data = Vec::new();
            put_number(&mut data, 1, *reason);
            put_number(&mut data, 2, 1);
            if *last_step > 0 {
                put_number(&mut data, 3, *last_step);
            }
            put_bytes(&mut data, 9, b"60aaf4b6-59d3-4743-9198-39c0983e51d5");
            if let Some(text) = text {
                put_bytes(&mut data, 12, text.as_bytes());
            }
            connection
                .execute("INSERT INTO executor_metadata (idx, data) VALUES (?1, ?2)", params![index as i64, data])
                .unwrap();
        }
        let mut blob = Vec::new();
        put_bytes(&mut blob, 6, b"c1");
        put_bytes(&mut blob, 7, b"file:///home/dev/work/my%20app");
        connection
            .execute("INSERT INTO trajectory_metadata_blob (id, data) VALUES ('main', ?1)", params![blob])
            .unwrap();
        path
    }

    fn status(conversation: &AntigravityConversation, read: Option<u64>) -> Option<(Activity, u64)> {
        conversation.status(read).map(|status| (status.activity, status.until_step))
    }

    #[test]
    fn the_database_sits_beside_brain() {
        let transcript = Path::new("/h/.gemini/antigravity-cli/brain/c1/.system_generated/logs/transcript.jsonl");
        assert_eq!(
            antigravity_db_path(transcript),
            Some(PathBuf::from("/h/.gemini/antigravity-cli/conversations/c1.db"))
        );
        assert_eq!(antigravity_db_path(Path::new("transcript.jsonl")), None);
    }

    #[test]
    fn the_second_call_of_a_generation_keeps_its_verdict_after_the_firsts_later_result() {
        use crate::{ChunkCtx, Harness, ReducerOptions, SessionReducer};
        let dir = tempfile::tempdir().unwrap();
        // Both calls' steps are dated at dispatch; the first one's result is written later.
        let base = 1_797_706_854;
        let path = database_at(
            dir.path(),
            base,
            &[(14, 3, None), (15, 3, None), (132, 3, Some("run_command")), (132, 9, Some("run_command"))],
            &[],
        );
        let conversation = read_antigravity_db(&path).unwrap();
        let at = |seconds: u64| crate::testutil::rfc3339((base + seconds) as f64);
        let call = serde_json::json!({"name": "run_command", "args": {"CommandLine": "\"make\""}});
        let lines = [
            serde_json::json!({"step_index": 0, "type": "USER_INPUT", "status": "DONE", "created_at": at(0),
                "content": "<USER_REQUEST>\nbuild\n</USER_REQUEST>"}),
            serde_json::json!({"step_index": 1, "type": "PLANNER_RESPONSE", "status": "DONE", "created_at": at(1),
                "tool_calls": [call.clone(), call]}),
            serde_json::json!({"step_index": 2, "type": "GENERIC", "status": "DONE", "created_at": at(2),
                "content": format!("Created At: {}\nCompleted At: {}\nok", at(2), at(9))}),
        ];
        let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
        let mut reducer = SessionReducer::new(Harness::Antigravity, ReducerOptions::default());
        let transcript = Path::new("/h/.gemini/antigravity-cli/brain/c1/.system_generated/logs/transcript.jsonl");
        let now = Timestamp::from_secs_f64((base + 12) as f64);
        reducer.feed(text.as_bytes(), ChunkCtx { offset: 0, mtime: now, path: transcript }).unwrap();
        reducer.set_antigravity_conversation(Some(&conversation));
        let state = reducer.state(now);
        assert_eq!(
            (state.activity, state.certainty, state.reason),
            (Activity::AwaitingApproval, crate::Certainty::Firm, crate::Reason::ComposerStatus)
        );
    }

    #[test]
    fn an_execution_stopped_at_the_invocation_limit_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path =
            database(dir.path(), &[(14, 3, None), (15, 3, None), (132, 3, Some("run_command"))], &[(3, 2, None)]);
        let conversation = read_antigravity_db(&path).unwrap();
        let status = conversation.status(Some(2)).unwrap();
        assert_eq!(
            (status.activity, status.error.as_deref()),
            (Activity::Errored, Some("stopped at the invocation limit"))
        );
        assert_eq!(conversation.status(Some(3)), None, "a newer transcript step replaces it");
    }

    #[test]
    fn a_waiting_step_is_an_approval_or_a_question_until_the_transcript_has_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = database(dir.path(), &[(14, 3, None), (15, 3, None), (132, 9, Some("run_command"))], &[]);
        let conversation = read_antigravity_db(&path).unwrap();
        assert_eq!(conversation.workspace.as_deref(), Some("/home/dev/work/my app"));
        assert_eq!(conversation.parent, None);
        assert_eq!(conversation.steps[2].tool.as_deref(), Some("run_command"));
        assert_eq!(conversation.steps[2].created_at, Some(Timestamp::from_secs_f64(1_797_706_856.5)));
        assert!(conversation.written_at.is_some());
        assert_eq!(status(&conversation, Some(1)), Some((Activity::AwaitingApproval, 2)));
        assert_eq!(status(&conversation, Some(2)), None, "the transcript has the step's result");
        assert_eq!(status(&conversation, Some(3)), None, "an old snapshot says nothing");

        let path = database(dir.path(), &[(14, 3, None), (15, 3, None), (132, 9, Some("ask_question"))], &[]);
        assert_eq!(status(&read_antigravity_db(&path).unwrap(), Some(1)), Some((Activity::AwaitingAnswer, 2)));

        let path = database(dir.path(), &[(14, 3, None), (15, 3, None), (132, 2, Some("run_command"))], &[]);
        assert_eq!(status(&read_antigravity_db(&path).unwrap(), Some(1)), Some((Activity::RunningTool, 2)));

        // Killed mid-tool, then opened again: the step is closed in the database only.
        let path = database(dir.path(), &[(14, 3, None), (15, 3, None), (132, 6, Some("run_command"))], &[]);
        assert_eq!(status(&read_antigravity_db(&path).unwrap(), Some(1)), Some((Activity::Interrupted, 2)));
    }

    #[test]
    fn the_last_execution_says_interrupted_or_errored_until_a_newer_one_starts() {
        let dir = tempfile::tempdir().unwrap();
        // Esc while thinking: only the prompt, and an execution the user canceled.
        let path = database(dir.path(), &[(14, 3, None)], &[(2, 0, None)]);
        let conversation = read_antigravity_db(&path).unwrap();
        assert_eq!(status(&conversation, Some(0)), Some((Activity::Interrupted, 1)));
        // The next prompt is a newer execution: the old verdict no longer applies.
        let path = database(dir.path(), &[(14, 3, None), (14, 3, None)], &[(2, 0, None)]);
        assert_eq!(status(&read_antigravity_db(&path).unwrap(), Some(1)), None);
        let path = database(dir.path(), &[(14, 3, None), (14, 3, None), (15, 3, None)], &[(2, 0, None), (4, 2, None)]);
        assert_eq!(status(&read_antigravity_db(&path).unwrap(), Some(2)), None, "a normal end is the transcript's");

        // An API error the CLI gave up on: the error step is appended after the execution.
        let text = "execution error: generating and executing: Error 529, Message: overloaded";
        let path = database(dir.path(), &[(14, 3, None), (17, 3, None)], &[(1, 0, Some(text))]);
        let got = read_antigravity_db(&path).unwrap().status(Some(0)).unwrap();
        assert_eq!((got.activity, got.error.as_deref(), got.until_step), (Activity::Errored, Some(text), 2));
        assert_eq!(read_antigravity_db(&path).unwrap().status(None).map(|s| s.activity), Some(Activity::Errored));
    }

    #[test]
    fn json_round_trips_and_a_missing_database_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let path =
            database(dir.path(), &[(14, 3, None), (15, 3, None), (132, 9, Some("run_command"))], &[(4, 1, None)]);
        let conversation = read_antigravity_db(&path).unwrap();
        let text = conversation.to_json().to_string();
        let back = AntigravityConversation::from_json(text.as_bytes()).unwrap();
        assert_eq!(back.to_json(), conversation.to_json());
        assert_eq!((back.steps.len(), back.executions.clone()), (3, conversation.executions.clone()));
        assert_eq!(status(&back, Some(1)), status(&conversation, Some(1)));
        assert!(read_antigravity_db(&dir.path().join("none.db")).is_err());
        assert!(AntigravityConversation::from_json(b"not json").is_err());
        assert_eq!(AntigravityConversation::default().status(Some(0)), None);
    }

    #[test]
    fn broken_protobuf_reads_as_nothing() {
        assert!(fields(&[0x0a, 0x7f, 0x01]).is_empty(), "a length past the end");
        assert_eq!(varint_field(&[0x08, 0x96, 0x01], 1), Some(150));
        assert_eq!(string_field(&[0x12, 0x02, 0xff, 0xfe], 2), None, "not UTF-8");
        assert_eq!(file_uri_path("https://x"), None);
    }
}

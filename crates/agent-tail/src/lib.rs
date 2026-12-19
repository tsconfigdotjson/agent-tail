//! What every coding agent on your machine is doing right now, read from the transcripts
//! the agents write: Claude Code, Claude Desktop's local agent mode, Codex, Cursor, Pi,
//! OpenCode, Gemini CLI, Copilot CLI and Antigravity CLI.
//!
//! The core is sans-IO. A [`SessionReducer`] takes one transcript's bytes, a chunk at a
//! time, with where they came from ([`ChunkCtx`]), and says what that session is doing as
//! of a time you give it ([`SessionReducer::state`]). It never reads the clock or the disk,
//! so local files and chunks shipped from another machine go through the same code, and a
//! state is a pure function of the bytes fed and `now`.
//!
//! With the `fs` feature (on by default), a [`Tracker`] finds and tails every harness's
//! transcripts under a home folder, read-only.
//!
//! ```
//! use agent_tail::{Activity, ChunkCtx, Harness, ReducerOptions, SessionReducer, Timestamp};
//! use std::path::Path;
//!
//! let mut s = SessionReducer::new(Harness::Codex, ReducerOptions::default());
//! let rollout = concat!(
//!     r#"{"timestamp":"2026-10-23T10:00:00Z","type":"session_meta","payload":{"cwd":"/w/app"}}"#, "\n",
//!     r#"{"timestamp":"2026-10-23T10:00:01Z","type":"response_item","payload":{"type":"function_call","name":"exec_command","arguments":"{\"cmd\":\"cargo test\"}"}}"#, "\n",
//! );
//! let written = Timestamp::parse_rfc3339("2026-10-23T10:00:01Z").unwrap();
//! s.feed(rollout.as_bytes(), ChunkCtx { offset: 0, mtime: written, path: Path::new("rollout.jsonl") }).unwrap();
//!
//! let st = s.state(written + std::time::Duration::from_secs(5));
//! assert_eq!(st.activity, Activity::RunningTool);
//! // A tool call with no result for 20 s may be waiting for approval: a guess, and it says so.
//! let st = s.state(written + std::time::Duration::from_secs(30));
//! assert_eq!(st.activity, Activity::AwaitingApproval);
//! assert_eq!(st.certainty, agent_tail::Certainty::Inferred);
//! assert_eq!(st.recent[0].to_string(), "$ cargo test");
//! ```

mod adapters;
#[cfg(feature = "sqlite")]
mod antigravity;
mod discovery;
mod error;
mod event;
#[cfg(feature = "fs")]
mod fs;
mod harness;
mod lean;
#[cfg(feature = "sqlite")]
mod opencode;
mod reducer;
mod session;
#[cfg(feature = "sqlite")]
mod sqlite;
mod state;
#[cfg(test)]
mod testutil;
mod time;

#[cfg(feature = "sqlite")]
pub use antigravity::{
    AntigravityConversation, AntigravityExecution, AntigravityStatus, AntigravityStep, antigravity_db_path,
    read_antigravity_db,
};
pub use discovery::{
    AskMatch, Database, Discovery, EnvRoot, ModeRule, NeverPrompt, PlatformRoot, ProjectExample, ProjectRule, Quirk,
    Registry, Roots, TimestampRule,
};
pub use error::Error;
pub use event::{
    Event, EventKind, PromptWrapper, Provenance, TitleSource, ToolKind, TurnEndReason, parse_lines,
    parse_lines_with_source,
};
#[cfg(feature = "fs")]
pub use fs::{Filter, READ_CHUNK, SWEEP_EVERY, SessionKey, Tracker, read_from};
pub use harness::{Harness, HelperOwner, Layout, Role};
#[cfg(feature = "sqlite")]
pub use opencode::{OpenCodeSession, OpenCodeState, read_opencode_db};
pub use reducer::{ChunkCtx, ParseMode, ReducerOptions, SessionReducer};
#[cfg(feature = "sqlite")]
pub use sqlite::{
    ComposerStatus, CursorComposer, CursorState, CursorToolCall, read_state_vscdb, read_state_vscdb_for,
    read_state_vscdb_jsonl, state_vscdb_path,
};
pub use state::{
    Activity, ActivityLine, Certainty, Diagnostics, PendingWakeup, PermissionMode, Reason, SandboxPolicy, SessionMeta,
    SessionState, StatusClass, StopReason, TokenUsage, WakeupKind,
};
pub use time::Timestamp;

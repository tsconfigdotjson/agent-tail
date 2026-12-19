//! Antigravity CLI (`agy`): `~/.gemini/antigravity-cli/brain/<conversation-id>/
//! .system_generated/logs/transcript.jsonl`.
//!
//! One JSON object per step, appended when the step is final. Checked against Antigravity
//! CLI 1.6.1 (see `docs/formats/antigravity.md`):
//!
//! - `USER_INPUT` is a prompt, wrapped in `<USER_REQUEST>`.
//! - `PLANNER_RESPONSE` is one model generation: text, thinking, token counts and its
//!   `tool_calls`. It is written before the tools run, so a call with no result row is a tool
//!   that is running, or one waiting on the permission prompt (the row can't say which).
//! - `GENERIC` is one tool's result, in call order. `CANCELED` is the user's Esc; `ERROR`
//!   with "user denied permission" is a declined prompt, which also ends the turn; `RUNNING`
//!   means the tool moved to a background task and the model went on without it.
//! - `SYSTEM_MESSAGE` is what the CLI tells the model: a background task or timer reporting
//!   back, a subagent going idle, or (in a subagent's own conversation) its parent's prompt.
//! - `ERROR_MESSAGE` is one failed API attempt. The CLI retries; the row that would say it
//!   gave up is only in the conversation database.
//!
//! Lines carry no cwd and no conversation id (the id is the folder name), and no call ids,
//! so calls and results are paired by order. The same steps are also written to
//! `transcript_full.jsonl` (nothing truncated) and to `chunks/`; neither is read.

use super::{Adapter, EventSeed};
use crate::event::{EventKind, ToolKind, TurnEndReason, prompt_wrappers};
use crate::harness::Harness;
use crate::session::{command, file_name, first_line, tool};
use crate::state::{ActivityLine, Certainty, StopReason, TokenUsage, WakeupKind};
use crate::time::Timestamp;
use serde_json::Value;
use std::collections::{HashMap, VecDeque};

pub(crate) struct Antigravity;

/// What a background task id stands for, so the message that ends it can be told apart.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Task {
    /// A command (or any other tool) the model stopped waiting for.
    Background,
    /// A `schedule` timer or cron job.
    Wakeup { kind: WakeupKind, recurring: bool },
}

/// A tool call whose result row hasn't been read yet.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PendingCall {
    id: String,
    name: String,
    input: Value,
}

/// Parse state for one Antigravity conversation.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct AntigravityParseState {
    /// Calls from the last `PLANNER_RESPONSE`, oldest first: result rows carry no call id.
    pending: VecDeque<PendingCall>,
    /// Background tasks and subagents still out, by task id or subagent conversation id.
    tasks: HashMap<String, Task>,
    /// The highest `step_index` read. The conversation database is only believed once it
    /// has at least this step.
    pub(crate) last_step: Option<u64>,
    /// The conversation that started this one as its subagent, from step 0's sender.
    pub(crate) parent: Option<String>,
}

impl Adapter for Antigravity {
    fn start(&self, session: &mut crate::session::Session, path: &std::path::Path) {
        // brain/<conversation-id>/.system_generated/logs/transcript.jsonl: the folder three
        // above the file is the only place the id is written.
        if let Some(id) = path.ancestors().nth(3).and_then(std::path::Path::file_name) {
            session.set_session_id(&id.to_string_lossy());
        }
    }

    fn parse(&self, state: &mut crate::event::ParseState, record: &Value) -> Vec<EventSeed> {
        let agy = &mut state.antigravity;
        let at = record["created_at"].as_str().and_then(crate::time::parse_rfc3339);
        let step = record["step_index"].as_u64();
        if let Some(step) = step {
            agy.last_step = Some(agy.last_step.map_or(step, |last| last.max(step)));
        }
        let mut out = Vec::new();
        match record["type"].as_str().unwrap_or_default() {
            "USER_INPUT" => user_input(agy, record, at, &mut out),
            "PLANNER_RESPONSE" => planner_response(agy, record, step, at, &mut out),
            "GENERIC" => tool_result(agy, record, at, &mut out),
            "SYSTEM_MESSAGE" => system_message(agy, record, step, at, &mut out),
            "ERROR_MESSAGE" => {
                let text = record["error"].as_str().unwrap_or("Antigravity API error");
                let limit = (record["error_code"].as_u64() == Some(429))
                    .then(|| crate::event::usage_limit_stop(&Value::String(text.into())))
                    .flatten()
                    .or_else(|| {
                        // A quota stop that didn't come back as HTTP 429.
                        let lower = text.to_ascii_lowercase();
                        (lower.contains("resource_exhausted") || lower.contains("quota"))
                            .then(|| crate::event::usage_limit_stop(&Value::String(text.into())))
                            .flatten()
                    });
                out.push(
                    EventSeed::new(EventKind::TurnEnd {
                        reason: TurnEndReason::Error,
                        error: Some(text.into()),
                        background_agents: None,
                        stop_reason: limit.map(|_| StopReason::UsageLimit),
                        resets_at: limit.and_then(|limit| limit.resets_at).map(Timestamp::from_secs_f64),
                    })
                    .at(at),
                );
            }
            kind => out.push(
                EventSeed::new(EventKind::Unknown {
                    record_type: (!kind.is_empty()).then(|| kind.into()),
                    reason: "unknown Antigravity step type".into(),
                    record: record.clone(),
                })
                .at(at),
            ),
        }
        out
    }
}

fn user_input(agy: &mut AntigravityParseState, record: &Value, at: Option<f64>, out: &mut Vec<EventSeed>) {
    let raw = record["content"].as_str().unwrap_or_default();
    agy.pending.clear();
    out.push(
        EventSeed::new(EventKind::UserPrompt {
            text: user_request(raw).into(),
            raw: raw.into(),
            wrappers: prompt_wrappers(raw),
            starts_turn: true,
        })
        .at(at),
    );
}

/// What the user typed: the inside of `<USER_REQUEST>`. The CLI appends the local time and,
/// on a conversation's first prompt, a settings note, in blocks of their own.
fn user_request(raw: &str) -> &str {
    let Some(start) = raw.find("<USER_REQUEST>") else { return raw.trim() };
    let rest = &raw[start + "<USER_REQUEST>".len()..];
    // A prompt long enough to be cut short has no closing tag left.
    rest.find("</USER_REQUEST>").map_or(rest, |end| &rest[..end]).trim()
}

fn planner_response(
    agy: &mut AntigravityParseState,
    record: &Value,
    step: Option<u64>,
    at: Option<f64>,
    out: &mut Vec<EventSeed>,
) {
    if let Some(model) = record["model"].as_str().filter(|model| !model.is_empty()) {
        out.push(EventSeed::new(EventKind::ModelChange { model: model.into() }).at(at));
    }
    let reported = TokenUsage {
        input_tokens: record["input_tokens"].as_u64(),
        output_tokens: record["output_tokens"].as_u64(),
        cache_read_input_tokens: record["cache_read_tokens"].as_u64(),
        cache_creation_input_tokens: None,
    };
    if [reported.input_tokens, reported.output_tokens, reported.cache_read_input_tokens].iter().any(Option::is_some) {
        out.push(
            EventSeed::new(EventKind::Usage {
                usage: reported,
                reported,
                message_id: step.map(|step| format!("step-{step}")),
                cumulative: false,
            })
            .at(at),
        );
    }
    if record["thinking"].as_str().is_some_and(|thinking| !thinking.is_empty()) {
        out.push(EventSeed::new(EventKind::Reasoning { signature: None }).at(at));
    }
    if let Some(text) = record["content"].as_str().filter(|text| !text.is_empty()) {
        out.push(EventSeed::new(EventKind::AssistantText { text: text.into() }).at(at));
    }
    // A new generation: whatever the last one called has been answered or abandoned.
    agy.pending.clear();
    let calls = record["tool_calls"].as_array().map(Vec::as_slice).unwrap_or_default();
    for (index, call) in calls.iter().enumerate() {
        let name = call["name"].as_str().unwrap_or_default();
        let input = arguments(&call["args"]);
        let id = format!("step-{}-{index}", step.unwrap_or_default());
        out.push(
            EventSeed::new(EventKind::ToolCall {
                name: name.into(),
                call_id: Some(id.clone()),
                kind: tool_kind(name, &input),
                asks_user: Harness::Antigravity.discovery().asks_user(name),
                activity_line: Some(describe_tool(name, &input)),
                input: input.clone(),
            })
            .at(at),
        );
        agy.pending.push_back(PendingCall { id, name: name.into(), input });
    }
    if calls.is_empty() {
        // The turn is over. What it left in the background (commands, subagents) is still
        // out until each reports back: that is on disk, so the count is firm. A zero is
        // left unsaid: here it would read as "the helpers were killed".
        let out_still = agy.tasks.values().filter(|task| **task == Task::Background).count();
        out.push(
            EventSeed::new(EventKind::TurnEnd {
                reason: TurnEndReason::EndTurn,
                error: None,
                background_agents: (out_still > 0).then_some(out_still),
                stop_reason: None,
                resets_at: None,
            })
            .at(at),
        );
    }
}

/// A call's arguments. `transcript.jsonl` writes each value as a JSON-encoded string
/// (`"WaitMsBeforeAsync":"10000"`, `"CommandLine":"\"ls\""`); `transcript_full.jsonl`
/// writes real values. Both become the real values.
fn arguments(args: &Value) -> Value {
    match args {
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(key, value)| {
                    let decoded = value.as_str().and_then(decode_arg);
                    (key.clone(), decoded.unwrap_or_else(|| value.clone()))
                })
                .collect(),
        ),
        Value::String(text) => serde_json::from_str(text).unwrap_or_else(|_| args.clone()),
        other => other.clone(),
    }
}

/// One argument: JSON written as a string. A long string argument can arrive cut short (by
/// Lean mode, or by the CLI's own truncation), which leaves `"text…` with no closing quote;
/// what is left of it is still the start of the value.
fn decode_arg(text: &str) -> Option<Value> {
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        return Some(value);
    }
    if !text.starts_with('"') {
        return None;
    }
    // Close the string; if the cut fell inside an escape, drop the broken tail first.
    // The longest escape is a surrogate pair, twelve bytes.
    (0..=12).filter(|drop| text.len() > *drop && text.is_char_boundary(text.len() - drop)).find_map(|drop| {
        serde_json::from_str::<Value>(&format!("{}\"", &text[..text.len() - drop])).ok().filter(Value::is_string)
    })
}

fn tool_kind(name: &str, input: &Value) -> ToolKind {
    match name {
        "run_command" => ToolKind::Shell,
        "write_file" | "edit_file" => ToolKind::Edit,
        "search_web" | "read_url" => ToolKind::Web,
        "invoke_subagent" | "swarm" | "run_workflow" => ToolKind::Agent,
        _ => ToolKind::of(name, input),
    }
}

fn describe_tool(name: &str, input: &Value) -> ActivityLine {
    let text = |key: &str| input[key].as_str().unwrap_or_default();
    match name {
        "run_command" => command(text("CommandLine")),
        "read_file" | "write_file" | "edit_file" => {
            let path = ["AbsolutePath", "TargetFile", "Path", "path"]
                .iter()
                .find_map(|key| input[*key].as_str())
                .unwrap_or_default();
            tool(name, file_name(path))
        }
        "search_web" => tool(name, first_line(text("query"))),
        "invoke_subagent" => tool(name, first_line(text("Prompt"))),
        "schedule" => tool(name, first_line(text("Prompt"))),
        "ask_question" => {
            let question = input["questions"][0]["question"].as_str().unwrap_or_default();
            tool(name, first_line(question))
        }
        other => ActivityLine::Tool { name: other.into(), detail: None },
    }
}

fn tool_result(agy: &mut AntigravityParseState, record: &Value, at: Option<f64>, out: &mut Vec<EventSeed>) {
    let status = record["status"].as_str().unwrap_or_default();
    if !matches!(status, "DONE" | "ERROR" | "CANCELED" | "RUNNING") {
        out.push(
            EventSeed::new(EventKind::Unknown {
                record_type: Some("GENERIC".into()),
                reason: "unknown Antigravity tool step status".into(),
                record: record.clone(),
            })
            .at(at),
        );
        return;
    }
    let content = record["content"].as_str().unwrap_or_default();
    // `created_at` is when the tool started; the result is dated when it finished.
    let started = at;
    let at = header_time(content, "Completed At: ").or(at);
    let call = agy.pending.pop_front();
    let name = call.as_ref().map_or("", |call| call.name.as_str());
    let error = record["error"].as_str().unwrap_or_default();
    out.push(
        EventSeed::new(EventKind::ToolResult {
            call_id: call.as_ref().map(|call| call.id.clone()),
            is_error: status == "ERROR",
            size: (content.len() + error.len()) as u64,
        })
        .at(at),
    );
    match status {
        // Only `invoke_subagent` creates one. Another tool's output may quote the same words
        // (a command that prints a transcript), so they count only with no call to go by.
        "DONE"
            if name == "invoke_subagent"
                || (call.is_none() && content.starts_with("Created the following subagent")) =>
        {
            if let Some(id) = quoted_after(content, "\"conversationId\":") {
                agy.tasks.insert(id.into(), Task::Background);
                out.push(
                    EventSeed::new(EventKind::HelperSpawn {
                        agent_id: Some(id.into()),
                        task_id: Some(id.into()),
                        output_file: None,
                        tool_use_id: call.map(|call| call.id),
                    })
                    .at(at),
                );
            }
        }
        "RUNNING" => {
            let Some(task) = line_after(content, "task id: ") else { return };
            let wakeup = call.as_ref().filter(|call| call.name == "schedule");
            if let Some(call) = wakeup {
                let cron = call.input["CronExpression"].as_str().filter(|cron| !cron.is_empty());
                let seconds = call.input["DurationSeconds"].as_f64().filter(|seconds| *seconds > 0.0 && cron.is_none());
                let kind = if cron.is_some() { WakeupKind::Cron } else { WakeupKind::Loop };
                let prompt = call.input["Prompt"].as_str().map(String::from);
                agy.tasks.insert(task.into(), Task::Wakeup { kind, recurring: cron.is_some() });
                out.push(
                    EventSeed::new(EventKind::WakeupScheduled {
                        kind,
                        due_at: started.zip(seconds).map(|(at, seconds)| Timestamp::from_secs_f64(at + seconds)),
                        reason: prompt.as_deref().map(|prompt| first_line(prompt).to_string()),
                        job_id: Some(task.into()),
                        recurring: cron.is_some(),
                        cron: cron.map(String::from),
                        prompt,
                        certainty: Certainty::Firm,
                        source_call_id: Some(call.id.clone()),
                    })
                    .at(at),
                );
            } else {
                agy.tasks.insert(task.into(), Task::Background);
                out.push(
                    EventSeed::new(EventKind::HelperSpawn {
                        agent_id: None,
                        task_id: Some(task.into()),
                        output_file: None,
                        tool_use_id: call.map(|call| call.id),
                    })
                    .at(at),
                );
            }
        }
        // Esc while the tool ran: the step is canceled and the turn stops there.
        "CANCELED" => out.push(interrupted(at)),
        // Declining the permission prompt (or print mode with no one to ask) fails the step
        // with this text and ends the turn; any other tool error goes back to the model.
        "ERROR" if error.contains("user denied permission") || content.contains("user denied permission") => {
            out.push(interrupted(at));
        }
        _ => {}
    }
}

fn interrupted(at: Option<f64>) -> EventSeed {
    EventSeed::new(EventKind::TurnEnd {
        reason: TurnEndReason::Interrupted,
        error: None,
        background_agents: None,
        stop_reason: None,
        resets_at: None,
    })
    .at(at)
}

fn system_message(
    agy: &mut AntigravityParseState,
    record: &Value,
    step: Option<u64>,
    at: Option<f64>,
    out: &mut Vec<EventSeed>,
) {
    let content = record["content"].as_str().unwrap_or_default();
    let header = system_message_body(content);
    let sender = header.split_whitespace().find_map(|word| word.strip_prefix("sender=")).unwrap_or_default();
    let body = header.split_once(" content=").map_or("", |(_, body)| body).trim();
    let mut subtype = "message";
    if let Some(task) = agy.tasks.get(sender).cloned() {
        // A background task or timer reporting back under its own task id.
        match task {
            Task::Wakeup { kind, recurring } => {
                subtype = "wakeup_fired";
                if !recurring {
                    agy.tasks.remove(sender);
                    out.push(
                        EventSeed::new(EventKind::WakeupCleared {
                            kind: Some(kind),
                            job_id: Some(sender.into()),
                            source_call_id: None,
                            cron: None,
                            prompt: None,
                        })
                        .at(at),
                    );
                }
            }
            Task::Background if body.starts_with("Task id \"") => {
                subtype = "task_finished";
                agy.tasks.remove(sender);
                out.push(helper_end(sender, "finished", at));
            }
            Task::Background => subtype = "task_message",
        }
    } else if sender == "system" && body.starts_with("Subagent ") && body.contains(" has gone idle") {
        subtype = "subagent_idle";
        let id = body["Subagent ".len()..].split_whitespace().next().unwrap_or_default();
        agy.tasks.remove(id);
        out.push(helper_end(id, "idle", at));
    } else if sender == "system" && body.contains("subagents and background tasks have been stopped") {
        // Written with the first prompt after the CLI is started again on a conversation
        // (`--conversation <id>`): nothing launched before the restart is still running.
        subtype = "tasks_stopped";
        let mut ids: Vec<_> = std::mem::take(&mut agy.tasks).into_iter().collect();
        ids.sort_by(|a, b| a.0.cmp(&b.0));
        for (id, task) in ids {
            match task {
                Task::Background => out.push(helper_end(&id, "stopped", at)),
                Task::Wakeup { kind, .. } => out.push(
                    EventSeed::new(EventKind::WakeupCleared {
                        kind: Some(kind),
                        job_id: Some(id),
                        source_call_id: None,
                        cron: None,
                        prompt: None,
                    })
                    .at(at),
                ),
            }
        }
    } else if step == Some(0) && is_conversation_id(sender) {
        // A subagent's conversation opens with its parent's prompt.
        subtype = "subagent_prompt";
        agy.parent = Some(sender.into());
    }
    out.push(
        EventSeed::new(EventKind::Meta {
            record_type: "SYSTEM_MESSAGE".into(),
            subtype: Some(subtype.into()),
            record: record.clone(),
        })
        .at(at),
    );
    // Every system message is handed to the model, which then writes again. With a tool
    // still out, the model is already waiting on that and the state stays the tool's.
    if agy.pending.is_empty() {
        out.push(EventSeed::new(EventKind::TurnStart { turn_id: None }).at(at));
    }
}

/// The inside of a system message's `<SYSTEM_MESSAGE>` block. The preamble names the tag
/// too ("The following is a <SYSTEM_MESSAGE> not actually sent by the user"), and so may
/// the message itself (a command's output that quotes one): the block is the first tag that
/// opens a line, up to the last closing tag.
fn system_message_body(content: &str) -> &str {
    const OPEN: &str = "<SYSTEM_MESSAGE>";
    let start = content
        .match_indices(OPEN)
        .find(|(at, _)| *at == 0 || content.as_bytes()[at - 1] == b'\n')
        .or_else(|| content.rmatch_indices(OPEN).next())
        .map_or(0, |(at, _)| at + OPEN.len());
    let body = &content[start..];
    body.rfind("</SYSTEM_MESSAGE>").map_or(body, |end| &body[..end])
}

fn helper_end(id: &str, status: &str, at: Option<f64>) -> EventSeed {
    EventSeed::new(EventKind::HelperEnd {
        task_id: Some(id.into()),
        tool_use_id: None,
        output_file: None,
        status: status.into(),
    })
    .at(at)
}

/// Whether `text` looks like a conversation id (a UUID), not `system` or a task id.
fn is_conversation_id(text: &str) -> bool {
    text.len() == 36 && text.bytes().all(|byte| byte.is_ascii_hexdigit() || byte == b'-')
}

/// The rest of the line that follows `label` in `content`.
fn line_after<'a>(content: &'a str, label: &str) -> Option<&'a str> {
    let rest = &content[content.find(label)? + label.len()..];
    Some(rest.lines().next().unwrap_or_default().trim()).filter(|text| !text.is_empty())
}

/// The `Created At:` / `Completed At:` time a tool result's content opens with.
fn header_time(content: &str, label: &str) -> Option<f64> {
    content.lines().take(3).find_map(|line| line.strip_prefix(label)).and_then(crate::time::parse_rfc3339)
}

/// The quoted string that follows `key` (a JSON key with its colon) in `content`.
fn quoted_after<'a>(content: &'a str, key: &str) -> Option<&'a str> {
    let rest = &content[content.find(key)? + key.len()..];
    let rest = rest.trim_start().strip_prefix('"')?;
    rest.find('"').map(|end| &rest[..end]).filter(|text| !text.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::NOW;
    use crate::{Activity, ChunkCtx, ParseMode, Reason, ReducerOptions, SessionReducer, parse_lines};
    use serde_json::json;
    use std::path::Path;

    const ID: &str = "1ffffb39-4d0b-490a-8ee8-64e9bc36320c";

    fn stamp(ago: f64) -> String {
        crate::testutil::rfc3339(NOW - ago)
    }

    fn user(step: u64, text: &str, ago: f64) -> Value {
        json!({"step_index": step, "source": "USER_EXPLICIT", "type": "USER_INPUT", "status": "DONE",
            "created_at": stamp(ago),
            "content": format!("<USER_REQUEST>\n{text}\n</USER_REQUEST>\n<ADDITIONAL_METADATA>\nThe current local time is: x.\n</ADDITIONAL_METADATA>")})
    }

    fn planner(step: u64, text: &str, calls: Value, ago: f64) -> Value {
        let mut record = json!({"step_index": step, "source": "MODEL", "type": "PLANNER_RESPONSE", "status": "DONE",
            "created_at": stamp(ago), "model": "gemini-3.1-pro-low", "input_tokens": 10, "cache_read_tokens": 2,
            "output_tokens": 5});
        if !text.is_empty() {
            record["content"] = text.into();
        }
        if calls.as_array().is_some_and(|calls| !calls.is_empty()) {
            record["tool_calls"] = calls;
        }
        record
    }

    fn run_command() -> Value {
        json!([{"name": "run_command", "args": {"CommandLine": "\"sleep 20; printf ok\"", "WaitMsBeforeAsync": "10000"}}])
    }

    fn generic(step: u64, status: &str, body: &str, ago: f64) -> Value {
        json!({"step_index": step, "source": "MODEL", "type": "GENERIC", "status": status, "created_at": stamp(ago),
            "content": format!("Created At: {}\nCompleted At: {}\n{body}", stamp(ago), stamp(ago))})
    }

    fn system(step: u64, sender: &str, body: &str, ago: f64) -> Value {
        json!({"step_index": step, "source": "SYSTEM", "type": "SYSTEM_MESSAGE", "status": "DONE",
            "created_at": stamp(ago),
            "content": format!("The following is a <SYSTEM_MESSAGE> not actually sent by the user.\n\n<SYSTEM_MESSAGE>\n[Message] timestamp=x sender={sender} priority=MESSAGE_PRIORITY_HIGH content={body}\n</SYSTEM_MESSAGE>")})
    }

    fn reduce(records: &[Value]) -> SessionReducer {
        let mut reducer = SessionReducer::new(Harness::Antigravity, ReducerOptions::default());
        let text: String = records.iter().map(|record| format!("{record}\n")).collect();
        let path = format!("/h/.gemini/antigravity-cli/brain/{ID}/.system_generated/logs/transcript.jsonl");
        let ctx = ChunkCtx { offset: 0, mtime: Timestamp::from_secs_f64(NOW), path: Path::new(&path) };
        reducer.feed(text.as_bytes(), ctx).unwrap();
        reducer
    }

    fn activity(records: &[Value]) -> (Activity, Reason) {
        let state = reduce(records).state(Timestamp::from_secs_f64(NOW));
        (state.activity, state.reason)
    }

    #[test]
    fn a_plain_turn_thinks_then_is_done_and_keeps_the_typed_prompt() {
        let prompt = user(0, "say hello", 3.0);
        assert_eq!(activity(std::slice::from_ref(&prompt)), (Activity::Thinking, Reason::PromptSent));
        let reducer = reduce(&[prompt, planner(1, "Hello.", json!([]), 2.0)]);
        let state = reducer.state(Timestamp::from_secs_f64(NOW));
        assert_eq!((state.activity, state.reason), (Activity::Done, Reason::TurnEnded));
        assert_eq!(state.meta.title, "say hello");
        assert_eq!(reducer.session_id(), ID, "the conversation id is the folder name");
        assert_eq!(
            (state.usage.input_tokens, state.usage.output_tokens, state.usage.cache_read_input_tokens),
            (Some(10), Some(5), Some(2))
        );
    }

    #[test]
    fn a_tool_runs_until_its_result_row_and_arguments_are_decoded() {
        let records = [user(0, "go", 9.0), planner(1, "Running.", run_command(), 8.0)];
        assert_eq!(activity(&records), (Activity::RunningTool, Reason::ToolCallPending));
        let text = format!("{}\n", records[1]);
        let events: Vec<_> = parse_lines(Harness::Antigravity, text.as_bytes(), ParseMode::Full).collect();
        let call = events.iter().find(|event| event.kind_name() == "tool_call").unwrap();
        let EventKind::ToolCall { input, kind, call_id, activity_line, .. } = &call.kind else { unreachable!() };
        assert_eq!(input["CommandLine"], "sleep 20; printf ok");
        assert_eq!(input["WaitMsBeforeAsync"], 10000);
        assert_eq!((*kind, call_id.as_deref()), (ToolKind::Shell, Some("step-1-0")));
        assert_eq!(activity_line.as_ref().unwrap().to_string(), "$ sleep 20; printf ok");

        let mut done = records.to_vec();
        done.push(generic(2, "DONE", "Command exited with code 0.", 1.0));
        assert_eq!(activity(&done), (Activity::Thinking, Reason::ToolResultIn));
    }

    #[test]
    fn parallel_calls_stay_pending_until_the_last_result() {
        let calls = json!([
            {"name": "run_command", "args": {"CommandLine": "\"a\""}},
            {"name": "run_command", "args": {"CommandLine": "\"b\""}},
        ]);
        let mut records = vec![user(0, "go", 9.0), planner(1, "", calls, 8.0), generic(2, "DONE", "a", 7.0)];
        assert_eq!(activity(&records).0, Activity::RunningTool);
        records.push(generic(3, "DONE", "b", 6.0));
        assert_eq!(activity(&records).0, Activity::Thinking);
    }

    #[test]
    fn esc_during_a_tool_and_a_declined_prompt_are_interruptions() {
        let open = [user(0, "go", 9.0), planner(1, "", run_command(), 8.0)];
        let mut canceled = open.to_vec();
        canceled.push(generic(2, "CANCELED", "Step was canceled", 5.0));
        assert_eq!(activity(&canceled), (Activity::Interrupted, Reason::Interrupted));

        let mut denied = open.to_vec();
        let mut row = generic(2, "ERROR", "Encountered error in step execution", 5.0);
        row["error"] = "permission check failed for command \"x\": user denied permission to run command".into();
        denied.push(row);
        assert_eq!(activity(&denied), (Activity::Interrupted, Reason::Interrupted));

        // Any other failed tool goes back to the model.
        let mut failed = open.to_vec();
        let mut row = generic(2, "ERROR", "Encountered error in step execution", 5.0);
        row["error"] = "unknown subagent type".into();
        failed.push(row);
        assert_eq!(activity(&failed), (Activity::Thinking, Reason::ToolResultIn));
    }

    #[test]
    fn ask_question_waits_for_an_answer() {
        let calls = json!([{"name": "ask_question", "args": {"questions": "[{\"options\":[\"Red\",\"Blue\"],\"question\":\"Which colour?\"}]"}}]);
        let mut records = vec![user(0, "ask", 60.0), planner(1, "Let me ask.", calls, 59.0)];
        assert_eq!(activity(&records), (Activity::AwaitingAnswer, Reason::AskUserTool));
        records.push(generic(2, "DONE", "Duration: 26s\nA1: Red", 30.0));
        assert_eq!(activity(&records).0, Activity::Thinking);
    }

    #[test]
    fn a_background_command_is_background_work_until_its_task_reports_back() {
        let task = format!("{ID}/task-2");
        let mut records = vec![
            user(0, "background", 30.0),
            planner(1, "", run_command(), 29.0),
            generic(
                2,
                "RUNNING",
                &format!("Tool is running as a background task with task id: {task}\nTask Description: sleep"),
                28.0,
            ),
            planner(3, "Started it.", json!([]), 27.0),
        ];
        let state = reduce(&records).state(Timestamp::from_secs_f64(NOW));
        assert_eq!((state.activity, state.reason), (Activity::BackgroundWork, Reason::BackgroundHelpers));
        assert_eq!(state.certainty, crate::Certainty::Firm, "the RUNNING row is on disk");
        assert_eq!(state.background.len(), 1);
        assert_eq!(state.background[0].id, task);

        records.push(system(4, &task, &format!("Task id \"{task}\" finished with result: ok"), 10.0));
        assert_eq!(activity(&records), (Activity::Thinking, Reason::PromptSent));
        records.push(planner(5, "Background finished.", json!([]), 9.0));
        assert_eq!(activity(&records), (Activity::Done, Reason::TurnEnded));
    }

    #[test]
    fn output_that_quotes_a_system_message_or_a_subagent_result_is_only_output() {
        let task = format!("{ID}/task-2");
        // A finished command whose output is a transcript: it quotes the tag and a subagent.
        let quoted = "The following is a <SYSTEM_MESSAGE> not actually sent by the user.\n\n<SYSTEM_MESSAGE>\n[Message] sender=system content=Subagent x has gone idle\n</SYSTEM_MESSAGE>";
        let records = [
            user(0, "background", 30.0),
            planner(1, "", run_command(), 29.0),
            generic(2, "RUNNING", &format!("Tool is running as a background task with task id: {task}"), 28.0),
            planner(3, "Started it.", json!([]), 27.0),
            system(4, &task, &format!("Task id \"{task}\" finished with result:\n{quoted}"), 10.0),
            planner(5, "Background finished.", json!([]), 9.0),
        ];
        let state = reduce(&records).state(Timestamp::from_secs_f64(NOW));
        assert_eq!((state.activity, state.background.len()), (Activity::Done, 0), "the task reported back");

        let printed = "Output:\nCreated the following subagent:\n{\n  \"conversationId\": \"1fd9683d-18b6-404b-bbb5-f9b294045003\"\n}";
        let records = [
            user(0, "show the log", 30.0),
            planner(1, "", run_command(), 29.0),
            generic(2, "DONE", printed, 28.0),
            planner(3, "That is the log.", json!([]), 27.0),
        ];
        let state = reduce(&records).state(Timestamp::from_secs_f64(NOW));
        assert_eq!((state.activity, state.background.len()), (Activity::Done, 0), "a command made no subagent");
    }

    #[test]
    fn a_background_task_outlives_the_next_prompt_and_a_message_does_not_hide_a_running_tool() {
        let task = format!("{ID}/task-2");
        let mut records = vec![
            user(0, "background", 60.0),
            planner(1, "", run_command(), 59.0),
            generic(2, "RUNNING", &format!("Tool is running as a background task with task id: {task}"), 58.0),
            planner(3, "Started it.", json!([]), 57.0),
            user(4, "say more", 30.0),
            planner(5, "More.", json!([]), 29.0),
        ];
        let state = reduce(&records).state(Timestamp::from_secs_f64(NOW));
        assert_eq!(state.activity, Activity::BackgroundWork);
        assert_eq!(state.background.len(), 1, "the task is still listed after a new prompt");
        assert_eq!(state.background[0].id, task);

        // Its report arrives while another tool of a new turn is still out.
        records.push(user(6, "run another", 9.0));
        records.push(planner(7, "", run_command(), 8.0));
        records.push(system(8, &task, &format!("Task id \"{task}\" finished with result: ok"), 7.0));
        assert_eq!(activity(&records), (Activity::RunningTool, Reason::ToolCallPending));
    }

    #[test]
    fn an_argument_cut_inside_a_surrogate_pair_is_still_read() {
        assert_eq!(decode_arg(r#""say \ud83d\ude0"#), Some(json!("say ")));
        assert_eq!(decode_arg(r#""say \ud83d\u"#), Some(json!("say ")));
    }

    #[test]
    fn a_subagent_is_background_work_until_it_goes_idle() {
        let child = "1fd9683d-18b6-404b-bbb5-f9b294045003";
        let calls = json!([{"name": "invoke_subagent", "args": {"Prompt": "\"run it\"", "TypeName": "\"self\""}}]);
        let created = format!(
            "Created the following subagent:\n{{\n  \"conversationId\": \"{child}\",\n  \"logAbsoluteUri\": \"file:///x\"\n}}"
        );
        let mut records = vec![
            user(0, "use a subagent", 30.0),
            planner(1, "", calls, 29.0),
            generic(2, "DONE", &created, 28.0),
            planner(3, "Parent says something.", json!([]), 27.0),
        ];
        let state = reduce(&records).state(Timestamp::from_secs_f64(NOW));
        assert_eq!(state.activity, Activity::BackgroundWork);
        assert_eq!(state.background[0].id, child);
        records.push(system(4, "system", &format!("Subagent {child} has gone idle. This was its response: ok"), 9.0));
        records.push(planner(5, "Parent says more.", json!([]), 8.0));
        assert_eq!(activity(&records), (Activity::Done, Reason::TurnEnded));

        // The subagent's own conversation opens with the parent's prompt, and says whose it is.
        let reducer = reduce(&[system(0, ID, "run it", 20.0)]);
        assert_eq!(reducer.subagent_of(), Some(ID));
        assert_eq!(reducer.state(Timestamp::from_secs_f64(NOW)).activity, Activity::Thinking);
        assert_eq!(reduce(&records).subagent_of(), None);
    }

    #[test]
    fn a_timer_is_a_pending_wakeup_until_it_fires() {
        let task = format!("{ID}/task-2");
        let calls =
            json!([{"name": "schedule", "args": {"DurationSeconds": "8", "Prompt": "\"timer fired: say done\""}}]);
        let mut records = vec![
            user(0, "set a timer", 30.0),
            planner(1, "", calls, 29.0),
            generic(
                2,
                "RUNNING",
                &format!("Tool is running as a background task with task id: {task}\nTask Description: Timer: 8s"),
                29.0,
            ),
            planner(3, "Timer armed.", json!([]), 28.0),
        ];
        let state = reduce(&records).state(Timestamp::from_secs_f64(NOW));
        assert_eq!(state.activity, Activity::Done, "a timer is not background work");
        assert_eq!(state.pending_wakeups.len(), 1);
        assert_eq!(state.pending_wakeups[0].kind, WakeupKind::Loop);
        assert_eq!(state.pending_wakeups[0].due_at, Some(Timestamp::from_secs_f64(NOW - 29.0 + 8.0)));
        records.push(system(4, &task, "timer fired: say done", 21.0));
        let state = reduce(&records).state(Timestamp::from_secs_f64(NOW));
        assert_eq!((state.activity, state.pending_wakeups.len()), (Activity::Thinking, 0));
    }

    #[test]
    fn api_errors_are_errors_and_a_429_is_a_usage_limit_with_its_reset() {
        let error = |text: &str, code: u64| {
            json!({"step_index": 1, "source": "SYSTEM", "type": "ERROR_MESSAGE", "status": "DONE",
                "error": text, "error_code": code, "created_at": stamp(2.0)})
        };
        let quota = "API error (attempt 8): Error 429, Message: You exceeded your current quota. Quota will reset at 2026-12-20T03:50:00Z., Status: RESOURCE_EXHAUSTED, Details: []";
        let state = reduce(&[user(0, "hi", 3.0), error(quota, 429)]).state(Timestamp::from_secs_f64(NOW));
        assert_eq!((state.activity, state.stop_reason), (Activity::Errored, Some(StopReason::UsageLimit)));
        assert_eq!(state.resets_at, Timestamp::parse_rfc3339("2026-12-20T03:50:00Z"));
        assert_eq!(state.error.as_deref(), Some(quota));

        let overloaded = "API error (attempt 1): Error 503, Message: overloaded, Status: UNAVAILABLE, Details: []";
        let state = reduce(&[user(0, "hi", 3.0), error(overloaded, 503)]).state(Timestamp::from_secs_f64(NOW));
        assert_eq!((state.activity, state.stop_reason), (Activity::Errored, None));
        // A retry that gets through puts the session back to work.
        let records = [user(0, "hi", 3.0), error(overloaded, 503), planner(2, "Hello.", json!([]), 1.0)];
        assert_eq!(activity(&records).0, Activity::Done);
    }

    #[test]
    fn a_restart_notice_ends_what_was_in_the_background() {
        let task = format!("{ID}/task-2");
        let records = [
            user(0, "background", 30.0),
            planner(1, "", run_command(), 29.0),
            generic(2, "RUNNING", &format!("Tool is running as a background task with task id: {task}"), 28.0),
            planner(3, "Started it.", json!([]), 27.0),
            user(4, "say more", 9.0),
            system(
                5,
                "system",
                "[Notice] All your subagents and background tasks have been stopped due to server restart.",
                9.0,
            ),
            planner(6, "More.", json!([]), 8.0),
        ];
        let state = reduce(&records).state(Timestamp::from_secs_f64(NOW));
        assert_eq!((state.activity, state.background.len()), (Activity::Done, 0));
    }

    #[test]
    fn unknown_step_types_and_statuses_are_kept_as_unknown() {
        for record in [
            json!({"step_index": 0, "source": "SYSTEM", "type": "CHECKPOINT", "status": "DONE"}),
            json!({"step_index": 0, "source": "MODEL", "type": "GENERIC", "status": "WAITING"}),
        ] {
            let text = format!("{record}\n");
            let events: Vec<_> = parse_lines(Harness::Antigravity, text.as_bytes(), ParseMode::Full).collect();
            assert_eq!(events.len(), 1);
            assert_eq!(events[0].kind_name(), "unknown", "{record}");
        }
    }

    #[test]
    fn lean_mode_reads_long_lines_as_full_mode_does() {
        let big = "x".repeat(40 << 10);
        let long_command = serde_json::to_string(&format!("printf start; echo \"{big}\"")).unwrap();
        let records = [
            user(0, &format!("first line of a long prompt\n{big}"), 9.0),
            planner(
                1,
                &big,
                json!([{"name": "run_command", "args": {"CommandLine": long_command, "WaitMsBeforeAsync": "10000"}}]),
                8.0,
            ),
            generic(2, "DONE", &big, 7.0),
            planner(3, "", json!([{"name": "run_command", "args": {"CommandLine": "\"sleep 9\""}}]), 6.0),
            generic(
                4,
                "RUNNING",
                &format!("Tool is running as a background task with task id: {ID}/task-4\n{big}"),
                5.0,
            ),
            planner(5, "Started.", json!([]), 4.0),
            system(6, &format!("{ID}/task-4"), &format!("Task id \"{ID}/task-4\" finished with result:\n{big}"), 3.0),
            planner(7, &big, json!([]), 2.0),
        ];
        let text: String = records.iter().map(|record| format!("{record}\n")).collect();
        let path = format!("/h/.gemini/antigravity-cli/brain/{ID}/.system_generated/logs/transcript.jsonl");
        let states: Vec<_> = [ParseMode::Lean, ParseMode::Full]
            .into_iter()
            .map(|mode| {
                let mut states = Vec::new();
                let mut reducer =
                    SessionReducer::new(Harness::Antigravity, ReducerOptions { mode, ..Default::default() });
                let mut offset = 0;
                for line in text.split_inclusive('\n') {
                    let ctx = ChunkCtx { offset, mtime: Timestamp::from_secs_f64(NOW), path: Path::new(&path) };
                    reducer.feed(line.as_bytes(), ctx).unwrap();
                    offset += line.len() as u64;
                    let state = reducer.state(Timestamp::from_secs_f64(NOW));
                    states.push((state.activity, state.reason, state.background.len(), state.diagnostics.unparsed));
                }
                (states, reducer.state(Timestamp::from_secs_f64(NOW)))
            })
            .collect();
        assert_eq!(states[0].0, states[1].0, "lean and full agree after every line");
        let (lean, full) = (&states[0].1, &states[1].1);
        assert_eq!((lean.activity, lean.reason), (Activity::Done, Reason::TurnEnded));
        assert_eq!(lean.meta.title, full.meta.title);
        assert_eq!(lean.meta.title, "first line of a long prompt");
        assert_eq!(lean.usage, full.usage);
        assert!(lean.background.is_empty(), "the cut task report still ends its task");
        // The cut command is still a command, not a JSON fragment.
        let command = parse_lines(Harness::Antigravity, text.as_bytes(), ParseMode::Lean)
            .find_map(|event| match &event.kind {
                EventKind::ToolCall { input, .. } => input["CommandLine"].as_str().map(str::to_string),
                _ => None,
            })
            .expect("a tool call");
        assert!(command.starts_with("printf start; echo"), "{}", &command[..40]);
    }
}

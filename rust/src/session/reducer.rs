use std::collections::{HashMap, HashSet};

use serde::{
    Deserialize, Serialize,
    de::{self, MapAccess, SeqAccess, Visitor},
};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

pub type JsonObject = Map<String, Value>;

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn sha256_digest(bytes: &[u8]) -> String {
    format!("sha256:{}", sha256_hex(bytes))
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionUsage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionHeader {
    pub id: String,
    pub created_at: u64,
    pub cwd: String,
    pub provider: String,
    pub model: String,
    pub environment_identity: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConfigurationTool {
    pub name: String,
    pub definition_digest: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ConfigurationSnapshot {
    pub model: String,
    pub system_prompt_digest: String,
    pub tools: Vec<ConfigurationTool>,
    pub adapter_identity: String,
    pub routing_identity: String,
    pub output_options_digest: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct StepState {
    pub operation_id: String,
    pub step_id: String,
    pub attempt_id: String,
    pub attempt: u64,
    pub step_kind: String,
    pub status: String,
    pub context_through_entry_id: String,
    pub configuration_snapshot: ConfigurationSnapshot,
    pub configuration_digest: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub settled_entry_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ToolCallState {
    pub operation_id: String,
    pub tool_started_id: String,
    pub step_id: String,
    pub assistant_entry_id: String,
    pub tool_index: u64,
    pub tool_call_id: String,
    pub tool_name: String,
    pub arguments: JsonObject,
    pub replay: String,
    pub replay_key: String,
    pub environment_identity: String,
    pub result_entry_id: String,
    pub status: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum OperationState {
    Idle,
    Run {
        #[serde(rename = "operationId")]
        operation_id: String,
        #[serde(rename = "inputEntryId")]
        input_entry_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        step: Option<StepState>,
        #[serde(rename = "toolCalls")]
        tool_calls: Vec<ToolCallState>,
        #[serde(rename = "abortRequested")]
        abort_requested: bool,
    },
    Compaction {
        #[serde(rename = "operationId")]
        operation_id: String,
        #[serde(rename = "inputThroughEntryId")]
        input_through_entry_id: String,
        #[serde(rename = "resultEntryId")]
        result_entry_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        step: Option<StepState>,
        #[serde(rename = "abortRequested")]
        abort_requested: bool,
    },
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionState {
    pub header: SessionHeader,
    pub transcript: Vec<Value>,
    pub active_context: Vec<Value>,
    #[serde(skip_serializing)]
    pub active_context_through_entry_id: Option<String>,
    pub usage: SessionUsage,
    pub operation: OperationState,
    pub repaired_length: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CorruptionCode {
    InvalidUtf8,
    MissingHeader,
    InvalidHeader,
    UnsupportedVersion,
    BlankLine,
    CrlfNotAllowed,
    MalformedJson,
    EmptyTransaction,
    InvalidFact,
    SeqMismatch,
    DuplicateId,
    InvalidReference,
    InvalidTransition,
    InvalidTranscript,
}

impl CorruptionCode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::InvalidUtf8 => "INVALID_UTF8",
            Self::MissingHeader => "MISSING_HEADER",
            Self::InvalidHeader => "INVALID_HEADER",
            Self::UnsupportedVersion => "UNSUPPORTED_VERSION",
            Self::BlankLine => "BLANK_LINE",
            Self::CrlfNotAllowed => "CRLF_NOT_ALLOWED",
            Self::MalformedJson => "MALFORMED_JSON",
            Self::EmptyTransaction => "EMPTY_TRANSACTION",
            Self::InvalidFact => "INVALID_FACT",
            Self::SeqMismatch => "SEQ_MISMATCH",
            Self::DuplicateId => "DUPLICATE_ID",
            Self::InvalidReference => "INVALID_REFERENCE",
            Self::InvalidTransition => "INVALID_TRANSITION",
            Self::InvalidTranscript => "INVALID_TRANSCRIPT",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionCorruption {
    pub code: CorruptionCode,
    pub line: usize,
    pub seq: Option<u64>,
}

impl std::fmt::Display for SessionCorruption {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} at line {}", self.code.as_str(), self.line)
    }
}

impl std::error::Error for SessionCorruption {}

type Result<T> = std::result::Result<T, SessionCorruption>;

#[derive(Debug, Clone)]
struct EntryInfo {
    entry: JsonObject,
    operation_id: Option<String>,
    step_id: Option<String>,
    attempt_id: Option<String>,
}

#[derive(Debug, Clone)]
struct AttemptInfo {
    operation_id: String,
    step_id: String,
    attempt_id: String,
    attempt: u64,
    kind: String,
    context_through_entry_id: String,
    closed: bool,
    failed: bool,
    settled_entry_id: Option<String>,
    configuration_snapshot: ConfigurationSnapshot,
    configuration_digest: String,
}

#[derive(Debug, Clone)]
struct OperationInfo {
    kind: String,
    finished: bool,
    result_entry_id: Option<String>,
    latest_step_id: Option<String>,
}

struct InternalState {
    public: SessionState,
    next_seq: u64,
    ids: HashSet<String>,
    reserved_ids: HashMap<String, String>,
    entries: HashMap<String, EntryInfo>,
    entry_order: Vec<String>,
    operations: HashMap<String, OperationInfo>,
    attempts: HashMap<String, AttemptInfo>,
    steps: HashMap<String, Vec<AttemptInfo>>,
    tools: HashMap<String, ToolCallState>,
    tool_pairs: HashSet<String>,
    active_context_through_entry_id: Option<String>,
}

fn fail<T>(code: CorruptionCode, line: usize, seq: Option<u64>) -> Result<T> {
    Err(SessionCorruption { code, line, seq })
}

fn invalid_fact(line: usize, seq: u64) -> SessionCorruption {
    SessionCorruption {
        code: CorruptionCode::InvalidFact,
        line,
        seq: Some(seq),
    }
}

fn object(value: &Value, invalid: SessionCorruption) -> Result<JsonObject> {
    value.as_object().cloned().ok_or(invalid)
}

fn exact(value: &JsonObject, keys: &[&str], invalid: SessionCorruption) -> Result<()> {
    if value.keys().any(|key| !keys.contains(&key.as_str())) {
        return Err(invalid);
    }
    Ok(())
}

fn string(value: Option<&Value>, invalid: SessionCorruption) -> Result<String> {
    value
        .and_then(Value::as_str)
        .filter(|v| !v.is_empty())
        .map(str::to_owned)
        .ok_or(invalid)
}

fn safe_integer(value: Option<&Value>, invalid: SessionCorruption, minimum: u64) -> Result<u64> {
    value
        .and_then(Value::as_u64)
        .filter(|n| (minimum..=9_007_199_254_740_991).contains(n))
        .ok_or(invalid)
}

fn valid_uuid7(value: &str) -> bool {
    let bytes = value.as_bytes();
    value.len() == 36
        && [8, 13, 18, 23].iter().all(|index| bytes[*index] == b'-')
        && bytes[14] == b'7'
        && matches!(bytes[19], b'8' | b'9' | b'a' | b'b')
        && bytes.iter().enumerate().all(|(index, byte)| {
            [8, 13, 18, 23].contains(&index)
                || byte.is_ascii_digit()
                || (b'a'..=b'f').contains(byte)
        })
}

fn id(value: Option<&Value>, invalid: SessionCorruption) -> Result<String> {
    value
        .and_then(Value::as_str)
        .filter(|s| valid_uuid7(s))
        .map(str::to_owned)
        .ok_or(invalid)
}

fn valid_digest(value: &str) -> bool {
    value.len() == 71
        && value.starts_with("sha256:")
        && value[7..]
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn parse_message(value: &Value, line: usize, seq: u64) -> Result<Value> {
    let invalid = invalid_fact(line, seq);
    let message = object(value, invalid)?;
    match message.get("role").and_then(Value::as_str) {
        Some("user") => {
            exact(&message, &["role", "content"], invalid)?;
            string(message.get("content"), invalid)?;
        }
        Some("tool") => {
            exact(&message, &["role", "content", "tool_call_id"], invalid)?;
            if !message.get("content").is_some_and(Value::is_string) {
                return Err(invalid);
            }
            string(message.get("tool_call_id"), invalid)?;
        }
        Some("assistant") => {
            exact(&message, &["role", "content", "tool_calls"], invalid)?;
            if !matches!(message.get("content"), Some(Value::String(_) | Value::Null)) {
                return Err(invalid);
            }
            if let Some(calls) = message.get("tool_calls") {
                let calls = calls
                    .as_array()
                    .filter(|calls| !calls.is_empty())
                    .ok_or(invalid)?;
                let mut ids = HashSet::new();
                for raw in calls {
                    let call = object(raw, invalid)?;
                    exact(&call, &["id", "type", "function"], invalid)?;
                    let call_id = string(call.get("id"), invalid)?;
                    if !ids.insert(call_id)
                        || call.get("type") != Some(&Value::String("function".into()))
                    {
                        return fail(CorruptionCode::InvalidTranscript, line, Some(seq));
                    }
                    let function = object(call.get("function").unwrap_or(&Value::Null), invalid)?;
                    exact(&function, &["name", "arguments"], invalid)?;
                    string(function.get("name"), invalid)?;
                    if !function.get("arguments").is_some_and(Value::is_string) {
                        return Err(invalid);
                    }
                }
            }
        }
        _ => return Err(invalid),
    }
    Ok(Value::Object(message))
}

fn reserve(
    state: &mut InternalState,
    value: Option<&Value>,
    line: usize,
    seq: u64,
    kind: &str,
) -> Result<String> {
    let invalid = invalid_fact(line, seq);
    let key = id(value, invalid)?;
    if state.ids.contains(&key) || state.reserved_ids.contains_key(&key) {
        return fail(CorruptionCode::DuplicateId, line, Some(seq));
    }
    state.reserved_ids.insert(key.clone(), kind.to_string());
    Ok(key)
}

pub(super) fn digest(value: &Value) -> String {
    sha256_digest(value.to_string().as_bytes())
}

fn configuration(value: &Value, invalid: SessionCorruption) -> Result<ConfigurationSnapshot> {
    let tools = value
        .get("tools")
        .and_then(Value::as_array)
        .ok_or(invalid)?;
    if !tools.iter().all(Value::is_object) {
        return Err(invalid);
    }
    let snapshot = ConfigurationSnapshot::deserialize(value).map_err(|_| invalid)?;
    if snapshot.model.is_empty()
        || snapshot.adapter_identity.is_empty()
        || snapshot.routing_identity.is_empty()
        || !valid_digest(&snapshot.system_prompt_digest)
        || !valid_digest(&snapshot.output_options_digest)
    {
        return Err(invalid);
    }
    let mut names = HashSet::new();
    for tool in &snapshot.tools {
        if tool.name.is_empty()
            || !names.insert(&tool.name)
            || !valid_digest(&tool.definition_digest)
        {
            return Err(invalid);
        }
    }
    Ok(snapshot)
}

fn operation(
    state: &InternalState,
    operation_id: Option<&Value>,
    line: usize,
    seq: u64,
) -> Result<(String, OperationInfo)> {
    let invalid = invalid_fact(line, seq);
    let key = id(operation_id, invalid)?;
    let found = state
        .operations
        .get(&key)
        .cloned()
        .ok_or(SessionCorruption {
            code: CorruptionCode::InvalidReference,
            line,
            seq: Some(seq),
        })?;
    if found.finished {
        return fail(CorruptionCode::InvalidTransition, line, Some(seq));
    }
    Ok((key, found))
}

fn operation_step_mut(operation: &mut OperationState) -> Option<&mut Option<StepState>> {
    match operation {
        OperationState::Run { step, .. } | OperationState::Compaction { step, .. } => Some(step),
        OperationState::Idle => None,
    }
}

fn operation_id(operation: &OperationState) -> Option<&str> {
    match operation {
        OperationState::Run { operation_id, .. }
        | OperationState::Compaction { operation_id, .. } => Some(operation_id),
        OperationState::Idle => None,
    }
}

pub const SYNTHETIC_INVALID_ARGUMENTS: &str =
    "Error: Tool arguments were invalid; the tool was not executed.";
pub const SYNTHETIC_UNKNOWN_TOOL: &str = "Error: Unknown tool; the tool was not executed.";
pub const SYNTHETIC_TRUNCATED: &str = "Error: Tool call arguments were truncated by the model token limit; the tool was not executed.";
pub const SYNTHETIC_ABORTED: &str = "Operation aborted before execution.";
pub const SYNTHETIC_INTERRUPTED: &str =
    "Operation interrupted after execution status became unknown; the tool was not replayed.";

pub(crate) fn synthetic_content(reason: &str) -> Option<&'static str> {
    match reason {
        "invalidArguments" => Some(SYNTHETIC_INVALID_ARGUMENTS),
        "unknownTool" => Some(SYNTHETIC_UNKNOWN_TOOL),
        "truncated" => Some(SYNTHETIC_TRUNCATED),
        "aborted" => Some(SYNTHETIC_ABORTED),
        "interrupted" => Some(SYNTHETIC_INTERRUPTED),
        _ => None,
    }
}

fn source_digest(state: &InternalState, input_id: &str) -> Result<String> {
    let mut source = Vec::new();
    for source_id in &state.entry_order {
        let entry = &state.entries[source_id].entry;
        if entry.get("type").and_then(Value::as_str) == Some("message") {
            source
                .push(serde_json::json!({"sourceEntryId": source_id, "message": entry["message"]}));
        }
        if source_id == input_id {
            break;
        }
    }
    Ok(digest(&Value::Array(source)))
}

fn validate_synthetic_content(reason: &str, content: &str, line: usize, seq: u64) -> Result<()> {
    if synthetic_content(reason) != Some(content) {
        return fail(CorruptionCode::InvalidTranscript, line, Some(seq));
    }
    Ok(())
}

fn apply_entry(
    state: &mut InternalState,
    fact: &JsonObject,
    line: usize,
    seq: u64,
    fact_id: &str,
) -> Result<()> {
    let invalid = invalid_fact(line, seq);
    exact(fact, &["kind", "seq", "id", "timestamp", "entry"], invalid)?;
    let entry = object(fact.get("entry").unwrap_or(&Value::Null), invalid)?;
    match entry.get("type").and_then(Value::as_str) {
        Some("message") => apply_message_entry(state, entry, line, seq, fact_id),
        Some("compaction") => apply_compaction_entry(state, entry, line, seq, fact_id),
        _ => Err(invalid),
    }
}

fn apply_message_entry(
    state: &mut InternalState,
    entry: JsonObject,
    line: usize,
    seq: u64,
    fact_id: &str,
) -> Result<()> {
    let invalid = invalid_fact(line, seq);
    let message = parse_message(entry.get("message").unwrap_or(&Value::Null), line, seq)?;
    let role = message
        .get("role")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let mut info = EntryInfo {
        entry: entry.clone(),
        operation_id: None,
        step_id: None,
        attempt_id: None,
    };
    if role == "user" {
        if state.reserved_ids.contains_key(fact_id) {
            return fail(CorruptionCode::DuplicateId, line, Some(seq));
        }
        exact(&entry, &["type", "message"], invalid)?;
    } else if role == "assistant" {
        if state.reserved_ids.contains_key(fact_id) {
            return fail(CorruptionCode::DuplicateId, line, Some(seq));
        }
        exact(
            &entry,
            &["type", "stepId", "attemptId", "stopReason", "message"],
            invalid,
        )?;
        let step_id = id(entry.get("stepId"), invalid)?;
        let attempt_id = id(entry.get("attemptId"), invalid)?;
        let stop = string(entry.get("stopReason"), invalid)?;
        if !matches!(stop.as_str(), "stop" | "toolUse" | "length") {
            return Err(invalid);
        }
        let has_calls = message
            .get("tool_calls")
            .and_then(Value::as_array)
            .is_some_and(|calls| !calls.is_empty());
        if (stop == "toolUse" && !has_calls) || (stop == "stop" && has_calls) {
            return fail(CorruptionCode::InvalidTranscript, line, Some(seq));
        }
        let attempt = state
            .attempts
            .get_mut(&attempt_id)
            .ok_or(SessionCorruption {
                code: CorruptionCode::InvalidReference,
                line,
                seq: Some(seq),
            })?;
        if attempt.step_id != step_id || attempt.closed || attempt.kind != "assistant" {
            return fail(CorruptionCode::InvalidReference, line, Some(seq));
        }
        if !matches!(&state.public.operation, OperationState::Run { operation_id, .. } if operation_id == &attempt.operation_id)
        {
            return fail(CorruptionCode::InvalidTransition, line, Some(seq));
        }
        attempt.closed = true;
        attempt.settled_entry_id = Some(fact_id.to_string());
        if let Some(attempts) = state.steps.get_mut(&step_id)
            && let Some(stored) = attempts
                .iter_mut()
                .find(|stored| stored.attempt_id == attempt_id)
        {
            stored.closed = true;
            stored.settled_entry_id = Some(fact_id.to_string());
        }
        if let Some(Some(step)) = operation_step_mut(&mut state.public.operation)
            && step.attempt_id == attempt_id
        {
            step.status = "settled".into();
            step.settled_entry_id = Some(fact_id.to_string());
            step.stop_reason = entry
                .get("stopReason")
                .and_then(Value::as_str)
                .map(str::to_string);
        }
        info.operation_id = Some(attempt.operation_id.clone());
        info.step_id = Some(step_id);
        info.attempt_id = Some(attempt_id);
    } else {
        let pre_execution =
            entry.contains_key("assistantEntryId") || entry.contains_key("toolIndex");
        let keys: &[&str] = if pre_execution {
            &[
                "type",
                "stepId",
                "assistantEntryId",
                "toolIndex",
                "message",
                "toolName",
                "result",
            ]
        } else {
            &[
                "type",
                "stepId",
                "message",
                "toolName",
                "toolStartedId",
                "result",
            ]
        };
        exact(&entry, keys, invalid)?;
        let step_id = id(entry.get("stepId"), invalid)?;
        let tool_name = string(entry.get("toolName"), invalid)?;
        let result = object(entry.get("result").unwrap_or(&Value::Null), invalid)?;
        exact(&result, &["type", "reason"], invalid)?;
        if pre_execution {
            let reason = string(result.get("reason"), invalid)?;
            if result.get("type").and_then(Value::as_str) != Some("synthetic")
                || !matches!(
                    reason.as_str(),
                    "invalidArguments" | "unknownTool" | "truncated" | "aborted"
                )
            {
                return Err(invalid);
            }
            let assistant_id = id(entry.get("assistantEntryId"), invalid)?;
            let tool_index = safe_integer(entry.get("toolIndex"), invalid, 0)?;
            let assistant_info = state.entries.get(&assistant_id).ok_or(SessionCorruption {
                code: CorruptionCode::InvalidReference,
                line,
                seq: Some(seq),
            })?;
            if assistant_info.step_id.as_deref() != Some(&step_id)
                || !matches!(&state.public.operation, OperationState::Run { operation_id, .. } if assistant_info.operation_id.as_deref() == Some(operation_id))
            {
                return fail(CorruptionCode::InvalidReference, line, Some(seq));
            }
            let assistant = parse_message(assistant_info.entry.get("message").unwrap(), line, seq)?;
            let call = assistant
                .get("tool_calls")
                .and_then(Value::as_array)
                .and_then(|calls| calls.get(tool_index as usize));
            if call.and_then(|call| call.get("id")).and_then(Value::as_str)
                != message.get("tool_call_id").and_then(Value::as_str)
                || call
                    .and_then(|call| call.pointer("/function/name"))
                    .and_then(Value::as_str)
                    != Some(&tool_name)
            {
                return fail(CorruptionCode::InvalidReference, line, Some(seq));
            }
            let pair = format!("{assistant_id}:{tool_index}");
            if !state.tool_pairs.insert(pair) {
                return fail(CorruptionCode::InvalidTransition, line, Some(seq));
            }
            validate_synthetic_content(
                &reason,
                message
                    .get("content")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
                line,
                seq,
            )?;
            info.operation_id = assistant_info.operation_id.clone();
            info.step_id = Some(step_id);
        } else {
            if state.reserved_ids.get(fact_id).map(String::as_str) != Some("toolResult") {
                return fail(CorruptionCode::InvalidReference, line, Some(seq));
            }
            let result_type = result.get("type").and_then(Value::as_str);
            if !matches!(result_type, Some("success" | "error" | "synthetic")) {
                return Err(invalid);
            }
            if result_type == Some("synthetic") {
                if result.get("reason").and_then(Value::as_str) != Some("interrupted") {
                    return Err(invalid);
                }
                validate_synthetic_content(
                    "interrupted",
                    message
                        .get("content")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                    line,
                    seq,
                )?;
            } else if result.contains_key("reason") {
                return Err(invalid);
            }
            let started_id = id(entry.get("toolStartedId"), invalid)?;
            let call_id = message
                .get("tool_call_id")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let started = state.tools.get_mut(&started_id).ok_or(SessionCorruption {
                code: CorruptionCode::InvalidReference,
                line,
                seq: Some(seq),
            })?;
            if started.step_id != step_id
                || started.result_entry_id != fact_id
                || started.tool_call_id != call_id
                || started.tool_name != tool_name
                || started.status != "pending"
            {
                return fail(CorruptionCode::InvalidReference, line, Some(seq));
            }
            started.status = "completed".into();
            if let OperationState::Run { tool_calls, .. } = &mut state.public.operation
                && let Some(tool) = tool_calls
                    .iter_mut()
                    .find(|tool| tool.tool_started_id == started_id)
            {
                tool.status = "completed".into();
            }
            state.reserved_ids.remove(fact_id);
            info.operation_id = Some(started.operation_id.clone());
            info.step_id = Some(step_id);
        }
    }
    state.public.transcript.push(message.clone());
    state.public.active_context.push(message);
    state.public.active_context_through_entry_id = Some(fact_id.to_string());
    state.active_context_through_entry_id = Some(fact_id.to_string());
    state.entries.insert(fact_id.to_string(), info);
    state.entry_order.push(fact_id.to_string());
    Ok(())
}

fn apply_compaction_entry(
    state: &mut InternalState,
    entry: JsonObject,
    line: usize,
    seq: u64,
    fact_id: &str,
) -> Result<()> {
    let invalid = invalid_fact(line, seq);
    if state.reserved_ids.get(fact_id).map(String::as_str) != Some("compactionResult") {
        return fail(CorruptionCode::InvalidReference, line, Some(seq));
    }
    exact(
        &entry,
        &[
            "type",
            "operationId",
            "summary",
            "compactedThroughEntryId",
            "retainedTail",
        ],
        invalid,
    )?;
    let (key, found) = operation(state, entry.get("operationId"), line, seq)?;
    if found.kind != "compaction"
        || !matches!(&state.public.operation, OperationState::Compaction { operation_id, result_entry_id, .. } if operation_id == &key && result_entry_id == fact_id)
    {
        return fail(CorruptionCode::InvalidTransition, line, Some(seq));
    }
    let through = id(entry.get("compactedThroughEntryId"), invalid)?;
    let summary = entry
        .get("summary")
        .and_then(Value::as_str)
        .ok_or(invalid)?;
    let input_id = match &state.public.operation {
        OperationState::Compaction {
            input_through_entry_id,
            ..
        } => input_through_entry_id.clone(),
        _ => unreachable!(),
    };
    let boundary = state
        .entry_order
        .iter()
        .position(|item| item == &through)
        .ok_or(SessionCorruption {
            code: CorruptionCode::InvalidReference,
            line,
            seq: Some(seq),
        })?;
    let input_boundary = state
        .entry_order
        .iter()
        .position(|item| item == &input_id)
        .ok_or(SessionCorruption {
            code: CorruptionCode::InvalidReference,
            line,
            seq: Some(seq),
        })?;
    if input_boundary < boundary {
        return fail(CorruptionCode::InvalidReference, line, Some(seq));
    }
    let expected = state.entry_order[boundary + 1..=input_boundary]
        .iter()
        .filter(|entry_id| {
            state.entries.get(*entry_id).is_some_and(|info| {
                info.entry.get("type") == Some(&Value::String("message".into()))
            })
        })
        .cloned()
        .collect::<Vec<_>>();
    let retained = entry
        .get("retainedTail")
        .and_then(Value::as_array)
        .ok_or(invalid)?;
    if retained.len() != expected.len() {
        return fail(CorruptionCode::InvalidReference, line, Some(seq));
    }
    let mut messages = Vec::new();
    for (index, raw) in retained.iter().enumerate() {
        let item = object(raw, invalid)?;
        exact(&item, &["sourceEntryId", "message"], invalid)?;
        let source_id = id(item.get("sourceEntryId"), invalid)?;
        let message = parse_message(item.get("message").unwrap_or(&Value::Null), line, seq)?;
        let source = state.entries.get(&source_id).map(|info| &info.entry);
        if source_id != expected[index]
            || source.and_then(|entry| entry.get("message")) != Some(&message)
        {
            return fail(CorruptionCode::InvalidReference, line, Some(seq));
        }
        messages.push(message);
    }
    validate_transcript(&messages, line, Some(seq))?;
    state.public.active_context = vec![
        serde_json::json!({"role":"user","content":format!("[Compacted history]\n{summary}")}),
    ];
    state.public.active_context.extend(messages);
    state.public.active_context_through_entry_id = Some(input_id.clone());
    state.active_context_through_entry_id = Some(input_id);
    let current_attempt = match &state.public.operation {
        OperationState::Compaction {
            step: Some(step), ..
        } => Some(step.attempt_id.clone()),
        _ => None,
    };
    let attempt_id = current_attempt.ok_or(SessionCorruption {
        code: CorruptionCode::InvalidTransition,
        line,
        seq: Some(seq),
    })?;
    let attempt = state.attempts.get_mut(&attempt_id).unwrap();
    if attempt.closed || attempt.kind != "compaction" {
        return fail(CorruptionCode::InvalidTransition, line, Some(seq));
    }
    attempt.closed = true;
    attempt.settled_entry_id = Some(fact_id.to_string());
    if let Some(Some(step)) = operation_step_mut(&mut state.public.operation) {
        step.status = "settled".into();
        step.settled_entry_id = Some(fact_id.to_string());
    }
    state.reserved_ids.remove(fact_id);
    state.entries.insert(
        fact_id.to_string(),
        EntryInfo {
            entry,
            operation_id: Some(key),
            step_id: Some(attempt.step_id.clone()),
            attempt_id: Some(attempt_id),
        },
    );
    state.entry_order.push(fact_id.to_string());
    Ok(())
}

fn apply_record(
    state: &mut InternalState,
    fact: &JsonObject,
    line: usize,
    seq: u64,
    fact_id: &str,
) -> Result<()> {
    let invalid = invalid_fact(line, seq);
    exact(fact, &["kind", "seq", "id", "timestamp", "record"], invalid)?;
    let record = object(fact.get("record").unwrap_or(&Value::Null), invalid)?;
    match record.get("type").and_then(Value::as_str) {
        Some("runStarted") => apply_run_started(state, &record, line, seq),
        Some("compactionStarted") => apply_compaction_started(state, &record, line, seq),
        Some("stepAttempt") => apply_step_attempt(state, &record, line, seq),
        Some("stepFailed") => apply_step_failed(state, &record, line, seq),
        Some("toolStarted") => apply_tool_started(state, &record, line, seq, fact_id),
        Some("abortRequested") => apply_abort_requested(state, &record, line, seq),
        Some("operationFinished") => apply_operation_finished(state, &record, line, seq),
        _ => Err(invalid),
    }
}

fn apply_run_started(
    state: &mut InternalState,
    record: &JsonObject,
    line: usize,
    seq: u64,
) -> Result<()> {
    let invalid = invalid_fact(line, seq);
    exact(
        record,
        &["type", "operationId", "operationKind", "inputEntryId"],
        invalid,
    )?;
    if record.get("operationKind").and_then(Value::as_str) != Some("run")
        || !matches!(state.public.operation, OperationState::Idle)
    {
        return fail(CorruptionCode::InvalidTransition, line, Some(seq));
    }
    let operation_id = reserve(state, record.get("operationId"), line, seq, "identity")?;
    let input_entry_id = id(record.get("inputEntryId"), invalid)?;
    let input = state.entries.get(&input_entry_id).map(|info| &info.entry);
    if input
        .and_then(|entry| entry.get("type"))
        .and_then(Value::as_str)
        != Some("message")
        || input
            .and_then(|entry| entry.get("message"))
            .and_then(|message| message.get("role"))
            .and_then(Value::as_str)
            != Some("user")
    {
        return fail(CorruptionCode::InvalidReference, line, Some(seq));
    }
    state.operations.insert(
        operation_id.clone(),
        OperationInfo {
            kind: "run".into(),
            finished: false,
            result_entry_id: None,
            latest_step_id: None,
        },
    );
    state.public.operation = OperationState::Run {
        operation_id,
        input_entry_id,
        step: None,
        tool_calls: Vec::new(),
        abort_requested: false,
    };
    Ok(())
}

fn apply_compaction_started(
    state: &mut InternalState,
    record: &JsonObject,
    line: usize,
    seq: u64,
) -> Result<()> {
    let invalid = invalid_fact(line, seq);
    exact(
        record,
        &[
            "type",
            "operationId",
            "operationKind",
            "inputThroughEntryId",
            "resultEntryId",
            "compactedEntryIds",
            "retainedEntryIds",
            "sourceDigest",
        ],
        invalid,
    )?;
    if record.get("operationKind").and_then(Value::as_str) != Some("compaction")
        || !matches!(state.public.operation, OperationState::Idle)
    {
        return fail(CorruptionCode::InvalidTransition, line, Some(seq));
    }
    let operation_id = reserve(state, record.get("operationId"), line, seq, "identity")?;
    let input_id = id(record.get("inputThroughEntryId"), invalid)?;
    let result_id = reserve(
        state,
        record.get("resultEntryId"),
        line,
        seq,
        "compactionResult",
    )?;
    if !state.entries.contains_key(&input_id) {
        return fail(CorruptionCode::InvalidReference, line, Some(seq));
    }
    let source_digest_value = string(record.get("sourceDigest"), invalid)?;
    if !valid_digest(&source_digest_value)
        || source_digest(state, &input_id).ok().as_deref() != Some(&source_digest_value)
    {
        return fail(CorruptionCode::InvalidReference, line, Some(seq));
    }
    state.operations.insert(
        operation_id.clone(),
        OperationInfo {
            kind: "compaction".into(),
            finished: false,
            result_entry_id: Some(result_id.clone()),
            latest_step_id: None,
        },
    );
    state.public.operation = OperationState::Compaction {
        operation_id,
        input_through_entry_id: input_id,
        result_entry_id: result_id,
        step: None,
        abort_requested: false,
    };
    Ok(())
}

fn apply_step_attempt(
    state: &mut InternalState,
    record: &JsonObject,
    line: usize,
    seq: u64,
) -> Result<()> {
    let invalid = invalid_fact(line, seq);
    exact(
        record,
        &[
            "type",
            "operationId",
            "stepId",
            "attemptId",
            "stepKind",
            "attempt",
            "contextThroughEntryId",
            "configurationSnapshot",
            "configurationDigest",
        ],
        invalid,
    )?;
    let (key, found) = operation(state, record.get("operationId"), line, seq)?;
    let attempt = safe_integer(record.get("attempt"), invalid, 1)?;
    let step_id = if attempt == 1 {
        reserve(state, record.get("stepId"), line, seq, "identity")?
    } else {
        id(record.get("stepId"), invalid)?
    };
    let attempt_id = reserve(state, record.get("attemptId"), line, seq, "identity")?;
    let step_kind = string(record.get("stepKind"), invalid)?;
    if attempt > 2 || !matches!(step_kind.as_str(), "assistant" | "compaction") {
        return Err(invalid);
    }
    if step_kind != found.kind.replace("run", "assistant") {
        return fail(CorruptionCode::InvalidTransition, line, Some(seq));
    }
    let context_id = id(record.get("contextThroughEntryId"), invalid)?;
    if !state.entries.contains_key(&context_id) {
        return fail(CorruptionCode::InvalidReference, line, Some(seq));
    }
    if attempt == 1 && state.active_context_through_entry_id.as_deref() != Some(&context_id) {
        return fail(CorruptionCode::InvalidTransition, line, Some(seq));
    }
    let raw = record.get("configurationSnapshot").ok_or(invalid)?;
    let snapshot = configuration(raw, invalid)?;
    let expected_digest = digest(raw);
    let digest = string(record.get("configurationDigest"), invalid)?;
    if digest != expected_digest {
        return Err(invalid);
    }
    let prior = state.steps.get(&step_id).cloned().unwrap_or_default();
    let active_step = match &state.public.operation {
        OperationState::Run { step, .. } | OperationState::Compaction { step, .. } => step.clone(),
        OperationState::Idle => None,
    };
    if attempt == 1 {
        if !prior.is_empty()
            || active_step
                .as_ref()
                .is_some_and(|step| step.status != "settled")
        {
            return fail(CorruptionCode::InvalidTransition, line, Some(seq));
        }
        if active_step.is_some() {
            let previous = active_step
                .as_ref()
                .and_then(|step| state.attempts.get(&step.attempt_id));
            let settled = previous
                .and_then(|attempt| attempt.settled_entry_id.as_ref())
                .and_then(|entry_id| state.entries.get(entry_id));
            let pending = matches!(&state.public.operation, OperationState::Run { tool_calls, .. } if tool_calls.iter().any(|tool| tool.status == "pending"));
            if found.kind != "run"
                || settled
                    .and_then(|info| info.entry.get("stopReason"))
                    .and_then(Value::as_str)
                    != Some("toolUse")
                || pending
            {
                return fail(CorruptionCode::InvalidTransition, line, Some(seq));
            }
        }
    } else {
        if prior.len() != 1
            || prior[0].attempt != 1
            || prior[0].closed
            || prior[0].failed
            || prior[0].kind != step_kind
            || prior[0].operation_id != key
            || prior[0].context_through_entry_id != context_id
            || prior[0].configuration_digest != digest
        {
            return fail(CorruptionCode::InvalidTransition, line, Some(seq));
        }
        state.attempts.get_mut(&prior[0].attempt_id).unwrap().closed = true;
    }
    let info = AttemptInfo {
        operation_id: key.clone(),
        step_id: step_id.clone(),
        attempt_id: attempt_id.clone(),
        attempt,
        kind: step_kind.clone(),
        context_through_entry_id: context_id.clone(),
        closed: false,
        failed: false,
        settled_entry_id: None,
        configuration_snapshot: snapshot.clone(),
        configuration_digest: digest.clone(),
    };
    state.attempts.insert(attempt_id.clone(), info.clone());
    state
        .steps
        .insert(step_id.clone(), prior.into_iter().chain([info]).collect());
    state.operations.get_mut(&key).unwrap().latest_step_id = Some(step_id.clone());
    *operation_step_mut(&mut state.public.operation).unwrap() = Some(StepState {
        operation_id: key,
        step_id,
        attempt_id,
        attempt,
        step_kind,
        status: "attempting".into(),
        context_through_entry_id: context_id,
        configuration_snapshot: snapshot,
        configuration_digest: digest,
        settled_entry_id: None,
        stop_reason: None,
    });
    Ok(())
}

fn apply_step_failed(
    state: &mut InternalState,
    record: &JsonObject,
    line: usize,
    seq: u64,
) -> Result<()> {
    let invalid = invalid_fact(line, seq);
    exact(
        record,
        &["type", "operationId", "stepId", "attemptId", "error"],
        invalid,
    )?;
    let (key, _) = operation(state, record.get("operationId"), line, seq)?;
    let attempt_id = id(record.get("attemptId"), invalid)?;
    validate_error(record.get("error"), line, seq)?;
    let attempt = state
        .attempts
        .get_mut(&attempt_id)
        .ok_or(SessionCorruption {
            code: CorruptionCode::InvalidReference,
            line,
            seq: Some(seq),
        })?;
    if attempt.operation_id != key
        || record.get("stepId").and_then(Value::as_str) != Some(&attempt.step_id)
        || attempt.closed
    {
        return fail(CorruptionCode::InvalidReference, line, Some(seq));
    }
    attempt.closed = true;
    attempt.failed = true;
    if let Some(attempts) = state.steps.get_mut(&attempt.step_id)
        && let Some(stored) = attempts
            .iter_mut()
            .find(|stored| stored.attempt_id == attempt_id)
    {
        stored.closed = true;
        stored.failed = true;
    }
    if let Some(Some(step)) = operation_step_mut(&mut state.public.operation)
        && step.attempt_id == attempt_id
    {
        step.status = "failed".into();
    }
    Ok(())
}

fn apply_tool_started(
    state: &mut InternalState,
    record: &JsonObject,
    line: usize,
    seq: u64,
    fact_id: &str,
) -> Result<()> {
    let invalid = invalid_fact(line, seq);
    exact(
        record,
        &[
            "type",
            "operationId",
            "stepId",
            "assistantEntryId",
            "toolIndex",
            "toolCallId",
            "toolName",
            "arguments",
            "replay",
            "replayKey",
            "environmentIdentity",
            "resultEntryId",
        ],
        invalid,
    )?;
    let (key, found) = operation(state, record.get("operationId"), line, seq)?;
    if found.kind != "run"
        || !matches!(&state.public.operation, OperationState::Run { operation_id, .. } if operation_id == &key)
    {
        return fail(CorruptionCode::InvalidTransition, line, Some(seq));
    }
    let assistant_id = id(record.get("assistantEntryId"), invalid)?;
    let assistant_info = state
        .entries
        .get(&assistant_id)
        .cloned()
        .ok_or(SessionCorruption {
            code: CorruptionCode::InvalidReference,
            line,
            seq: Some(seq),
        })?;
    if assistant_info.entry.get("type").and_then(Value::as_str) != Some("message")
        || assistant_info
            .entry
            .get("stopReason")
            .and_then(Value::as_str)
            != Some("toolUse")
        || assistant_info.operation_id.as_deref() != Some(&key)
    {
        return fail(CorruptionCode::InvalidReference, line, Some(seq));
    }
    let tool_index = safe_integer(record.get("toolIndex"), invalid, 0)?;
    let message = parse_message(assistant_info.entry.get("message").unwrap(), line, seq)?;
    let call = message
        .get("tool_calls")
        .and_then(Value::as_array)
        .and_then(|calls| calls.get(tool_index as usize));
    let call_id = string(record.get("toolCallId"), invalid)?;
    let tool_name = string(record.get("toolName"), invalid)?;
    if call.and_then(|call| call.get("id")).and_then(Value::as_str) != Some(&call_id)
        || call
            .and_then(|call| call.pointer("/function/name"))
            .and_then(Value::as_str)
            != Some(&tool_name)
        || record.get("stepId").and_then(Value::as_str) != assistant_info.step_id.as_deref()
    {
        return fail(CorruptionCode::InvalidReference, line, Some(seq));
    }
    let pair = format!("{assistant_id}:{tool_index}");
    if !state.tool_pairs.insert(pair) {
        return fail(CorruptionCode::InvalidTransition, line, Some(seq));
    }
    let arguments = object(record.get("arguments").unwrap_or(&Value::Null), invalid)?;
    let replay = string(record.get("replay"), invalid)?;
    let replay_key = string(record.get("replayKey"), invalid)?;
    if !matches!(replay.as_str(), "safe" | "never") {
        return Err(invalid);
    }
    let declaration = assistant_info
        .attempt_id
        .as_ref()
        .and_then(|attempt_id| state.attempts.get(attempt_id))
        .and_then(|attempt| {
            attempt
                .configuration_snapshot
                .tools
                .iter()
                .find(|tool| tool.name == tool_name)
        });
    if declaration.is_none() {
        return fail(CorruptionCode::InvalidTransition, line, Some(seq));
    }
    let result_entry_id = reserve(state, record.get("resultEntryId"), line, seq, "toolResult")?;
    let tool = ToolCallState {
        operation_id: key,
        tool_started_id: fact_id.to_string(),
        step_id: assistant_info.step_id.unwrap(),
        assistant_entry_id: assistant_id,
        tool_index,
        tool_call_id: call_id,
        tool_name,
        arguments,
        replay,
        replay_key,
        environment_identity: string(record.get("environmentIdentity"), invalid)?,
        result_entry_id,
        status: "pending".into(),
    };
    state.tools.insert(fact_id.to_string(), tool.clone());
    if let OperationState::Run { tool_calls, .. } = &mut state.public.operation {
        tool_calls.push(tool);
    }
    Ok(())
}

fn apply_abort_requested(
    state: &mut InternalState,
    record: &JsonObject,
    line: usize,
    seq: u64,
) -> Result<()> {
    let invalid = invalid_fact(line, seq);
    exact(
        record,
        &[
            "type",
            "operationId",
            "operationKind",
            "phase",
            "toolCallId",
            "reason",
        ],
        invalid,
    )?;
    let (key, found) = operation(state, record.get("operationId"), line, seq)?;
    let phase = string(record.get("phase"), invalid)?;
    if record.get("operationKind").and_then(Value::as_str) != Some(&found.kind)
        || record.get("reason").and_then(Value::as_str) != Some("escape")
        || !matches!(phase.as_str(), "model" | "tool" | "compact")
        || ((phase == "tool") != record.get("toolCallId").is_some_and(Value::is_string))
        || operation_id(&state.public.operation) != Some(&key)
    {
        return fail(CorruptionCode::InvalidTransition, line, Some(seq));
    }
    let requested = match &mut state.public.operation {
        OperationState::Run {
            abort_requested, ..
        }
        | OperationState::Compaction {
            abort_requested, ..
        } => abort_requested,
        OperationState::Idle => return fail(CorruptionCode::InvalidTransition, line, Some(seq)),
    };
    if *requested {
        return fail(CorruptionCode::InvalidTransition, line, Some(seq));
    }
    *requested = true;
    Ok(())
}

fn apply_operation_finished(
    state: &mut InternalState,
    record: &JsonObject,
    line: usize,
    seq: u64,
) -> Result<()> {
    let invalid = invalid_fact(line, seq);
    exact(
        record,
        &[
            "type",
            "operationId",
            "operationKind",
            "outcome",
            "completion",
            "finalEntryId",
            "error",
        ],
        invalid,
    )?;
    let (key, found) = operation(state, record.get("operationId"), line, seq)?;
    let outcome = string(record.get("outcome"), invalid)?;
    if record.get("operationKind").and_then(Value::as_str) != Some(&found.kind)
        || !matches!(outcome.as_str(), "completed" | "aborted" | "failed")
        || operation_id(&state.public.operation) != Some(&key)
    {
        return fail(CorruptionCode::InvalidTransition, line, Some(seq));
    }
    if outcome == "completed" {
        validate_completed_operation(state, record, line, seq, &key, &found)?;
    } else if outcome == "aborted" {
        let pending_tools = matches!(&state.public.operation, OperationState::Run { tool_calls, .. } if tool_calls.iter().any(|tool| tool.status == "pending"));
        let open_attempt = matches!(&state.public.operation, OperationState::Run { step: Some(step), .. } | OperationState::Compaction { step: Some(step), .. } if step.status == "attempting");
        let abort_requested = matches!(
            &state.public.operation,
            OperationState::Run {
                abort_requested: true,
                ..
            } | OperationState::Compaction {
                abort_requested: true,
                ..
            }
        );
        if record.contains_key("finalEntryId") || !abort_requested || pending_tools || open_attempt
        {
            return fail(CorruptionCode::InvalidTransition, line, Some(seq));
        }
    } else if record.contains_key("finalEntryId") {
        return Err(invalid);
    }
    if outcome == "failed" {
        validate_error(record.get("error"), line, seq)?;
    } else if record.contains_key("error") {
        return Err(invalid);
    }
    state.operations.get_mut(&key).unwrap().finished = true;
    state.public.operation = OperationState::Idle;
    Ok(())
}

fn validate_completed_operation(
    state: &InternalState,
    record: &JsonObject,
    line: usize,
    seq: u64,
    key: &str,
    found: &OperationInfo,
) -> Result<()> {
    let invalid = invalid_fact(line, seq);
    let final_id = id(record.get("finalEntryId"), invalid)?;
    let info = state.entries.get(&final_id).ok_or(SessionCorruption {
        code: CorruptionCode::InvalidReference,
        line,
        seq: Some(seq),
    })?;
    if info.operation_id.as_deref() != Some(key) {
        return fail(CorruptionCode::InvalidReference, line, Some(seq));
    }
    let attempt = info
        .attempt_id
        .as_ref()
        .and_then(|attempt_id| state.attempts.get(attempt_id));
    if found.kind == "run" {
        let truncated = match record.get("completion").and_then(Value::as_str) {
            Some("normal") => false,
            Some("truncated") => true,
            _ => return fail(CorruptionCode::InvalidFact, line, Some(seq)),
        };
        if info.entry.get("type").and_then(Value::as_str) != Some("message")
            || info.entry.get("stopReason").and_then(Value::as_str)
                != Some(if truncated { "length" } else { "stop" })
            || !attempt.is_some_and(|attempt| {
                !attempt.failed
                    && attempt.closed
                    && attempt.step_id == found.latest_step_id.clone().unwrap_or_default()
                    && attempt.settled_entry_id.as_deref() == Some(&final_id)
            })
        {
            return fail(CorruptionCode::InvalidReference, line, Some(seq));
        }
        let message = parse_message(info.entry.get("message").unwrap(), line, seq)?;
        if message.get("role").and_then(Value::as_str) != Some("assistant")
            || if truncated {
                message
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .is_none_or(Vec::is_empty)
            } else {
                message
                    .get("content")
                    .and_then(Value::as_str)
                    .is_none_or(|content| content.trim().is_empty())
            }
            || matches!(&state.public.operation, OperationState::Run { tool_calls, .. } if tool_calls.iter().any(|tool| tool.status == "pending"))
        {
            return fail(CorruptionCode::InvalidTranscript, line, Some(seq));
        }
    } else if info.entry.get("type").and_then(Value::as_str) != Some("compaction")
        || found.result_entry_id.as_deref() != Some(&final_id)
        || !attempt.is_some_and(|attempt| {
            attempt.step_id == found.latest_step_id.clone().unwrap_or_default()
                && attempt.settled_entry_id.as_deref() == Some(&final_id)
        })
    {
        return fail(CorruptionCode::InvalidReference, line, Some(seq));
    }
    Ok(())
}

fn validate_error(value: Option<&Value>, line: usize, seq: u64) -> Result<()> {
    let invalid = invalid_fact(line, seq);
    let error = object(value.unwrap_or(&Value::Null), invalid)?;
    exact(&error, &["code", "message"], invalid)?;
    string(error.get("code"), invalid)?;
    string(error.get("message"), invalid)?;
    Ok(())
}

fn apply_usage(state: &mut InternalState, fact: &JsonObject, line: usize, seq: u64) -> Result<()> {
    let invalid = invalid_fact(line, seq);
    exact(
        fact,
        &[
            "kind",
            "seq",
            "id",
            "timestamp",
            "operationId",
            "attemptId",
            "toolStartedId",
            "usage",
        ],
        invalid,
    )?;
    let operation_id = id(fact.get("operationId"), invalid)?;
    if !state.operations.contains_key(&operation_id) {
        return fail(CorruptionCode::InvalidReference, line, Some(seq));
    }
    let has_attempt = fact.contains_key("attemptId");
    let has_tool = fact.contains_key("toolStartedId");
    if has_attempt == has_tool {
        return Err(invalid);
    }
    if has_attempt {
        let attempt_id = id(fact.get("attemptId"), invalid)?;
        if state
            .attempts
            .get(&attempt_id)
            .is_none_or(|attempt| attempt.operation_id != operation_id)
        {
            return fail(CorruptionCode::InvalidReference, line, Some(seq));
        }
    } else {
        let tool_id = id(fact.get("toolStartedId"), invalid)?;
        if state
            .tools
            .get(&tool_id)
            .is_none_or(|tool| tool.operation_id != operation_id)
        {
            return fail(CorruptionCode::InvalidReference, line, Some(seq));
        }
    }
    let raw = fact.get("usage").filter(|v| v.is_object()).ok_or(invalid)?;
    let usage = SessionUsage::deserialize(raw).map_err(|_| invalid)?;
    let total = &mut state.public.usage;
    for (sum, amount) in [
        (&mut total.input, usage.input),
        (&mut total.output, usage.output),
        (&mut total.cache_read, usage.cache_read),
        (&mut total.cache_write, usage.cache_write),
    ] {
        *sum = sum
            .checked_add(amount)
            .filter(|n| *n <= 9_007_199_254_740_991)
            .ok_or(invalid)?;
    }
    Ok(())
}

fn apply_fact(state: &mut InternalState, value: &Value, line: usize) -> Result<()> {
    let unsequenced = SessionCorruption {
        code: CorruptionCode::InvalidFact,
        line,
        seq: None,
    };
    let fact = object(value, unsequenced)?;
    let seq = safe_integer(fact.get("seq"), unsequenced, 1)?;
    if seq != state.next_seq {
        return fail(CorruptionCode::SeqMismatch, line, Some(seq));
    }
    let invalid = SessionCorruption {
        seq: Some(seq),
        ..unsequenced
    };
    let fact_id = id(fact.get("id"), invalid)?;
    safe_integer(fact.get("timestamp"), invalid, 0)?;
    if state.ids.contains(&fact_id) {
        return fail(CorruptionCode::DuplicateId, line, Some(seq));
    }
    match fact.get("kind").and_then(Value::as_str) {
        Some("entry") => apply_entry(state, &fact, line, seq, &fact_id)?,
        Some("record") => apply_record(state, &fact, line, seq, &fact_id)?,
        Some("usage") => apply_usage(state, &fact, line, seq)?,
        _ => return Err(invalid),
    }
    if state.reserved_ids.contains_key(&fact_id) {
        return fail(CorruptionCode::DuplicateId, line, Some(seq));
    }
    state.ids.insert(fact_id);
    state.next_seq += 1;
    Ok(())
}

fn validate_transcript(messages: &[Value], line: usize, seq: Option<u64>) -> Result<()> {
    let mut pending = HashSet::new();
    for message in messages {
        match message.get("role").and_then(Value::as_str) {
            Some("assistant") => {
                if !pending.is_empty() {
                    return fail(CorruptionCode::InvalidTranscript, line, seq);
                }
                for call in message
                    .get("tool_calls")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    pending.insert(
                        call.get("id")
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                    );
                }
            }
            Some("tool") => {
                let call_id = message
                    .get("tool_call_id")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                if !pending.remove(call_id) {
                    return fail(CorruptionCode::InvalidTranscript, line, seq);
                }
            }
            Some("user") if !pending.is_empty() => {
                return fail(CorruptionCode::InvalidTranscript, line, seq);
            }
            Some("user") => {}
            _ => return fail(CorruptionCode::InvalidTranscript, line, seq),
        }
    }
    Ok(())
}

fn validate_header(value: &Value, line: usize) -> Result<SessionHeader> {
    let invalid = SessionCorruption {
        code: CorruptionCode::InvalidHeader,
        line,
        seq: None,
    };
    let header = object(value, invalid)?;
    exact(
        &header,
        &[
            "kind",
            "version",
            "id",
            "createdAt",
            "cwd",
            "provider",
            "model",
            "environmentIdentity",
        ],
        invalid,
    )?;
    if header.get("kind").and_then(Value::as_str) != Some("header") {
        return Err(invalid);
    }
    if header.get("version").and_then(Value::as_u64) != Some(2) {
        return fail(CorruptionCode::UnsupportedVersion, line, None);
    }
    Ok(SessionHeader {
        id: id(header.get("id"), invalid)?,
        created_at: safe_integer(header.get("createdAt"), invalid, 0)?,
        cwd: string(header.get("cwd"), invalid)?,
        provider: string(header.get("provider"), invalid)?,
        model: string(header.get("model"), invalid)?,
        environment_identity: string(header.get("environmentIdentity"), invalid)?,
    })
}

struct UniqueValue(Value);

impl<'de> Deserialize<'de> for UniqueValue {
    fn deserialize<D: de::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        deserializer.deserialize_any(UniqueVisitor).map(Self)
    }
}

struct UniqueVisitor;

impl<'de> Visitor<'de> for UniqueVisitor {
    type Value = Value;

    fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("JSON with unique object keys")
    }

    fn visit_unit<E>(self) -> std::result::Result<Value, E> {
        Ok(Value::Null)
    }
    fn visit_bool<E>(self, v: bool) -> std::result::Result<Value, E> {
        Ok(v.into())
    }
    fn visit_i64<E>(self, v: i64) -> std::result::Result<Value, E> {
        Ok(v.into())
    }
    fn visit_u64<E>(self, v: u64) -> std::result::Result<Value, E> {
        Ok(v.into())
    }
    fn visit_f64<E>(self, v: f64) -> std::result::Result<Value, E> {
        Ok(v.into())
    }
    fn visit_str<E>(self, v: &str) -> std::result::Result<Value, E> {
        Ok(v.into())
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> std::result::Result<Value, A::Error> {
        let mut values = Vec::new();
        while let Some(UniqueValue(value)) = seq.next_element()? {
            values.push(value);
        }
        Ok(Value::Array(values))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> std::result::Result<Value, A::Error> {
        let mut values = Map::new();
        while let Some((key, UniqueValue(value))) = map.next_entry::<String, UniqueValue>()? {
            if values.insert(key, value).is_some() {
                return Err(de::Error::custom("duplicate JSON key"));
            }
        }
        Ok(Value::Object(values))
    }
}

fn parse_line(source: &[u8], line: usize) -> Result<Value> {
    if source.is_empty() {
        return fail(CorruptionCode::BlankLine, line, None);
    }
    if source.ends_with(b"\r") {
        return fail(CorruptionCode::CrlfNotAllowed, line, None);
    }
    serde_json::from_slice::<UniqueValue>(source)
        .map(|v| v.0)
        .map_err(|_| SessionCorruption {
            code: CorruptionCode::MalformedJson,
            line,
            seq: None,
        })
}

pub fn reduce_session(bytes: &[u8]) -> Result<SessionState> {
    let Some(last_lf) = bytes.iter().rposition(|byte| *byte == b'\n') else {
        return fail(CorruptionCode::MissingHeader, 1, None);
    };
    let committed = &bytes[..=last_lf];
    if let Some(index) = committed.windows(3).position(|bytes| {
        bytes[0] == 0xed && (0xa0..=0xbf).contains(&bytes[1]) && (0x80..=0xbf).contains(&bytes[2])
    }) {
        return fail(
            CorruptionCode::MalformedJson,
            committed[..index]
                .iter()
                .filter(|byte| **byte == b'\n')
                .count()
                + 1,
            None,
        );
    }
    if std::str::from_utf8(committed).is_err() {
        return fail(CorruptionCode::InvalidUtf8, 1, None);
    }
    let lines = committed[..committed.len() - 1]
        .split(|byte| *byte == b'\n')
        .collect::<Vec<_>>();
    if lines.first().is_none_or(|line| line.is_empty()) {
        return fail(CorruptionCode::MissingHeader, 1, None);
    }
    let header = validate_header(&parse_line(lines[0], 1)?, 1)?;
    let mut state = InternalState {
        public: SessionState {
            header,
            transcript: Vec::new(),
            active_context: Vec::new(),
            active_context_through_entry_id: None,
            usage: SessionUsage {
                input: 0,
                output: 0,
                cache_read: 0,
                cache_write: 0,
            },
            operation: OperationState::Idle,
            repaired_length: last_lf + 1,
        },
        next_seq: 1,
        ids: HashSet::new(),
        reserved_ids: HashMap::new(),
        entries: HashMap::new(),
        entry_order: Vec::new(),
        operations: HashMap::new(),
        attempts: HashMap::new(),
        steps: HashMap::new(),
        tools: HashMap::new(),
        tool_pairs: HashSet::new(),
        active_context_through_entry_id: None,
    };
    for (index, source) in lines.iter().enumerate().skip(1) {
        let line = index + 1;
        let value = parse_line(source, line)?;
        let facts = match &value {
            Value::Array(values) => values.as_slice(),
            _ => std::slice::from_ref(&value),
        };
        if facts.is_empty() {
            return fail(CorruptionCode::EmptyTransaction, line, None);
        }
        for fact in facts {
            apply_fact(&mut state, fact, line)?;
        }
        validate_transcript(&state.public.transcript, line, Some(state.next_seq - 1))?;
    }
    Ok(state.public)
}

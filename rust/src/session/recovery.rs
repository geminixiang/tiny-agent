use serde::Deserialize;
use serde_json::{Value, json};

use crate::session_reducer::{OperationState, SessionState, ToolCallState};

pub use crate::session_reducer::{
    SYNTHETIC_ABORTED, SYNTHETIC_INTERRUPTED, SYNTHETIC_INVALID_ARGUMENTS, SYNTHETIC_TRUNCATED,
    SYNTHETIC_UNKNOWN_TOOL,
};

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CurrentTool {
    pub name: String,
    pub definition_digest: String,
    pub replay: String,
    pub replay_key: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CurrentConfiguration {
    pub configuration_digest: String,
    pub environment_identity: String,
    pub tools: Vec<CurrentTool>,
}

fn declaration<'a>(current: &'a CurrentConfiguration, name: &str) -> Option<&'a CurrentTool> {
    current.tools.iter().find(|tool| tool.name == name)
}

fn assistant(state: &SessionState) -> Option<(String, Vec<Value>)> {
    let step = match &state.operation {
        OperationState::Run {
            step: Some(step), ..
        } => step,
        _ => return None,
    };
    let entry_id = step.settled_entry_id.clone()?;
    let message = state
        .transcript
        .iter()
        .rev()
        .find(|message| message["role"] == "assistant")?;
    let calls = message.get("tool_calls")?.as_array()?;
    if calls.is_empty() {
        return None;
    }
    Some((entry_id, calls.clone()))
}

fn call(call: &Value) -> (&str, &str, &str) {
    (
        call.get("id").and_then(Value::as_str).unwrap_or_default(),
        call.pointer("/function/name")
            .and_then(Value::as_str)
            .unwrap_or_default(),
        call.pointer("/function/arguments")
            .and_then(Value::as_str)
            .unwrap_or_default(),
    )
}

fn synthetic(assistant_id: &str, index: usize, tool_call: &Value, reason: &str) -> Value {
    let (call_id, tool_name, _) = call(tool_call);
    json!({
        "assistantEntryId": assistant_id,
        "toolIndex": index,
        "toolCallId": call_id,
        "toolName": tool_name,
        "reason": reason,
        "content": crate::session_reducer::synthetic_content(reason),
    })
}

fn interrupted(tool: &ToolCallState) -> Value {
    json!({
        "assistantEntryId": tool.assistant_entry_id,
        "toolIndex": tool.tool_index,
        "toolCallId": tool.tool_call_id,
        "toolName": tool.tool_name,
        "toolStartedId": tool.tool_started_id,
        "resultEntryId": tool.result_entry_id,
        "reason": "interrupted",
        "content": SYNTHETIC_INTERRUPTED,
    })
}

pub fn plan_recovery(state: &SessionState, current: &CurrentConfiguration) -> Value {
    let operation = &state.operation;
    if matches!(operation, OperationState::Idle) {
        return json!({"type":"finish","outcome":"completed","completion":"normal"});
    }
    let assistant = assistant(state);
    let completed = state
        .transcript
        .iter()
        .rev()
        .take_while(|message| message["role"] == "tool")
        .filter_map(|message| message["tool_call_id"].as_str())
        .collect::<std::collections::HashSet<_>>();
    let pending = match operation {
        OperationState::Run { tool_calls, .. } => tool_calls
            .iter()
            .filter(|tool| tool.status == "pending")
            .collect::<Vec<_>>(),
        _ => Vec::new(),
    };
    let (kind, step, abort_requested, context_id) = match operation {
        OperationState::Run {
            input_entry_id,
            step,
            abort_requested,
            ..
        } => ("run", step.as_ref(), *abort_requested, input_entry_id),
        OperationState::Compaction {
            input_through_entry_id,
            step,
            abort_requested,
            ..
        } => (
            "compaction",
            step.as_ref(),
            *abort_requested,
            input_through_entry_id,
        ),
        OperationState::Idle => unreachable!(),
    };
    if abort_requested {
        if step.is_some_and(|step| step.status == "attempting") {
            return json!({"type":"closeAttempt","error":{"code":"aborted","message":"Operation aborted"}});
        }
        if let (OperationState::Run { tool_calls, .. }, Some((assistant_id, calls))) =
            (operation, &assistant)
        {
            let mut results = Vec::new();
            for (index, call) in calls.iter().enumerate() {
                if completed.contains(self::call(call).0) {
                    continue;
                }
                match tool_calls.iter().find(|tool| {
                    tool.assistant_entry_id == *assistant_id && tool.tool_index == index as u64
                }) {
                    Some(tool) if tool.status == "pending" => results.push(interrupted(tool)),
                    Some(_) => {}
                    None => results.push(synthetic(assistant_id, index, call, "aborted")),
                }
            }
            if !results.is_empty() {
                return json!({"type":"appendSynthetic","results":results});
            }
        }
        return json!({"type":"finish","outcome":"aborted"});
    }
    let Some(step) = step else {
        return json!({
            "type":"startStep",
            "stepKind": if kind == "run" { "assistant" } else { "compaction" },
            "attempt":1,
            "contextThroughEntryId":context_id,
        });
    };
    if step.status == "failed" {
        return json!({"type":"finish","outcome":"failed","error":{"code":"model_error","message":"provider request failed"}});
    }
    if step.status == "attempting" {
        if step.attempt == 2 {
            return json!({"type":"blocked","reason":"attempts_exhausted"});
        }
        if step.configuration_digest != current.configuration_digest {
            return json!({"type":"blocked","reason":"configuration_changed"});
        }
        return json!({
            "type":"startStep","stepKind":step.step_kind,"attempt":2,
            "stepId":step.step_id,"contextThroughEntryId":step.context_through_entry_id,
        });
    }
    if let OperationState::Compaction {
        result_entry_id, ..
    } = operation
    {
        return json!({"type":"finish","outcome":"completed","finalEntryId":result_entry_id});
    }
    if step.stop_reason.as_deref() == Some("length")
        && let Some((assistant_id, calls)) = &assistant
    {
        let results = calls
            .iter()
            .enumerate()
            .filter(|(_, raw)| !completed.contains(call(raw).0))
            .map(|(index, call)| synthetic(assistant_id, index, call, "truncated"))
            .collect::<Vec<_>>();
        if results.is_empty() {
            return json!({"type":"finish","outcome":"completed","completion":"truncated","finalEntryId":assistant_id});
        }
        return json!({"type":"appendSynthetic","results":results});
    }
    let Some((assistant_id, calls)) = &assistant else {
        return json!({"type":"finish","outcome":"completed","completion":"normal","finalEntryId":step.settled_entry_id});
    };
    let tools = match operation {
        OperationState::Run { tool_calls, .. } => tool_calls,
        _ => unreachable!(),
    };
    for (index, raw) in calls.iter().enumerate() {
        if completed.contains(call(raw).0) {
            continue;
        }
        if let Some(tool) = tools.iter().find(|tool| {
            tool.assistant_entry_id == *assistant_id && tool.tool_index == index as u64
        }) {
            if tool.status != "pending" {
                continue;
            }
            if tool.environment_identity != current.environment_identity {
                return json!({"type":"blocked","reason":"environment_changed"});
            }
            let Some(current_tool) = declaration(current, &tool.tool_name) else {
                return json!({"type":"blocked","reason":"configuration_changed"});
            };
            let persisted_definition = step
                .configuration_snapshot
                .tools
                .iter()
                .find(|declaration| declaration.name == tool.tool_name)
                .map(|declaration| declaration.definition_digest.as_str());
            if current_tool.definition_digest.is_empty()
                || persisted_definition != Some(current_tool.definition_digest.as_str())
            {
                return json!({"type":"blocked","reason":"configuration_changed"});
            }
            if tool.replay == "safe"
                && current_tool.replay == "safe"
                && current_tool.replay_key == tool.replay_key
            {
                return json!({
                    "type":"startTool","mode":"replay","assistantEntryId":tool.assistant_entry_id,
                    "toolIndex":tool.tool_index,"toolStartedId":tool.tool_started_id,
                    "toolName":tool.tool_name,"arguments":tool.arguments,
                });
            }
            if tool.replay == "safe" {
                return json!({"type":"blocked","reason":"replay_declaration_changed"});
            }
            return json!({"type":"appendSynthetic","results":[interrupted(tool)]});
        }
        let (_, name, arguments) = call(raw);
        let persisted_definition = step
            .configuration_snapshot
            .tools
            .iter()
            .find(|declaration| declaration.name == name)
            .map(|declaration| declaration.definition_digest.as_str());
        let Some(current_tool) = declaration(current, name) else {
            if persisted_definition.is_some() {
                return json!({"type":"blocked","reason":"configuration_changed"});
            }
            return json!({"type":"appendSynthetic","results":[synthetic(assistant_id, index, raw, "unknownTool")]});
        };
        if current_tool.definition_digest.is_empty()
            || persisted_definition.is_some_and(|digest| digest != current_tool.definition_digest)
        {
            return json!({"type":"blocked","reason":"configuration_changed"});
        }
        let Ok(Value::Object(arguments)) = serde_json::from_str::<Value>(arguments) else {
            return json!({"type":"appendSynthetic","results":[synthetic(assistant_id, index, raw, "invalidArguments")]});
        };
        return json!({
            "type":"startTool","mode":"start","assistantEntryId":assistant_id,
            "toolIndex":index,"toolName":name,"arguments":arguments,
        });
    }
    if pending.is_empty() {
        let Some(context_entry_id) = &state.active_context_through_entry_id else {
            return json!({"type":"blocked","reason":"configuration_changed"});
        };
        return json!({
            "type":"startStep","stepKind":"assistant","attempt":1,
            "contextThroughEntryId":context_entry_id,
        });
    }
    json!({"type":"blocked","reason":"configuration_changed"})
}

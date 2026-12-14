import json

from .reducer import SYNTHETIC_CONTENT


def synthetic_result(assistant_id, index, call, reason, tool=None):
    value = {
        "assistantEntryId": assistant_id,
        "toolIndex": index,
        "toolCallId": call["id"],
        "toolName": call["function"]["name"],
        "reason": reason,
        "content": SYNTHETIC_CONTENT[reason],
    }
    if tool:
        value.update(toolStartedId=tool["toolStartedId"], resultEntryId=tool["resultEntryId"])
    return value


def _assistant(state):
    operation = state["operation"]
    settled = operation.get("step", {}).get("settledEntryId")
    if operation["kind"] != "run" or not settled:
        return None
    completed = set()
    for message in reversed(state["transcript"]):
        if message["role"] == "tool":
            completed.add(message["tool_call_id"])
        if message["role"] == "assistant":
            if not message.get("tool_calls"):
                return None
            return {"assistantEntryId": settled, "calls": message["tool_calls"], "completed": completed}
    return None


def _json_object(text: object) -> dict | None:
    if not isinstance(text, str) or not text.strip().startswith("{"):
        return None
    try:
        value = json.loads(text)
    except json.JSONDecodeError:
        return None
    return value if isinstance(value, dict) else None


def plan_recovery(state: dict, current: dict) -> dict:
    operation = state["operation"]
    if operation["kind"] == "idle":
        return {"type": "finish", "outcome": "completed", "completion": "normal"}
    assistant = _assistant(state)
    pending = [tool for tool in operation.get("toolCalls", []) if tool["status"] == "pending"]
    if operation.get("abortRequested"):
        if operation.get("step", {}).get("status") == "attempting":
            return {"type": "closeAttempt", "error": {"code": "aborted", "message": "Operation aborted"}}
        if assistant:
            started = {(tool["assistantEntryId"], tool["toolIndex"]): tool for tool in operation.get("toolCalls", [])}
            results = []
            for index, call in enumerate(assistant["calls"]):
                if call["id"] in assistant["completed"]:
                    continue
                tool = started.get((assistant["assistantEntryId"], index))
                if tool and tool["status"] == "pending":
                    results.append(synthetic_result(assistant["assistantEntryId"], index, call, "interrupted", tool))
                elif not tool:
                    results.append(synthetic_result(assistant["assistantEntryId"], index, call, "aborted"))
            if results:
                return {"type": "appendSynthetic", "results": results}
        return {"type": "finish", "outcome": "aborted"}
    if not operation.get("step"):
        return {
            "type": "startStep",
            "stepKind": "assistant" if operation["kind"] == "run" else "compaction",
            "attempt": 1,
            "contextThroughEntryId": operation.get("inputEntryId", operation.get("inputThroughEntryId")),
        }
    step = operation["step"]
    if step["status"] == "failed":
        return {"type": "finish", "outcome": "failed", "error": {"code": "model_error", "message": "provider request failed"}}
    if step["status"] == "attempting":
        if step["attempt"] == 2:
            return {"type": "blocked", "reason": "attempts_exhausted"}
        if step["configurationDigest"] != current["configurationDigest"]:
            return {"type": "blocked", "reason": "configuration_changed"}
        return {"type": "startStep", "stepKind": step["stepKind"], "attempt": 2, "stepId": step["stepId"], "contextThroughEntryId": step["contextThroughEntryId"]}
    if operation["kind"] == "compaction":
        return {"type": "finish", "outcome": "completed", "finalEntryId": operation["resultEntryId"]}
    if step.get("stopReason") == "length" and assistant:
        results = [synthetic_result(assistant["assistantEntryId"], i, call, "truncated") for i, call in enumerate(assistant["calls"]) if call["id"] not in assistant["completed"]]
        return {"type": "appendSynthetic", "results": results} if results else {"type": "finish", "outcome": "completed", "completion": "truncated", "finalEntryId": assistant["assistantEntryId"]}
    if not assistant:
        return {"type": "finish", "outcome": "completed", "completion": "normal", "finalEntryId": step["settledEntryId"]}
    for index, call in enumerate(assistant["calls"]):
        if pending or call["id"] in assistant["completed"]:
            continue
        declaration = next((tool for tool in current["tools"] if tool["name"] == call["function"]["name"]), None)
        if not declaration:
            return {"type": "appendSynthetic", "results": [synthetic_result(assistant["assistantEntryId"], index, call, "unknownTool")]}
        args = _json_object(call["function"].get("arguments"))
        if args is None:
            return {"type": "appendSynthetic", "results": [synthetic_result(assistant["assistantEntryId"], index, call, "invalidArguments")]}
        return {"type": "startTool", "mode": "start", "assistantEntryId": assistant["assistantEntryId"], "toolIndex": index, "toolName": call["function"]["name"], "arguments": args}
    if not pending:
        return {"type": "startStep", "stepKind": "assistant", "attempt": 1, "contextThroughEntryId": state["activeContextThroughEntryId"]}
    tool = sorted(pending, key=lambda item: item["toolIndex"])[0]
    if tool["environmentIdentity"] != current["environmentIdentity"]:
        return {"type": "blocked", "reason": "environment_changed"}
    declaration = next((item for item in current["tools"] if item["name"] == tool["toolName"]), None)
    if not declaration or not declaration["definitionDigest"]:
        return {"type": "blocked", "reason": "configuration_changed"}
    if tool["replay"] == declaration["replay"] == "safe" and tool["replayKey"] == declaration["replayKey"]:
        return {
            "type": "startTool",
            "mode": "replay",
            "assistantEntryId": tool["assistantEntryId"],
            "toolIndex": tool["toolIndex"],
            "toolStartedId": tool["toolStartedId"],
            "toolName": tool["toolName"],
            "arguments": tool["arguments"],
        }
    if tool["replay"] == "safe":
        return {"type": "blocked", "reason": "replay_declaration_changed"}
    call = assistant["calls"][tool["toolIndex"]]
    return {"type": "appendSynthetic", "results": [synthetic_result(tool["assistantEntryId"], tool["toolIndex"], call, "interrupted", tool)]}

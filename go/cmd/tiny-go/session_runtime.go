package main

import (
	"context"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"encoding/json/jsontext"
	"errors"
	"fmt"
	"strings"
	"time"
)

const zeroDigest = "sha256:0000000000000000000000000000000000000000000000000000000000000000"

type durableRun struct {
	OperationID, StepID, AttemptID, ContextEntryID, AssistantEntryID string
	Attempt                                                          int
}

type activeOperation struct {
	OperationID, Kind, Phase, ToolCallID string
}

func digestValue(value any) string {
	encoded, err := json.Marshal(value)
	if err != nil {
		panic(err)
	}
	canonical := jsontext.Value(encoded)
	if err := canonical.Format(jsontext.ReorderRawObjects(true)); err != nil {
		panic(err)
	}
	sum := sha256.Sum256(canonical)
	return "sha256:" + hex.EncodeToString(sum[:])
}

func (a *Agent) currentConfiguration() (sessionConfiguration, currentConfiguration, error) {
	identity, err := environmentIdentity()
	if err != nil {
		return sessionConfiguration{}, currentConfiguration{}, err
	}
	declarations := make([]sessionToolDeclaration, 0, len(a.Tools))
	currentTools := make([]currentTool, 0, len(a.Tools))
	implementationIdentities := make([]any, 0, len(a.Tools))
	for _, tool := range a.Tools {
		definition := digestValue(map[string]any{"name": tool.Name, "description": tool.Description, "parameters": tool.Parameters, "identity": tool.Identity})
		implementationIdentity := map[string]any{"name": tool.Name, "replayKey": tool.ReplayKey}
		if tool.Identity != "" {
			implementationIdentity["identity"] = tool.Identity
		}
		declarations = append(declarations, sessionToolDeclaration{Name: tool.Name, DefinitionDigest: definition})
		currentTools = append(currentTools, currentTool{Name: tool.Name, DefinitionDigest: definition, Replay: tool.Replay, ReplayKey: tool.ReplayKey})
		implementationIdentities = append(implementationIdentities, implementationIdentity)
	}
	adapterIdentity := "openrouter:chat-completions:v1;tool-implementations=" + digestValue(implementationIdentities)
	configuration := sessionConfiguration{Model: model(), SystemPromptDigest: digestValue(value(a.Messages[0].Content)), Tools: declarations, AdapterIdentity: adapterIdentity, RoutingIdentity: "openrouter:" + model(), OutputOptionsDigest: zeroDigest}
	digest := sessionConfigurationDigest(configuration)
	return configuration, currentConfiguration{ConfigurationDigest: digest, EnvironmentIdentity: identity, Tools: currentTools}, nil
}

func configurationMap(configuration sessionConfiguration) map[string]any {
	tools := make([]any, len(configuration.Tools))
	for index, tool := range configuration.Tools {
		tools[index] = map[string]any{"name": tool.Name, "definitionDigest": tool.DefinitionDigest}
	}
	return map[string]any{"model": configuration.Model, "systemPromptDigest": configuration.SystemPromptDigest, "tools": tools, "adapterIdentity": configuration.AdapterIdentity, "routingIdentity": configuration.RoutingIdentity, "outputOptionsDigest": configuration.OutputOptionsDigest}
}

func messageMap(message Message) map[string]any {
	encoded, _ := json.Marshal(message)
	result := map[string]any{}
	_ = json.Unmarshal(encoded, &result)
	return result
}

func messageFromMap(message sessionMessage) (Message, error) {
	encoded, err := json.Marshal(message)
	if err != nil {
		return Message{}, err
	}
	var result Message
	return result, json.Unmarshal(encoded, &result)
}

func (a *Agent) projectSession() error {
	state := a.Session.State()
	a.Messages = a.Messages[:1]
	for _, raw := range state.ActiveContext {
		message, err := messageFromMap(raw)
		if err != nil {
			return err
		}
		a.Messages = append(a.Messages, message)
	}
	a.Usage = Usage{Input: int(state.Usage.Input), Output: int(state.Usage.Output), CacheRead: int(state.Usage.CacheRead), CacheWrite: int(state.Usage.CacheWrite)}
	a.latestPromptTokens = 0
	if usage, ok := a.Session.LatestAssistantUsage(); ok {
		a.setLatestCacheHitRate(usage)
	}
	return nil
}

func (a *Agent) restoreSession() error {
	if a.Session == nil {
		return nil
	}
	a.recovery = true
	defer func() { a.recovery = false }()
	return a.driveSession()
}

func (a *Agent) startDurableRun(input string) (durableRun, error) {
	run := durableRun{}
	now := time.Now()
	run.OperationID, run.ContextEntryID = a.Session.NewID(now), a.Session.NewID(now.Add(time.Nanosecond))
	return run, a.Session.Commit([]map[string]any{
		userMessageFact(run.ContextEntryID, input),
		runStartedFact(run.OperationID, run.ContextEntryID),
	})
}

func (a *Agent) startAttempt(run *durableRun, kind string, attempt int) error {
	configuration, _, err := a.currentConfiguration()
	if err != nil {
		return err
	}
	if attempt == 1 {
		run.StepID = a.Session.NewID(time.Now())
	}
	run.AttemptID, run.Attempt = a.Session.NewID(time.Now().Add(time.Nanosecond)), attempt
	return a.Session.Commit([]map[string]any{stepAttemptFact(*run, kind, configuration)})
}

func (a *Agent) failModelAttempt(run durableRun, kind string, err error) error {
	failure := factError("model_error", err.Error())
	return errors.Join(err, a.Session.Commit([]map[string]any{
		stepFailedFact(run.OperationID, run.StepID, run.AttemptID, failure),
		operationFinishedFact(run.OperationID, kind, "failed", operationFinishedExtra{Error: failure}),
	}))
}

func (a *Agent) failModelResponse(run durableRun, response ModelResponse, err error) error {
	failure := factError("model_error", err.Error())
	facts := []map[string]any{
		usageFact(run.OperationID, run.AttemptID, response.Usage),
		stepFailedFact(run.OperationID, run.StepID, run.AttemptID, failure),
		operationFinishedFact(run.OperationID, "run", "failed", operationFinishedExtra{Error: failure}),
	}
	return errors.Join(err, a.Session.Commit(facts))
}

func (a *Agent) settleFailedAssistant(run *durableRun, response ModelResponse, err error) error {
	a.setLatestCacheHitRate(response.Usage)
	entryID := a.Session.NewID(time.Now())
	facts := []map[string]any{
		assistantMessageFact(entryID, run.StepID, run.AttemptID, response.StopReason, response.Message),
		usageFact(run.OperationID, run.AttemptID, response.Usage),
		operationFinishedFact(run.OperationID, "run", "failed", operationFinishedExtra{Error: factError("model_error", err.Error())}),
	}
	return errors.Join(err, a.Session.Commit(facts))
}

func (a *Agent) settleAssistant(run *durableRun, response ModelResponse, finish bool) (string, error) {
	a.setLatestCacheHitRate(response.Usage)
	entryID := a.Session.NewID(time.Now())
	facts := []map[string]any{
		assistantMessageFact(entryID, run.StepID, run.AttemptID, response.StopReason, response.Message),
		usageFact(run.OperationID, run.AttemptID, response.Usage),
	}
	if finish {
		facts = append(facts, operationFinishedFact(run.OperationID, "run", "completed", operationFinishedExtra{Completion: "normal", FinalEntryID: entryID}))
	}
	if err := a.Session.Commit(facts); err != nil {
		return "", err
	}
	run.ContextEntryID, run.AssistantEntryID = entryID, entryID
	return entryID, nil
}

func findTool(tools []Tool, name string) *Tool {
	for index := range tools {
		if tools[index].Name == name {
			return &tools[index]
		}
	}
	return nil
}

func decodeToolArguments(raw string) (map[string]any, error) {
	args := map[string]any{}
	if err := json.Unmarshal([]byte(raw), &args); err != nil {
		return nil, err
	}
	if args == nil {
		return nil, errors.New("tool arguments must be an object")
	}
	return args, nil
}

func toolResultMessage(callID, content string) Message {
	return Message{Role: "tool", Content: text(content), ToolCallID: callID}
}

func (a *Agent) executeDurableTool(run *durableRun, index int, call ToolCall, selected *Tool, args map[string]any, replay *sessionToolState) error {
	startedID, resultID := "", ""
	if replay == nil {
		identity, err := environmentIdentity()
		if err != nil {
			return err
		}
		startedID, resultID = a.Session.NewID(time.Now()), a.Session.NewID(time.Now().Add(time.Nanosecond))
		fact := toolStartedFact(startedID, *run, index, call, args, selected, identity, resultID)
		if err := a.Session.Commit([]map[string]any{fact}); err != nil {
			return err
		}
	} else {
		startedID, resultID = replay.ToolStartedID, replay.ResultEntryID
	}
	started := time.Now()
	executionAttemptID := uuid7(started)
	a.Lifecycle.Observe(map[string]any{
		"type": "tool.started", "timestamp": started.UTC().Format(time.RFC3339Nano),
		"operationId": run.OperationID, "stepId": run.StepID, "attemptId": executionAttemptID,
		"parentAttemptId": run.AttemptID, "toolStartedId": startedID, "toolCallId": call.ID,
		"tool": call.Function.Name, "recovery": a.recovery,
	})
	a.OnEvent(RunEvent{"type": "tool.started", "timestamp": started.UTC().Format(time.RFC3339Nano), "toolCallId": call.ID, "tool": call.Function.Name})
	a.OnTool(ToolEvent{Phase: "start", Name: call.Function.Name, Args: args})
	ctx := a.beginOperation(run.OperationID, "run", "tool", call.ID)
	result, toolErr := selected.Execute(ctx, args)
	aborted := a.endOperation(ctx)
	resultType, ok := "success", toolErr == nil
	if aborted {
		result, resultType, ok = syntheticContent["interrupted"], "synthetic", false
	} else if toolErr != nil {
		result, resultType = "Error: "+toolErr.Error(), "error"
	}
	a.OnTool(ToolEvent{Phase: "end", Name: call.Function.Name, Args: args, Result: result})
	a.OnEvent(RunEvent{"type": "tool.completed", "timestamp": time.Now().UTC().Format(time.RFC3339Nano), "toolCallId": call.ID, "tool": call.Function.Name, "durationMs": float64(time.Since(started).Microseconds()) / 1000, "ok": ok})
	if aborted {
		return nil
	}
	message := toolResultMessage(call.ID, result)
	return a.Session.Commit([]map[string]any{toolResultFact(resultID, run.StepID, startedID, call.Function.Name, message, resultType)})
}

func (a *Agent) beginOperation(operationID, kind, phase, toolCallID string) context.Context {
	a.mu.Lock()
	defer a.mu.Unlock()
	ctx, cancel := context.WithCancel(context.Background())
	a.cancel, a.active = cancel, &activeOperation{operationID, kind, phase, toolCallID}
	return ctx
}

func (a *Agent) requestAbort() error {
	a.mu.Lock()
	defer a.mu.Unlock()
	if a.cancel == nil || a.active == nil {
		return nil
	}
	active := *a.active
	if active.OperationID == "" {
		a.cancel()
		return nil
	}
	if a.Session != nil {
		toolCallID := ""
		if active.Phase == "tool" {
			toolCallID = active.ToolCallID
		}
		if err := a.Session.Commit([]map[string]any{abortRequestedFact(active.OperationID, active.Kind, active.Phase, toolCallID)}); err != nil {
			return err
		}
	}
	a.cancel()
	return nil
}

func (a *Agent) abort() { _ = a.requestAbort() }

func (a *Agent) driveSession() error {
	operation := a.Session.State().Operation
	if a.recovery && operation.Kind != "idle" {
		a.Lifecycle.Observe(map[string]any{"type": "recovery.attached", "timestamp": time.Now().UTC().Format(time.RFC3339Nano), "operationId": operation.OperationID, "operationKind": operation.Kind})
	}
	for {
		state := a.Session.State()
		if state.Operation.Kind == "idle" {
			return a.projectSession()
		}
		_, current, err := a.currentConfiguration()
		if err != nil {
			return err
		}
		plan := planRecovery(state, current)
		if plan["type"] == "blocked" {
			return fmt.Errorf("Session recovery blocked: %s", plan["reason"])
		}
		if plan["type"] == "startStep" {
			if err := a.projectSession(); err != nil {
				return err
			}
		}
		if err := a.applyPlan(plan); err != nil {
			return err
		}
		if plan["type"] == "finish" && !a.recovery {
			if err := a.projectSession(); err != nil {
				return err
			}
			if plan["completion"] == "truncated" {
				return errors.New("Model response reached the token limit")
			}
			if plan["outcome"] == "aborted" {
				return context.Canceled
			}
			return nil
		}
	}
}

func recoveryInteger(value any) int {
	if number, ok := value.(int); ok {
		return number
	}
	number, _ := value.(float64)
	return int(number)
}

func (a *Agent) applyPlan(plan recoveryPlan) error {
	state := a.Session.State()
	operation := state.Operation
	switch plan["type"] {
	case "appendSynthetic":
		results := plan["results"].([]any)
		facts := make([]map[string]any, 0, len(results))
		for _, raw := range results {
			facts = append(facts, syntheticToolResultFact(a.Session.NewID(time.Now()), operation.Step.StepID, raw.(map[string]any)))
		}
		return a.Session.Commit(facts)
	case "closeAttempt":
		failure := plan["error"].(map[string]any)
		return a.Session.Commit([]map[string]any{stepFailedFact(operation.OperationID, operation.Step.StepID, operation.Step.AttemptID, failure)})
	case "finish":
		outcome := plan["outcome"].(string)
		extra := operationFinishedExtra{Completion: stringValue(plan["completion"]), FinalEntryID: stringValue(plan["finalEntryId"])}
		if outcome == "failed" {
			extra.Error, _ = plan["error"].(map[string]any)
		}
		return a.Session.Commit([]map[string]any{operationFinishedFact(operation.OperationID, operation.Kind, outcome, extra)})
	case "startStep":
		run := durableRun{OperationID: operation.OperationID, ContextEntryID: plan["contextThroughEntryId"].(string), StepID: stringValue(plan["stepId"])}
		if err := a.startAttempt(&run, plan["stepKind"].(string), recoveryInteger(plan["attempt"])); err != nil {
			return err
		}
		if operation.Kind == "compaction" {
			return a.executeCompaction(run)
		}
		return a.executeAssistantStep(&run)
	case "startTool":
		return a.executePlannedTool(plan)
	}
	return fmt.Errorf("unsupported recovery plan: %v", plan)
}

func (a *Agent) executeAssistantStep(run *durableRun) error {
	ctx := a.beginOperation(run.OperationID, "run", "model", "")
	response, err := a.callModel(ctx, a.Messages, a.toolDefinitions())
	if a.endOperation(ctx) {
		return nil
	}
	if err != nil {
		return a.failModelAttempt(*run, "run", err)
	}
	calls := len(response.Message.ToolCalls)
	switch response.StopReason {
	case "stop":
		if calls != 0 {
			return a.failModelResponse(*run, response, errors.New("Model returned tool calls with finish_reason: stop"))
		}
		if strings.TrimSpace(value(response.Message.Content)) == "" {
			return a.settleFailedAssistant(run, response, errors.New("Model returned an empty response (finish_reason: stop)"))
		}
	case "length":
		if calls == 0 {
			return a.settleFailedAssistant(run, response, errors.New("Model response reached the token limit without tool calls"))
		}
	case "toolUse":
	default:
		return a.failModelAttempt(*run, "run", fmt.Errorf("unsupported finish_reason: %s", response.StopReason))
	}
	_, err = a.settleAssistant(run, response, response.StopReason == "stop")
	return err
}

func (a *Agent) compactionSource(operation sessionOperation) ([]sessionMessageFact, []sessionMessageFact, error) {
	state := a.Session.State()
	byID := map[string]sessionMessageFact{}
	for _, item := range state.messageFacts {
		byID[item.ID] = item
	}
	collect := func(ids []string) ([]sessionMessageFact, error) {
		items := make([]sessionMessageFact, len(ids))
		for index, id := range ids {
			item, ok := byID[id]
			if !ok {
				return nil, errors.New("compaction source missing")
			}
			items[index] = item
		}
		return items, nil
	}
	compacted, err := collect(operation.compactedEntryIDs)
	if err != nil {
		return nil, nil, err
	}
	retained, err := collect(operation.retainedEntryIDs)
	return compacted, retained, err
}

func (a *Agent) executeCompaction(run durableRun) error {
	state := a.Session.State()
	_, retained, err := a.compactionSource(state.Operation)
	if err != nil {
		return err
	}
	retainedCount := len(retained)
	active := a.Messages[1:]
	if retainedCount > len(active) {
		return errors.New("compaction active context mismatch")
	}
	source := active[:len(active)-retainedCount]
	encoded, _ := json.Marshal(source)
	prompt := []Message{{Role: "system", Content: text("Summarize this coding session compactly. Preserve decisions, changed files, errors, and next steps.")}, {Role: "user", Content: text(string(encoded))}}
	ctx := a.beginOperation(run.OperationID, "compaction", "compact", "")
	response, requestErr := a.callModel(ctx, prompt, nil)
	aborted := a.endOperation(ctx)
	if aborted {
		return nil
	}
	if requestErr != nil {
		return a.failModelAttempt(run, "compaction", requestErr)
	}
	summary := value(response.Message.Content)
	if response.StopReason != "stop" || len(response.Message.ToolCalls) != 0 || strings.TrimSpace(summary) == "" {
		return a.failModelAttempt(run, "compaction", errors.New("Model returned an invalid compaction summary"))
	}
	retainedTail := make([]any, len(retained))
	for index, item := range retained {
		retainedTail[index] = map[string]any{"sourceEntryId": item.ID, "message": item.Message}
	}
	compactedThroughID := state.Operation.compactedEntryIDs[len(state.Operation.compactedEntryIDs)-1]
	if err := a.Session.Commit([]map[string]any{
		usageFact(run.OperationID, run.AttemptID, response.Usage),
		compactionEntryFact(state.Operation.ResultEntryID, run.OperationID, summary, compactedThroughID, retainedTail),
	}); err != nil {
		return err
	}
	finished := operationFinishedFact(run.OperationID, "compaction", "completed", operationFinishedExtra{FinalEntryID: state.Operation.ResultEntryID})
	return a.Session.Commit([]map[string]any{finished})
}

func (a *Agent) executePlannedTool(plan recoveryPlan) error {
	state := a.Session.State()
	assistantID := plan["assistantEntryId"].(string)
	var assistant Message
	for _, fact := range state.messageFacts {
		if fact.ID == assistantID && fact.Message["role"] == "assistant" {
			assistant, _ = messageFromMap(fact.Message)
			break
		}
	}
	index := recoveryInteger(plan["toolIndex"])
	if index >= len(assistant.ToolCalls) {
		return errors.New("recovery tool call missing")
	}
	call := assistant.ToolCalls[index]
	selected := findTool(a.Tools, call.Function.Name)
	if selected == nil {
		return errors.New("recovery tool unavailable")
	}
	run := durableRun{OperationID: state.Operation.OperationID, StepID: state.Operation.Step.StepID, AttemptID: state.Operation.Step.AttemptID, AssistantEntryID: assistantID, ContextEntryID: state.Operation.Step.ContextThroughEntryID}
	var replay *sessionToolState
	if plan["mode"] == "replay" {
		for i := range state.Operation.ToolCalls {
			if state.Operation.ToolCalls[i].ToolStartedID == plan["toolStartedId"] {
				replay = &state.Operation.ToolCalls[i]
			}
		}
	}
	return a.executeDurableTool(&run, index, call, selected, plan["arguments"].(map[string]any), replay)
}

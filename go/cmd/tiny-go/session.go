package main

import (
	"bytes"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"maps"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"syscall"
	"time"
)

var sessionWriters = struct {
	sync.Mutex
	paths map[string]bool
}{paths: map[string]bool{}}

// SessionStore owns canonical session framing and commits. Runtime integration
// supplies domain facts; the store supplies fact identity, sequence, and time.
type SessionStore struct {
	ID, Path string

	mu          sync.Mutex
	file        *os.File
	data        []byte
	state       sessionState
	closed      bool
	onCommitted func([]map[string]any)
}

func environmentIdentity() (string, error) {
	if identity := strings.TrimSpace(os.Getenv("TINY_AGENT_ENVIRONMENT_IDENTITY")); identity != "" {
		return identity, nil
	}
	absolute, err := filepath.Abs(cwd)
	if err != nil {
		return "", err
	}
	canonical, err := filepath.EvalSymlinks(absolute)
	if err != nil {
		return "", err
	}
	return canonical, nil
}

func createSessionStore(now time.Time) (*SessionStore, error) {
	return createSessionStoreWithID(now, uuid7(now))
}

func encodeSessionHeader(now time.Time, id string) ([]byte, error) {
	identity, err := environmentIdentity()
	if err != nil {
		return nil, err
	}
	header := map[string]any{
		"kind":                "header",
		"version":             2,
		"id":                  id,
		"createdAt":           now.UnixMilli(),
		"cwd":                 cwd,
		"provider":            "openrouter",
		"model":               model(),
		"environmentIdentity": identity,
	}
	encoded, err := json.Marshal(header)
	return append(encoded, '\n'), err
}

func createSessionStoreWithID(now time.Time, id string) (*SessionStore, error) {
	encoded, err := encodeSessionHeader(now, id)
	if err != nil {
		return nil, err
	}
	dir := filepath.Join(cwd, ".tiny-agent", "sessions")
	if err := os.MkdirAll(dir, 0o700); err != nil {
		return nil, err
	}
	dir, err = filepath.EvalSymlinks(dir)
	if err != nil {
		return nil, err
	}
	stamp := now.UTC().Format("2006-01-02T15-04-05-000Z")
	path := filepath.Join(dir, stamp+"_"+id+".jsonl")
	file, err := os.OpenFile(path, os.O_CREATE|os.O_EXCL|os.O_RDWR, 0o600)
	if err != nil {
		return nil, err
	}
	_, err = file.Write(encoded)
	if err != nil {
		_ = file.Close()
		_ = os.Remove(path)
		return nil, err
	}
	state, err := reduceSession(encoded)
	if err != nil {
		_ = file.Close()
		_ = os.Remove(path)
		return nil, err
	}
	if err := os.Chmod(path, 0o600); err != nil {
		_ = file.Close()
		_ = os.Remove(path)
		return nil, err
	}
	sessionWriters.Lock()
	sessionWriters.paths[path] = true
	sessionWriters.Unlock()
	return &SessionStore{ID: id, Path: path, file: file, data: encoded, state: state}, nil
}

func openSessionStore(id string) (*SessionStore, error) {
	if _, ok := sessionID(id); !ok {
		return nil, fmt.Errorf("Invalid session ID: %s", id)
	}
	dir, err := filepath.EvalSymlinks(filepath.Join(cwd, ".tiny-agent", "sessions"))
	if err != nil {
		return nil, fmt.Errorf("Session not found: %s", id)
	}
	entries, err := os.ReadDir(dir)
	if err != nil {
		return nil, err
	}
	matches := []string{}
	for _, entry := range entries {
		if entry.Type()&os.ModeSymlink == 0 && entry.Type().IsRegular() && strings.HasSuffix(entry.Name(), "_"+id+".jsonl") {
			matches = append(matches, filepath.Join(dir, entry.Name()))
		}
	}
	if len(matches) == 0 {
		return nil, fmt.Errorf("Session not found: %s", id)
	}
	if len(matches) > 1 {
		return nil, fmt.Errorf("Duplicate session ID: %s", id)
	}
	path := matches[0]
	realPath, err := filepath.EvalSymlinks(path)
	if err != nil || filepath.Dir(realPath) != dir {
		return nil, fmt.Errorf("Unsafe session path: %s", id)
	}
	sessionWriters.Lock()
	if sessionWriters.paths[realPath] {
		sessionWriters.Unlock()
		return nil, fmt.Errorf("Session is already open for writing: %s", id)
	}
	sessionWriters.paths[realPath] = true
	sessionWriters.Unlock()
	file, err := os.OpenFile(realPath, os.O_RDWR|os.O_APPEND|syscall.O_NOFOLLOW, 0)
	if err != nil {
		sessionWriters.Lock()
		delete(sessionWriters.paths, realPath)
		sessionWriters.Unlock()
		return nil, err
	}
	failed := true
	defer func() {
		if failed {
			_ = file.Close()
			sessionWriters.Lock()
			delete(sessionWriters.paths, realPath)
			sessionWriters.Unlock()
		}
	}()
	data, err := io.ReadAll(file)
	if err != nil {
		_ = file.Close()
		return nil, err
	}
	state, err := reduceSession(data)
	if err != nil {
		_ = file.Close()
		return nil, err
	}
	if state.Header.ID != id {
		_ = file.Close()
		return nil, errors.New("session filename does not match header")
	}
	if state.RepairedLength != len(data) {
		if err := file.Truncate(int64(state.RepairedLength)); err != nil {
			_ = file.Close()
			return nil, err
		}
		data = data[:state.RepairedLength]
	}
	if _, err := file.Seek(0, 2); err != nil {
		_ = file.Close()
		return nil, err
	}
	if err := file.Chmod(0o600); err != nil {
		_ = file.Close()
		return nil, err
	}
	failed = false
	return &SessionStore{ID: id, Path: realPath, file: file, data: data, state: state}, nil
}

func (s *SessionStore) NewID(now time.Time) string { return uuid7(now) }

func (s *SessionStore) ObserveCommits(observer func([]map[string]any)) {
	s.mu.Lock()
	defer s.mu.Unlock()
	s.onCommitted = observer
}

func (s *SessionStore) State() sessionState {
	s.mu.Lock()
	defer s.mu.Unlock()
	return s.state
}

func (s *SessionStore) LatestAssistantUsage() (Usage, bool) {
	usage := s.State().latestAssistantUsage
	if usage == nil {
		return Usage{}, false
	}
	return *usage, true
}

func (s *SessionStore) Commit(facts []map[string]any) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.closed {
		return errors.New("session is closed")
	}
	if len(facts) == 0 {
		return errors.New("session transaction must not be empty")
	}
	now := time.Now()
	transaction := make([]map[string]any, len(facts))
	for index, fact := range facts {
		cloned := make(map[string]any, len(fact)+3)
		maps.Copy(cloned, fact)
		if _, exists := cloned["id"]; !exists {
			cloned["id"] = uuid7(now.Add(time.Duration(index) * time.Nanosecond))
		}
		cloned["seq"] = s.state.nextSeq + index
		if _, exists := cloned["timestamp"]; !exists {
			cloned["timestamp"] = now.UnixMilli()
		}
		transaction[index] = cloned
	}
	encoded, err := json.Marshal(transaction)
	if err != nil {
		return err
	}
	encoded = append(encoded, '\n')
	candidate := append(bytes.Clone(s.data), encoded...)
	state, err := reduceSession(candidate)
	if err != nil {
		return err
	}
	if s.file != nil {
		if _, err := s.file.Write(encoded); err != nil {
			return err
		}
	}
	s.data, s.state = candidate, state
	notifyCommitted(s.onCommitted, transaction)
	return nil
}

func notifyCommitted(observer func([]map[string]any), facts []map[string]any) {
	if observer == nil {
		return
	}
	defer func() { _ = recover() }()
	observer(facts)
}

func (s *SessionStore) Close() error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.closed {
		return nil
	}
	s.closed = true
	if s.file == nil {
		return nil
	}
	err := s.file.Close()
	sessionWriters.Lock()
	delete(sessionWriters.paths, s.Path)
	sessionWriters.Unlock()
	return err
}

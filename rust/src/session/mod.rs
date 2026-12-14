use std::collections::HashSet;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value};

use crate::session_reducer::{SessionState, reduce_session};

pub mod facts;
use crate::{UsageJSON, uuid7, uuid7_at};

pub type SessionFact = Map<String, Value>;
type CommittedObserver = Arc<dyn Fn(&[SessionFact]) + Send + Sync>;

static WRITERS: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();

fn writers() -> &'static Mutex<HashSet<PathBuf>> {
    WRITERS.get_or_init(|| Mutex::new(HashSet::new()))
}

pub fn environment_identity(cwd: &Path) -> Result<String, String> {
    if let Ok(value) = std::env::var("TINY_AGENT_ENVIRONMENT_IDENTITY")
        && !value.trim().is_empty()
    {
        return Ok(value.trim().to_string());
    }
    fs::canonicalize(cwd)
        .map(|path| path.to_string_lossy().into_owned())
        .map_err(|error| error.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditionalAppend {
    Appended,
    Aborted,
    Inactive,
}

#[derive(Debug, Clone)]
pub struct CompactionSource {
    pub messages: Vec<(String, Value)>,
    pub compacted_entry_ids: Vec<String>,
    pub retained_entry_ids: Vec<String>,
}

#[derive(Clone)]
pub struct Session {
    pub id: String,
    pub path: PathBuf,
    inner: Arc<Mutex<StoreInner>>,
}

struct StoreInner {
    file: Option<File>,
    bytes: Vec<u8>,
    next_seq: u64,
    state: SessionState,
    observer: CommittedObserver,
    closed: bool,
}

impl Session {
    pub fn create_new(cwd: &Path, model: &str) -> Result<Self, String> {
        Self::create_at(cwd, model, SystemTime::now())
    }

    pub fn create_at(cwd: &Path, model: &str, now: SystemTime) -> Result<Self, String> {
        let millis = now
            .duration_since(UNIX_EPOCH)
            .map_err(|error| error.to_string())?
            .as_millis() as u64;
        let id = uuid7_at(millis);
        let directory = cwd.join(".tiny-agent/sessions");
        fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
        let directory = fs::canonicalize(directory).map_err(|error| error.to_string())?;
        let stamp = crate::timestamp_at(millis).replace([':', '.'], "-");
        let path = directory.join(format!("{stamp}_{id}.jsonl"));
        let header = serde_json::json!({
            "kind": "header",
            "version": 2,
            "id": id,
            "createdAt": millis,
            "cwd": fs::canonicalize(cwd).map_err(|error| error.to_string())?,
            "provider": "openrouter",
            "model": model,
            "environmentIdentity": environment_identity(cwd)?,
        });
        let mut bytes = serde_json::to_vec(&header).map_err(|error| error.to_string())?;
        bytes.push(b'\n');
        let mut file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(|error| error.to_string())?;
        if let Err(error) = file.write_all(&bytes) {
            let _ = fs::remove_file(&path);
            return Err(error.to_string());
        }
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))
            .map_err(|error| error.to_string())?;
        let state = reduce_session(&bytes).map_err(|error| error.to_string())?;
        writers().lock().unwrap().insert(path.clone());
        Ok(Self {
            id,
            path,
            inner: Arc::new(Mutex::new(StoreInner {
                file: Some(file),
                bytes,
                next_seq: 1,
                state,
                observer: Arc::new(|_| {}),
                closed: false,
            })),
        })
    }

    pub fn open(id: &str, cwd: &Path) -> Result<Self, String> {
        if !valid_session_id(id) {
            return Err(format!("Invalid session ID: {id}"));
        }
        let directory = fs::canonicalize(cwd.join(".tiny-agent/sessions"))
            .map_err(|_| format!("Session not found: {id}"))?;
        let suffix = format!("_{id}.jsonl");
        let mut matches = fs::read_dir(&directory)
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter(|entry| {
                        entry
                            .file_type()
                            .is_ok_and(|kind| kind.is_file() && !kind.is_symlink())
                    })
                    .map(|entry| entry.path())
                    .filter(|path| {
                        path.file_name()
                            .is_some_and(|name| name.to_string_lossy().ends_with(&suffix))
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if matches.len() != 1 {
            return Err(if matches.is_empty() {
                format!("Session not found: {id}")
            } else {
                format!("Duplicate session ID: {id}")
            });
        }
        let path = matches.remove(0);
        let canonical = fs::canonicalize(&path).map_err(|error| error.to_string())?;
        if canonical.parent() != Some(directory.as_path()) {
            return Err(format!("Unsafe session path: {id}"));
        }
        {
            let mut open = writers().lock().unwrap();
            if !open.insert(canonical.clone()) {
                return Err(format!("Session is already open for writing: {id}"));
            }
        }
        let result = (|| {
            let mut file = OpenOptions::new()
                .read(true)
                .write(true)
                .custom_flags(libc::O_NOFOLLOW)
                .open(&canonical)
                .map_err(|error| error.to_string())?;
            let mut bytes = Vec::new();
            file.read_to_end(&mut bytes)
                .map_err(|error| error.to_string())?;
            let state = reduce_session(&bytes).map_err(|error| error.to_string())?;
            if state.header.id != id {
                return Err("session filename does not match header".into());
            }
            if state.repaired_length != bytes.len() {
                file.set_len(state.repaired_length as u64)
                    .map_err(|error| error.to_string())?;
                bytes.truncate(state.repaired_length);
            }
            file.seek(SeekFrom::End(0))
                .map_err(|error| error.to_string())?;
            file.set_permissions(fs::Permissions::from_mode(0o600))
                .map_err(|error| error.to_string())?;
            let next_seq = parse_facts(&bytes)?.len() as u64 + 1;
            Ok(Self {
                id: id.to_string(),
                path: canonical.clone(),
                inner: Arc::new(Mutex::new(StoreInner {
                    file: Some(file),
                    bytes,
                    next_seq,
                    state,
                    observer: Arc::new(|_| {}),
                    closed: false,
                })),
            })
        })();
        if result.is_err() {
            writers().lock().unwrap().remove(&canonical);
        }
        result
    }

    pub fn allocate_id(&self) -> String {
        uuid7()
    }

    pub fn observe_commits(&self, observer: CommittedObserver) {
        self.inner.lock().unwrap().observer = observer;
    }

    pub fn append(&self, facts: Vec<SessionFact>) -> Result<Vec<SessionFact>, String> {
        let mut inner = self.inner.lock().unwrap();
        append_locked(&mut inner, facts)
    }

    pub fn append_unless_abort_requested(
        &self,
        facts: Vec<SessionFact>,
        aborted_facts: Vec<SessionFact>,
    ) -> Result<bool, String> {
        let mut inner = self.inner.lock().unwrap();
        let aborted = matches!(
            inner.state.operation,
            crate::session_reducer::OperationState::Run {
                abort_requested: true,
                ..
            } | crate::session_reducer::OperationState::Compaction {
                abort_requested: true,
                ..
            }
        );
        if aborted {
            if !aborted_facts.is_empty() {
                append_locked(&mut inner, aborted_facts)?;
            }
            return Ok(false);
        }
        append_locked(&mut inner, facts)?;
        Ok(true)
    }

    pub fn append_abort_if_active(
        &self,
        operation_id: &str,
        fact: SessionFact,
    ) -> Result<(), String> {
        let mut inner = self.inner.lock().unwrap();
        let should_append = match &inner.state.operation {
            crate::session_reducer::OperationState::Run {
                operation_id: active,
                abort_requested,
                ..
            }
            | crate::session_reducer::OperationState::Compaction {
                operation_id: active,
                abort_requested,
                ..
            } => active == operation_id && !abort_requested,
            crate::session_reducer::OperationState::Idle => false,
        };
        if should_append {
            append_locked(&mut inner, vec![fact])?;
        }
        Ok(())
    }

    pub fn admit_compaction_attempt(
        &self,
        operation_id: &str,
        attempt: SessionFact,
        aborted_finish: SessionFact,
    ) -> Result<ConditionalAppend, String> {
        let mut inner = self.inner.lock().unwrap();
        match &inner.state.operation {
            crate::session_reducer::OperationState::Compaction {
                operation_id: active,
                abort_requested: false,
                ..
            } if active == operation_id => {
                append_locked(&mut inner, vec![attempt])?;
                Ok(ConditionalAppend::Appended)
            }
            crate::session_reducer::OperationState::Compaction {
                operation_id: active,
                abort_requested: true,
                step: None,
                ..
            } if active == operation_id => {
                append_locked(&mut inner, vec![aborted_finish])?;
                Ok(ConditionalAppend::Aborted)
            }
            crate::session_reducer::OperationState::Compaction {
                operation_id: active,
                abort_requested: true,
                ..
            } if active == operation_id => Ok(ConditionalAppend::Aborted),
            _ => Ok(ConditionalAppend::Inactive),
        }
    }

    pub fn settle_compaction_attempt(
        &self,
        operation_id: &str,
        attempt_id: &str,
        completed_facts: Vec<SessionFact>,
        aborted_facts: Vec<SessionFact>,
    ) -> Result<ConditionalAppend, String> {
        let mut inner = self.inner.lock().unwrap();
        let Some((active_operation, abort_requested, active_attempt, attempting)) =
            (match &inner.state.operation {
                crate::session_reducer::OperationState::Compaction {
                    operation_id,
                    abort_requested,
                    step,
                    ..
                } => Some((
                    operation_id,
                    *abort_requested,
                    step.as_ref().map(|step| step.attempt_id.as_str()),
                    step.as_ref()
                        .is_some_and(|step| step.status == "attempting"),
                )),
                _ => None,
            })
        else {
            return Ok(ConditionalAppend::Inactive);
        };
        if active_operation != operation_id || active_attempt != Some(attempt_id) || !attempting {
            return Ok(ConditionalAppend::Inactive);
        }
        if abort_requested {
            append_locked(&mut inner, aborted_facts)?;
            return Ok(ConditionalAppend::Aborted);
        }
        append_locked(&mut inner, completed_facts)?;
        Ok(ConditionalAppend::Appended)
    }

    pub fn finish_compaction(
        &self,
        operation_id: &str,
        final_fact: SessionFact,
    ) -> Result<ConditionalAppend, String> {
        let mut inner = self.inner.lock().unwrap();
        let should_finish = matches!(
            &inner.state.operation,
            crate::session_reducer::OperationState::Compaction {
                operation_id: active,
                step: Some(step),
                ..
            } if active == operation_id && step.status == "settled"
        );
        if should_finish {
            append_locked(&mut inner, vec![final_fact])?;
            return Ok(ConditionalAppend::Appended);
        }
        Ok(ConditionalAppend::Inactive)
    }

    fn facts(&self) -> Result<Vec<Value>, String> {
        let inner = self.inner.lock().unwrap();
        if inner.closed {
            return Err("Session is closed".into());
        }
        parse_facts(&inner.bytes)
    }

    pub fn compaction_source(&self, operation_id: &str) -> Result<CompactionSource, String> {
        let facts = self.facts()?;
        let record = facts
            .iter()
            .rev()
            .map(|fact| &fact["record"])
            .find(|r| r["type"] == "compactionStarted" && r["operationId"] == operation_id)
            .ok_or("Compaction record missing")?;
        let input = &record["inputThroughEntryId"];
        let ids =
            |name: &str| serde_json::from_value(record[name].clone()).map_err(|e| e.to_string());
        Ok(CompactionSource {
            messages: message_source(&facts, Some(input)),
            compacted_entry_ids: ids("compactedEntryIds")?,
            retained_entry_ids: ids("retainedEntryIds")?,
        })
    }

    pub fn message_source(&self) -> Result<Vec<(String, Value)>, String> {
        Ok(message_source(&self.facts()?, None))
    }

    pub fn latest_assistant_usage(&self) -> Result<Option<UsageJSON>, String> {
        let facts = self.facts()?;
        let Some(entry) = facts
            .iter()
            .rev()
            .map(|f| &f["entry"])
            .find(|e| e["type"] == "compaction" || e["message"]["role"] == "assistant")
        else {
            return Ok(None);
        };
        let Some(attempt) = entry["attemptId"]
            .as_str()
            .filter(|_| entry["type"] == "message")
        else {
            return Ok(None);
        };
        facts
            .iter()
            .rev()
            .find(|f| f["kind"] == "usage" && f["attemptId"] == attempt)
            .map(|f| serde_json::from_value(f["usage"].clone()).map_err(|e| e.to_string()))
            .transpose()
    }

    pub fn load(&self) -> Result<SessionState, String> {
        let inner = self.inner.lock().unwrap();
        if inner.closed {
            return Err("Session is closed".into());
        }
        Ok(inner.state.clone())
    }

    pub fn close(&self) -> Result<(), String> {
        let mut inner = self.inner.lock().unwrap();
        if inner.closed {
            return Ok(());
        }
        if let Some(mut file) = inner.file.take() {
            file.flush().map_err(|error| error.to_string())?;
        }
        inner.closed = true;
        writers().lock().unwrap().remove(&self.path);
        Ok(())
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if Arc::strong_count(&self.inner) == 1
            && let Ok(inner) = self.inner.lock()
            && !inner.closed
        {
            writers().lock().unwrap().remove(&self.path);
        }
    }
}

fn append_locked(
    inner: &mut StoreInner,
    facts: Vec<SessionFact>,
) -> Result<Vec<SessionFact>, String> {
    if facts.is_empty() {
        return Err("Session transaction must not be empty".into());
    }
    if inner.closed {
        return Err("Session is closed".into());
    }
    let timestamp = now_millis();
    let mut committed = Vec::with_capacity(facts.len());
    for (index, mut fact) in facts.into_iter().enumerate() {
        fact.entry("id").or_insert_with(|| Value::String(uuid7()));
        fact.insert("seq".into(), Value::from(inner.next_seq + index as u64));
        fact.entry("timestamp")
            .or_insert_with(|| Value::from(timestamp));
        committed.push(fact);
    }
    let value = if committed.len() == 1 {
        Value::Object(committed[0].clone())
    } else {
        Value::Array(committed.iter().cloned().map(Value::Object).collect())
    };
    let mut line = serde_json::to_vec(&value).map_err(|error| error.to_string())?;
    line.push(b'\n');
    let mut candidate = inner.bytes.clone();
    candidate.extend_from_slice(&line);
    let state = reduce_session(&candidate).map_err(|error| error.to_string())?;
    inner
        .file
        .as_mut()
        .unwrap()
        .write_all(&line)
        .map_err(|error| error.to_string())?;
    inner.bytes = candidate;
    inner.next_seq += committed.len() as u64;
    inner.state = state;
    let observer = inner.observer.clone();
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| observer(&committed)));
    Ok(committed)
}

fn parse_facts(bytes: &[u8]) -> Result<Vec<Value>, String> {
    let mut facts = Vec::new();
    for line in bytes
        .split(|&b| b == b'\n')
        .skip(1)
        .filter(|line| !line.is_empty())
    {
        match serde_json::from_slice(line).map_err(|e| e.to_string())? {
            Value::Array(transaction) => facts.extend(transaction),
            fact => facts.push(fact),
        }
    }
    Ok(facts)
}

fn message_source(facts: &[Value], through: Option<&Value>) -> Vec<(String, Value)> {
    let mut messages = Vec::new();
    for fact in facts {
        let entry = &fact["entry"];
        if entry["type"] == "message" {
            messages.push((
                fact["id"].as_str().unwrap().to_owned(),
                entry["message"].clone(),
            ));
        }
        if Some(&fact["id"]) == through {
            break;
        }
    }
    messages
}

fn valid_session_id(value: &str) -> bool {
    let bytes = value.as_bytes();
    value.len() == 36
        && [8, 13, 18, 23].iter().all(|index| bytes[*index] == b'-')
        && bytes[14] == b'7'
        && matches!(bytes[19], b'8' | b'9' | b'a' | b'b' | b'A' | b'B')
        && bytes
            .iter()
            .enumerate()
            .all(|(index, byte)| [8, 13, 18, 23].contains(&index) || byte.is_ascii_hexdigit())
}

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

use std::fs;
use std::path::PathBuf;

use serde::Deserialize;
use serde_json::{Value, json};
use tiny_agent_rust::session_reducer::{CorruptionCode, reduce_session};

#[test]
fn rejects_positional_usage_in_a_transaction() {
    let source =
        include_str!("../../schemas/session/fixtures/compaction-property-order-equivalent.jsonl");
    reduce_session(source.as_bytes()).unwrap();
    let malformed = source.replacen(
        r#""usage":{"cacheRead":3,"cacheWrite":0,"input":10,"output":2}"#,
        r#""usage":[10,2,3,0]"#,
        1,
    );
    let error = reduce_session(malformed.as_bytes()).unwrap_err();
    assert_eq!(error.code, CorruptionCode::InvalidFact);
}

#[derive(Deserialize)]
struct Manifest {
    fixtures: Vec<Fixture>,
}

#[derive(Deserialize)]
struct Fixture {
    name: String,
    file: String,
    expected: String,
}

#[test]
fn reduces_all_session_reducer_golden_fixtures() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../schemas/session/fixtures");
    let manifest: Manifest =
        serde_json::from_slice(&fs::read(root.join("manifest.json")).unwrap()).unwrap();
    assert!(!manifest.fixtures.is_empty());

    for fixture in manifest.fixtures {
        let bytes = fs::read(root.join(&fixture.file)).unwrap();
        let expected: Value =
            serde_json::from_slice(&fs::read(root.join(&fixture.expected)).unwrap()).unwrap();
        let actual = match reduce_session(&bytes) {
            Ok(state) => json!({ "ok": true, "state": state }),
            Err(error) => {
                let mut value = json!({ "code": error.code.as_str(), "line": error.line });
                if let Some(seq) = error.seq {
                    value["seq"] = json!(seq);
                }
                json!({ "ok": false, "error": value })
            }
        };
        assert_eq!(actual, expected, "fixture {}", fixture.name);
    }
}

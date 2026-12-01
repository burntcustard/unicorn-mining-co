use crate::specs::Catalog;
use std::collections::HashMap;

use super::*;
use crate::protocol::snapshot_fixture::{edge_snapshot, field, full_snapshot, module_snapshots};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn recorded_packets() -> Result<HashMap<String, String>, serde_json::Error> {
    // Fixed wire recordings for byte-for-byte comparison.
    serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../tests/fixtures/snapshots.json"
    )))
}

#[test]
fn snapshots_match_wire_recordings() -> TestResult {
    let catalog = Catalog::load()?;
    let expected = recorded_packets()?;
    assert_eq!(full_snapshot(&catalog)?, expected["snapshot"]);
    assert_eq!(edge_snapshot(&catalog)?, expected["edge"]);
    for (key, packet) in module_snapshots(&catalog)? {
        assert_eq!(packet, expected[key], "{key}");
    }
    Ok(())
}

#[test]
fn failed_append_leaves_previous_records_intact() -> TestResult {
    let catalog = Catalog::load()?;
    let f = &catalog.protocol.binary_field_ids;
    let values = [field(f.kind, FieldData::Text("missing kind"))];
    let record = EntityRecord {
        id: 1,
        values: &values,
    };
    let mut arena = vec![1, 2, 3];
    let result = append_entity_record_delta(&mut arena, &record, &catalog.protocol, None);

    assert_eq!(result, Err(ProtocolError::Snapshot));
    assert_eq!(arena, [1, 2, 3]);
    Ok(())
}

use std::fs;

use tempfile::tempdir;
use torpor::branches::BranchStore;
use torpor::graph::Graph;
use torpor::project::Project;
use torpor::types::{BranchId, BranchRecord, CheckpointId, EventKind, Priority};

#[test]
fn activation_writes_main_branch_event() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();

    let graph = Graph::open(&project).unwrap();
    let events = graph.read_events().unwrap();
    assert!(
        events
            .iter()
            .any(|event| matches!(event.kind, EventKind::ProjectActivated))
    );
}

#[test]
fn branch_created_records_parent_and_escape_lineage() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();

    let branch = BranchStore::open(&project)
        .unwrap()
        .create_continuation_branch(
            BranchId::new("main"),
            CheckpointId::new("main-0008"),
            BranchId::new("main"),
            CheckpointId::new("main-0010"),
            Some("safe retry".to_string()),
        )
        .unwrap();

    assert_ne!(branch.id.as_str(), "main");
    assert_eq!(branch.parent_branch.as_ref().unwrap().as_str(), "main");
    assert_eq!(
        branch.parent_checkpoint.as_ref().unwrap().as_str(),
        "main-0008"
    );
    assert_eq!(
        branch.escaped_from_checkpoint.as_ref().unwrap().as_str(),
        "main-0010"
    );

    let parent_path = dir
        .path()
        .join(".torpor/timelines")
        .join(branch.id.as_str())
        .join("parent.json");
    assert!(
        dir.path()
            .join(".torpor/timelines")
            .join(branch.id.as_str())
            .join("sessions")
            .is_dir()
    );
    let persisted: BranchRecord =
        serde_json::from_str(&fs::read_to_string(&parent_path).unwrap()).unwrap();
    assert_eq!(persisted.id, branch.id);
    assert_eq!(persisted.parent_branch.unwrap().as_str(), "main");
    assert_eq!(persisted.parent_checkpoint.unwrap().as_str(), "main-0008");
    assert_eq!(persisted.escaped_from_branch.unwrap().as_str(), "main");
    assert_eq!(
        persisted.escaped_from_checkpoint.unwrap().as_str(),
        "main-0010"
    );

    let persisted_json: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(parent_path).unwrap()).unwrap();
    assert!(persisted_json["created_at"].as_str().is_some());

    let events = Graph::open(&project).unwrap().read_events().unwrap();
    let created_event = events
        .iter()
        .find(|event| {
            matches!(
                &event.kind,
                EventKind::BranchCreated { branch: created } if created.id == branch.id
            )
        })
        .unwrap();
    assert_eq!(created_event.branch_id.as_ref(), Some(&branch.id));
}

#[test]
fn inactive_project_rejects_continuation_branch_without_directory_writes() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    project.set_active(false).unwrap();

    let result = BranchStore::open(&project)
        .unwrap()
        .create_continuation_branch(
            BranchId::new("main"),
            CheckpointId::new("main-0008"),
            BranchId::new("main"),
            CheckpointId::new("main-0010"),
            Some("blocked".to_string()),
        );

    let error = result.unwrap_err();
    assert!(error.to_string().contains("project is not activated"));

    let timelines_dir = dir.path().join(".torpor/timelines");
    let timeline_names: Vec<String> = fs::read_dir(timelines_dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(timeline_names, vec!["main"]);
}

#[test]
fn checkpoint_created_event_round_trips_with_checked_priority() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    let graph = Graph::open(&project).unwrap();

    graph
        .append_for_branch(
            Some(BranchId::new("main")),
            EventKind::CheckpointCreated {
                checkpoint_id: CheckpointId::new("main-0011"),
                priority: Priority::new(3).unwrap(),
                message: "safe point".to_string(),
            },
        )
        .unwrap();

    let events = graph.read_events().unwrap();
    let checkpoint_event = events
        .iter()
        .find(|event| {
            matches!(
                &event.kind,
                EventKind::CheckpointCreated { priority, .. } if priority.value() == 3
            )
        })
        .unwrap();
    assert_eq!(
        checkpoint_event.branch_id.as_ref(),
        Some(&BranchId::new("main"))
    );

    let raw = fs::read_to_string(dir.path().join(".torpor/graph/events.jsonl")).unwrap();
    let checkpoint_event = raw
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .find(|event| event["kind"]["type"] == "checkpoint_created")
        .unwrap();
    assert!(checkpoint_event["timestamp"].as_str().is_some());
}

#[test]
fn invalid_persisted_checkpoint_priority_is_rejected() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    let events_path = dir.path().join(".torpor/graph/events.jsonl");
    fs::write(
        events_path,
        r#"{"id":"bad-priority","timestamp":"2026-05-12T00:00:00Z","branch_id":null,"kind":{"type":"checkpoint_created","checkpoint_id":"main-0011","priority":9,"message":"bad"}}"#,
    )
    .unwrap();

    assert!(Graph::open(&project).unwrap().read_events().is_err());
}

#[test]
fn invalid_persisted_event_with_extra_top_level_field_is_rejected() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    let events_path = dir.path().join(".torpor/graph/events.jsonl");
    fs::write(
        events_path,
        r#"{"id":"extra-event-field","timestamp":"2026-05-12T00:00:00Z","branch_id":null,"kind":{"type":"project_activated"},"unexpected":"field"}"#,
    )
    .unwrap();

    assert!(Graph::open(&project).unwrap().read_events().is_err());
}

#[test]
fn invalid_persisted_event_kind_with_extra_payload_field_is_rejected() {
    let dir = tempdir().unwrap();
    let project = Project::at(dir.path());
    project.activate().unwrap();
    let events_path = dir.path().join(".torpor/graph/events.jsonl");
    fs::write(
        events_path,
        r#"{"id":"extra-kind-field","timestamp":"2026-05-12T00:00:00Z","branch_id":null,"kind":{"type":"checkpoint_created","checkpoint_id":"main-0011","priority":3,"message":"safe","unexpected":"field"}}"#,
    )
    .unwrap();

    assert!(Graph::open(&project).unwrap().read_events().is_err());
}

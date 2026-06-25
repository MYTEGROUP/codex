use super::*;
use crate::context::ObjectiveLedgerItem;
use crate::context::ObjectivePlanLedgerSnapshot;
use crate::context::ObjectivePlanPacket;

#[test]
fn plan_ledger_context_renders_items_as_evidence_only() {
    let snapshot = ObjectivePlanLedgerSnapshot {
        updated_turn_id: "turn-1".to_string(),
        latest_packet: Some(ObjectivePlanPacket {
            schema_version: "myte.objective_plan.v1".to_string(),
            plan_type: "multi_file_task".to_string(),
            objective: "Create two files".to_string(),
            visible_plan: vec!["Create files".to_string(), "Verify files".to_string()],
            requested_outputs: vec!["a.txt".to_string(), "b.txt".to_string()],
            ledger_items: vec![ObjectiveLedgerItem {
                id: "item-001".to_string(),
                status: "planned".to_string(),
                title: "Create a.txt and b.txt".to_string(),
                evidence_needed: vec!["Read both files".to_string()],
            }],
            current_orbit: "Create the files first".to_string(),
            evidence_needed: vec!["Read both files".to_string()],
            completion_signals: vec!["Both files exist".to_string()],
            constraints: vec![],
            unknowns: vec!["None".to_string()],
        }),
    };

    let rendered = PlanLedgerContext::from_snapshot(&snapshot)
        .expect("ledger context should render")
        .render();

    assert!(rendered.contains("<codex_plan_ledger>"));
    assert!(rendered.contains("Create a.txt and b.txt"));
    assert!(rendered.contains("evidence_only: yes"));
    assert!(rendered.is_ascii());
}

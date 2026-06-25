use super::*;
use crate::context::ObjectiveLedgerItem;
use crate::context::ObjectivePlanPacket;

#[test]
fn objective_plan_context_renders_bounded_ascii() {
    let packet = ObjectivePlanPacket {
        schema_version: "myte.objective_plan.v1".to_string(),
        plan_type: "long_horizon_artifact".to_string(),
        objective: "Write cafe\u{e9} Report.md".to_string(),
        visible_plan: vec!["Plan".to_string()],
        requested_outputs: vec!["Report.md".to_string()],
        ledger_items: vec![ObjectiveLedgerItem {
            id: "item-001".to_string(),
            status: "planned".to_string(),
            title: "Write report".to_string(),
            evidence_needed: vec!["Read sources".to_string()],
        }],
        current_orbit: "Start incrementally".to_string(),
        evidence_needed: vec!["Read source files".to_string()],
        completion_signals: vec!["Report.md exists".to_string()],
        constraints: vec!["ASCII unless source requires otherwise".to_string()],
        unknowns: vec![],
    };

    let rendered = ObjectivePlanContext::from_packet(&packet)
        .expect("context should render")
        .render();

    assert!(rendered.contains("<codex_objective_plan>"));
    assert!(rendered.contains("Report.md"));
    assert!(rendered.contains("evidence_only: yes"));
    assert!(rendered.is_ascii());
}

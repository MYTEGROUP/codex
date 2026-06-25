use super::*;

#[test]
fn parses_json_packet_with_surrounding_text() {
    let packet = parse_objective_plan_packet(
        r#"prefix
        {
          "schema_version": "myte.objective_plan.v1",
          "plan_type": "small_file_task",
          "objective": "Create README.md",
          "visible_plan": ["Create README.md", "Verify README.md"],
          "requested_outputs": ["README.md"],
          "ledger_items": [
            {
              "id": "item-001",
              "status": "planned",
              "title": "Create README.md",
              "evidence_needed": ["Read README.md"]
            }
          ],
          "current_orbit": "Create the file",
          "evidence_needed": ["Read the file"],
          "completion_signals": ["README.md exists"],
          "constraints": ["ASCII"],
          "unknowns": []
        }
        suffix"#,
    )
    .expect("packet should parse");

    assert_eq!(packet.plan_type, "small_file_task");
    assert_eq!(packet.requested_outputs, vec!["README.md"]);
    assert_eq!(
        visible_plan_text(&packet),
        "1. Create README.md\n2. Verify README.md"
    );
}

#[test]
fn fallback_preserves_named_outputs_and_is_ascii() {
    let mut packet = ObjectivePlanPacket::fallback_from_user_texts(&[String::from(
        "Create docs/Overview.md with cafe\u{e9} context.",
    )])
    .expect("fallback should exist");
    packet.normalize();

    assert!(packet.objective.is_ascii());
    assert!(
        packet
            .requested_outputs
            .contains(&"docs/Overview.md".to_string())
    );
    assert!(!packet.visible_plan.is_empty());
    assert!(!packet.ledger_items.is_empty());
}

#[test]
fn user_text_extraction_ignores_empty_input() {
    let texts = user_texts_from_turn_input(&[]);
    assert!(texts.is_empty());
}

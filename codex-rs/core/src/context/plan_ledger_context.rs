use super::ContextualUserFragment;
use super::ObjectivePlanLedgerSnapshot;
use codex_utils_string::take_bytes_at_char_boundary;

const CONTEXT_START_MARKER: &str = "<codex_plan_ledger>";
const CONTEXT_END_MARKER: &str = "</codex_plan_ledger>";
const MAX_BODY_BYTES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PlanLedgerContext {
    body: String,
}

impl PlanLedgerContext {
    pub(crate) fn from_snapshot(snapshot: &ObjectivePlanLedgerSnapshot) -> Option<Self> {
        let packet = snapshot.latest_packet.as_ref()?;
        let mut body = String::new();
        body.push_str("plan ledger\n");
        body.push_str("- source: durable objective ledger for this Codex thread\n");
        body.push_str("- purpose: preserve remaining work across native model turns\n");
        body.push_str("- evidence_only: yes; do not mechanically decide completion\n");
        body.push_str(&format!(
            "- updated_turn: {}\n",
            sanitize_value(&snapshot.updated_turn_id)
        ));
        body.push_str("- current_orbit: |\n");
        for line in packet.current_orbit.lines().take(8) {
            body.push_str(&format!("  {}\n", sanitize_value(line)));
        }

        body.push_str("- items:\n");
        for item in packet.ledger_items.iter().take(20) {
            body.push_str(&format!("  - id: {}\n", sanitize_value(&item.id)));
            body.push_str(&format!("    status: {}\n", sanitize_value(&item.status)));
            body.push_str(&format!("    title: {}\n", sanitize_value(&item.title)));
            if !item.evidence_needed.is_empty() {
                body.push_str("    evidence_needed:\n");
                for evidence in item.evidence_needed.iter().take(5) {
                    body.push_str(&format!("      - {}\n", sanitize_value(evidence)));
                }
            }
        }

        if packet.ledger_items.len() > 20 {
            body.push_str(&format!(
                "- truncated_items: {}\n",
                packet.ledger_items.len() - 20
            ));
        }

        if !packet.unknowns.is_empty() {
            body.push_str("- unknowns:\n");
            for unknown in packet.unknowns.iter().take(8) {
                body.push_str(&format!("  - {}\n", sanitize_value(unknown)));
            }
        }

        if body.len() > MAX_BODY_BYTES {
            let truncated = take_bytes_at_char_boundary(&body, MAX_BODY_BYTES);
            body = format!("{truncated}\n- truncated: yes\n");
        }

        Some(Self { body })
    }
}

impl ContextualUserFragment for PlanLedgerContext {
    fn role(&self) -> &'static str {
        "developer"
    }

    fn markers(&self) -> (&'static str, &'static str) {
        Self::type_markers()
    }

    fn type_markers() -> (&'static str, &'static str) {
        (CONTEXT_START_MARKER, CONTEXT_END_MARKER)
    }

    fn body(&self) -> String {
        format!("\n{}\n", self.body)
    }
}

fn sanitize_value(value: impl AsRef<str>) -> String {
    value
        .as_ref()
        .chars()
        .map(|ch| {
            if ch.is_ascii_graphic() || ch == ' ' || ch == '\n' {
                ch
            } else {
                '?'
            }
        })
        .collect()
}

#[cfg(test)]
#[path = "plan_ledger_context_tests.rs"]
mod tests;

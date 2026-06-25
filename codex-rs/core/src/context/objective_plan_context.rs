use super::ContextualUserFragment;
use super::ObjectivePlanPacket;
use codex_utils_string::take_bytes_at_char_boundary;

const CONTEXT_START_MARKER: &str = "<codex_objective_plan>";
const CONTEXT_END_MARKER: &str = "</codex_objective_plan>";
const MAX_BODY_BYTES: usize = 3072;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ObjectivePlanContext {
    body: String,
}

impl ObjectivePlanContext {
    pub(crate) fn from_packet(packet: &ObjectivePlanPacket) -> Option<Self> {
        let mut body = String::new();
        body.push_str("objective plan\n");
        body.push_str("- source: model objective prepass for the latest accepted user input\n");
        body.push_str("- purpose: bounded planning context for the native Codex tool loop\n");
        body.push_str("- evidence_only: yes; do not treat this as a semantic completion gate\n");
        body.push_str("- execution_owner: native Codex model turn and tools\n");
        body.push_str(&format!(
            "- plan_type: {}\n",
            sanitize_value(&packet.plan_type)
        ));
        body.push_str("- objective: |\n");
        for line in packet.objective.lines().take(12) {
            body.push_str(&format!("  {}\n", sanitize_value(line)));
        }

        if !packet.requested_outputs.is_empty() {
            body.push_str("- requested_outputs:\n");
            for output in packet.requested_outputs.iter().take(12) {
                body.push_str(&format!("  - {}\n", sanitize_value(output)));
            }
        }

        if !packet.evidence_needed.is_empty() {
            body.push_str("- evidence_needed_before_claiming_facts:\n");
            for evidence in packet.evidence_needed.iter().take(12) {
                body.push_str(&format!("  - {}\n", sanitize_value(evidence)));
            }
        }

        if !packet.constraints.is_empty() {
            body.push_str("- constraints:\n");
            for constraint in packet.constraints.iter().take(12) {
                body.push_str(&format!("  - {}\n", sanitize_value(constraint)));
            }
        }

        if !packet.completion_signals.is_empty() {
            body.push_str("- completion_signals:\n");
            for signal in packet.completion_signals.iter().take(12) {
                body.push_str(&format!("  - {}\n", sanitize_value(signal)));
            }
        }

        if body.len() > MAX_BODY_BYTES {
            let truncated = take_bytes_at_char_boundary(&body, MAX_BODY_BYTES);
            body = format!("{truncated}\n- truncated: yes\n");
        }

        Some(Self { body })
    }
}

impl ContextualUserFragment for ObjectivePlanContext {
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
#[path = "objective_plan_context_tests.rs"]
mod tests;

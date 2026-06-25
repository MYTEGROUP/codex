use std::sync::Arc;

use crate::client::ModelClientSession;
use crate::client_common::Prompt;
use crate::client_common::ResponseEvent;
use crate::context::ObjectiveLedgerItem;
use crate::context::ObjectivePlanLedgerSnapshot;
use crate::context::ObjectivePlanPacket;
use crate::context::default_ledger_status;
use crate::context::default_plan_type;
use crate::context::default_schema_version;
use crate::responses_metadata::CodexResponsesRequestKind;
use crate::session::TurnInput;
use crate::session::session::Session;
use crate::session::turn_context::TurnContext;
use codex_protocol::models::AgentMessageInputContent;
use codex_protocol::models::BaseInstructions;
use codex_protocol::models::ContentItem;
use codex_protocol::models::ResponseInputItem;
use codex_protocol::models::ResponseItem;
use codex_protocol::user_input::UserInput;
use codex_rollout_trace::InferenceTraceContext;
use codex_utils_string::take_bytes_at_char_boundary;
use futures::StreamExt;
use serde_json::Value;
use serde_json::json;
use tokio_util::sync::CancellationToken;
use tracing::warn;

const PREPASS_BASE_INSTRUCTIONS: &str = r#"You are a bounded objective planning prepass for a coding agent.
Return only valid JSON matching the requested schema.
Do not call tools. Do not answer the user. Do not claim work is done.
Infer a compact objective plan from the latest user prompt.
For tiny prompts, return a one-step or two-step plan.
For broad or long-horizon prompts, choose safe incremental execution without asking the user to downscope solely because the task is large.
Preserve named files and size/depth expectations as intent, not as hard mechanical gates.
Prefer evidence requirements that the main agent can satisfy with normal Codex tools.
"#;

const MAX_USER_PROMPT_BYTES: usize = 6000;
const MAX_PREPASS_OUTPUT_BYTES: usize = 12000;
const MAX_VISIBLE_PLAN_ITEMS: usize = 12;
const MAX_LEDGER_ITEMS: usize = 20;
const MAX_LIST_ITEMS: usize = 20;
const MAX_ITEM_BYTES: usize = 240;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ObjectivePlanLedgerState {
    latest_packet: Option<ObjectivePlanPacket>,
    updated_turn_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ObjectivePlanPrepassResult {
    pub(crate) packet: ObjectivePlanPacket,
    pub(crate) used_model_prepass: bool,
}

impl ObjectivePlanLedgerState {
    pub(crate) fn update_from_packet(
        &mut self,
        turn_id: impl Into<String>,
        packet: ObjectivePlanPacket,
    ) -> ObjectivePlanLedgerSnapshot {
        self.latest_packet = Some(packet);
        self.updated_turn_id = turn_id.into();
        self.snapshot()
    }

    pub(crate) fn snapshot(&self) -> ObjectivePlanLedgerSnapshot {
        ObjectivePlanLedgerSnapshot {
            latest_packet: self.latest_packet.clone(),
            updated_turn_id: self.updated_turn_id.clone(),
        }
    }
}

impl ObjectivePlanPacket {
    pub(crate) fn fallback_from_user_texts(user_texts: &[String]) -> Option<Self> {
        let prompt = joined_user_prompt(user_texts)?;
        let requested_outputs = extract_output_hints(&prompt);
        let objective = prompt_excerpt(&prompt, 900);
        let first_title = if requested_outputs.is_empty() {
            "Clarify objective, inspect required context, and complete the requested work"
                .to_string()
        } else {
            format!(
                "Create or update requested output(s): {}",
                requested_outputs.join(", ")
            )
        };
        let second_title =
            "Verify the result with direct evidence before claiming completion".to_string();

        let mut packet = Self {
            schema_version: default_schema_version(),
            plan_type: "model_prepass_fallback".to_string(),
            objective,
            visible_plan: vec![first_title.clone(), second_title.clone()],
            requested_outputs,
            ledger_items: vec![
                ObjectiveLedgerItem {
                    id: "item-001".to_string(),
                    status: "planned".to_string(),
                    title: first_title,
                    evidence_needed: vec![
                        "Use native Codex tools to inspect or edit the workspace as needed"
                            .to_string(),
                    ],
                },
                ObjectiveLedgerItem {
                    id: "item-002".to_string(),
                    status: "planned".to_string(),
                    title: second_title,
                    evidence_needed: vec![
                        "Read changed files or command output before finalizing".to_string(),
                    ],
                },
            ],
            current_orbit: "Start with the first ledger item and continue through the remaining ledger without asking to proceed unless blocked.".to_string(),
            evidence_needed: vec![
                "Direct file reads, command output, or tool results for factual claims".to_string(),
            ],
            completion_signals: vec![
                "Requested artifacts exist or requested explanation is grounded in inspected sources"
                    .to_string(),
                "Any remaining blocker is concrete and reported clearly".to_string(),
            ],
            constraints: vec![
                "Keep execution inside the native Codex tool loop".to_string(),
                "Treat size/depth targets as intent; completeness matters more than exact counts"
                    .to_string(),
            ],
            unknowns: Vec::new(),
        };
        packet.normalize();
        Some(packet)
    }

    fn normalize(&mut self) {
        self.schema_version =
            sanitize_text_or_default(&self.schema_version, default_schema_version);
        self.plan_type = sanitize_text_or_default(&self.plan_type, default_plan_type);
        self.objective = sanitize_text(&self.objective);
        if self.objective.is_empty() {
            self.objective = "Complete the user's requested coding task.".to_string();
        }
        self.visible_plan = normalize_string_list(&self.visible_plan, MAX_VISIBLE_PLAN_ITEMS);
        self.requested_outputs = normalize_string_list(&self.requested_outputs, MAX_LIST_ITEMS);
        self.evidence_needed = normalize_string_list(&self.evidence_needed, MAX_LIST_ITEMS);
        self.completion_signals = normalize_string_list(&self.completion_signals, MAX_LIST_ITEMS);
        self.constraints = normalize_string_list(&self.constraints, MAX_LIST_ITEMS);
        self.unknowns = normalize_string_list(&self.unknowns, MAX_LIST_ITEMS);
        self.current_orbit = sanitize_text(&self.current_orbit);
        if self.current_orbit.is_empty() {
            self.current_orbit =
                "Execute the first incomplete ledger item through the native Codex tool loop."
                    .to_string();
        }

        self.ledger_items.truncate(MAX_LEDGER_ITEMS);
        for (index, item) in self.ledger_items.iter_mut().enumerate() {
            item.id = sanitize_text(&item.id);
            if item.id.is_empty() {
                item.id = format!("item-{:03}", index + 1);
            }
            item.status = sanitize_text_or_default(&item.status, default_ledger_status);
            item.title = sanitize_text(&item.title);
            if item.title.is_empty() {
                item.title = format!("Complete plan item {}", index + 1);
            }
            item.evidence_needed = normalize_string_list(&item.evidence_needed, 8);
        }

        if self.visible_plan.is_empty() {
            self.visible_plan = self
                .ledger_items
                .iter()
                .map(|item| item.title.clone())
                .take(MAX_VISIBLE_PLAN_ITEMS)
                .collect();
        }
        if self.ledger_items.is_empty() {
            self.ledger_items = self
                .visible_plan
                .iter()
                .enumerate()
                .map(|(index, title)| ObjectiveLedgerItem {
                    id: format!("item-{:03}", index + 1),
                    status: "planned".to_string(),
                    title: title.clone(),
                    evidence_needed: Vec::new(),
                })
                .collect();
        }
    }
}

pub(crate) async fn run_objective_plan_prepass(
    sess: &Arc<Session>,
    turn_context: &Arc<TurnContext>,
    user_texts: &[String],
    cancellation_token: CancellationToken,
) -> Option<ObjectivePlanPrepassResult> {
    let fallback = ObjectivePlanPacket::fallback_from_user_texts(user_texts)?;
    if cancellation_token.is_cancelled() {
        return Some(ObjectivePlanPrepassResult {
            packet: fallback,
            used_model_prepass: false,
        });
    }

    let prompt_text = build_prepass_user_prompt(user_texts);
    let input = ResponseItem::from(ResponseInputItem::Message {
        role: "user".to_string(),
        content: vec![ContentItem::InputText { text: prompt_text }],
        phase: None,
    });
    let prompt = Prompt {
        input: vec![input],
        tools: Vec::new(),
        parallel_tool_calls: false,
        base_instructions: BaseInstructions {
            text: PREPASS_BASE_INSTRUCTIONS.to_string(),
        },
        output_schema: Some(objective_plan_output_schema()),
        output_schema_strict: true,
    };

    let window_id = sess.current_window_id().await;
    let mut responses_metadata = turn_context.turn_metadata_state.to_responses_metadata(
        sess.installation_id.clone(),
        window_id,
        CodexResponsesRequestKind::Turn,
    );
    responses_metadata.extra.insert(
        "myte_request_phase".to_string(),
        "objective_plan_prepass".to_string(),
    );

    let mut client_session: ModelClientSession = sess.services.model_client.new_session();
    let trace_context = InferenceTraceContext::disabled();
    let stream = tokio::select! {
        _ = cancellation_token.cancelled() => {
            return Some(ObjectivePlanPrepassResult {
                packet: fallback,
                used_model_prepass: false,
            });
        }
        stream = client_session.stream(
            &prompt,
            &turn_context.model_info,
            &turn_context.session_telemetry,
            turn_context.reasoning_effort.clone(),
            turn_context.reasoning_summary,
            turn_context.config.service_tier.clone(),
            &responses_metadata,
            &trace_context,
        ) => stream,
    };

    let mut stream = match stream {
        Ok(stream) => stream,
        Err(err) => {
            warn!("objective plan prepass failed before streaming: {err:#}");
            return Some(ObjectivePlanPrepassResult {
                packet: fallback,
                used_model_prepass: false,
            });
        }
    };

    let mut response_text = String::new();
    loop {
        let event = tokio::select! {
            _ = cancellation_token.cancelled() => {
                return Some(ObjectivePlanPrepassResult {
                    packet: fallback,
                    used_model_prepass: false,
                });
            }
            event = stream.next() => event,
        };
        let Some(event) = event else {
            break;
        };

        match event {
            Ok(ResponseEvent::OutputItemDone(item)) => {
                if let Some(text) = response_item_text(&item) {
                    response_text.push_str(&text);
                    response_text.push('\n');
                    if response_text.len() > MAX_PREPASS_OUTPUT_BYTES {
                        response_text =
                            take_bytes_at_char_boundary(&response_text, MAX_PREPASS_OUTPUT_BYTES)
                                .to_string();
                        break;
                    }
                }
            }
            Ok(ResponseEvent::Completed { .. }) => break,
            Ok(_) => {}
            Err(err) => {
                warn!("objective plan prepass stream failed: {err:#}");
                return Some(ObjectivePlanPrepassResult {
                    packet: fallback,
                    used_model_prepass: false,
                });
            }
        }
    }

    match parse_objective_plan_packet(&response_text) {
        Some(mut packet) => {
            packet.normalize();
            Some(ObjectivePlanPrepassResult {
                packet,
                used_model_prepass: true,
            })
        }
        None => {
            warn!("objective plan prepass returned unparsable JSON");
            Some(ObjectivePlanPrepassResult {
                packet: fallback,
                used_model_prepass: false,
            })
        }
    }
}

pub(crate) fn user_texts_from_turn_input(input: &[TurnInput]) -> Vec<String> {
    input
        .iter()
        .filter_map(|input_item| match input_item {
            TurnInput::UserInput { content, .. } => Some(content.as_slice()),
            TurnInput::ResponseItem(_) | TurnInput::InterAgentCommunication(_) => None,
        })
        .flatten()
        .filter_map(|item| match item {
            UserInput::Text { text, .. } => Some(text.clone()),
            UserInput::Image { .. }
            | UserInput::LocalImage { .. }
            | UserInput::Skill { .. }
            | UserInput::Mention { .. } => None,
            _ => None,
        })
        .collect()
}

pub(crate) fn parse_objective_plan_packet(value: &str) -> Option<ObjectivePlanPacket> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }

    let json_text = if trimmed.starts_with('{') && trimmed.ends_with('}') {
        trimmed
    } else {
        let start = trimmed.find('{')?;
        let end = trimmed.rfind('}')?;
        if end <= start {
            return None;
        }
        &trimmed[start..=end]
    };

    serde_json::from_str::<ObjectivePlanPacket>(json_text).ok()
}

pub(crate) fn visible_plan_text(packet: &ObjectivePlanPacket) -> String {
    packet
        .visible_plan
        .iter()
        .take(MAX_VISIBLE_PLAN_ITEMS)
        .enumerate()
        .map(|(index, item)| format!("{}. {}", index + 1, sanitize_text(item)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn build_prepass_user_prompt(user_texts: &[String]) -> String {
    let prompt = joined_user_prompt(user_texts).unwrap_or_default();
    let prompt = if prompt.len() > MAX_USER_PROMPT_BYTES {
        format!(
            "{}\n[truncated]",
            take_bytes_at_char_boundary(&prompt, MAX_USER_PROMPT_BYTES)
        )
    } else {
        prompt
    };

    format!(
        "Latest user prompt:\n{}\n\nReturn a compact objective plan JSON packet. Do not include markdown fences.",
        prompt
    )
}

fn joined_user_prompt(user_texts: &[String]) -> Option<String> {
    let mut joined = String::new();
    for text in user_texts {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !joined.is_empty() {
            joined.push_str("\n\n");
        }
        joined.push_str(trimmed);
    }

    if joined.is_empty() {
        None
    } else {
        Some(sanitize_text(joined))
    }
}

fn response_item_text(item: &ResponseItem) -> Option<String> {
    match item {
        ResponseItem::Message { role, content, .. } if role == "assistant" => {
            let text = content
                .iter()
                .filter_map(|content| match content {
                    ContentItem::InputText { text } | ContentItem::OutputText { text } => {
                        Some(text.as_str())
                    }
                    ContentItem::InputImage { .. } => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            (!text.trim().is_empty()).then_some(text)
        }
        ResponseItem::AgentMessage { content, .. } => {
            let text = content
                .iter()
                .filter_map(|content| match content {
                    AgentMessageInputContent::InputText { text } => Some(text.as_str()),
                    AgentMessageInputContent::EncryptedContent { .. } => None,
                })
                .collect::<Vec<_>>()
                .join("\n");
            (!text.trim().is_empty()).then_some(text)
        }
        _ => None,
    }
}

fn objective_plan_output_schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": [
            "schema_version",
            "plan_type",
            "objective",
            "visible_plan",
            "requested_outputs",
            "ledger_items",
            "current_orbit",
            "evidence_needed",
            "completion_signals",
            "constraints",
            "unknowns"
        ],
        "properties": {
            "schema_version": { "type": "string" },
            "plan_type": { "type": "string" },
            "objective": { "type": "string" },
            "visible_plan": {
                "type": "array",
                "maxItems": MAX_VISIBLE_PLAN_ITEMS,
                "items": { "type": "string" }
            },
            "requested_outputs": {
                "type": "array",
                "maxItems": MAX_LIST_ITEMS,
                "items": { "type": "string" }
            },
            "ledger_items": {
                "type": "array",
                "maxItems": MAX_LEDGER_ITEMS,
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["id", "status", "title", "evidence_needed"],
                    "properties": {
                        "id": { "type": "string" },
                        "status": { "type": "string" },
                        "title": { "type": "string" },
                        "evidence_needed": {
                            "type": "array",
                            "maxItems": 8,
                            "items": { "type": "string" }
                        }
                    }
                }
            },
            "current_orbit": { "type": "string" },
            "evidence_needed": {
                "type": "array",
                "maxItems": MAX_LIST_ITEMS,
                "items": { "type": "string" }
            },
            "completion_signals": {
                "type": "array",
                "maxItems": MAX_LIST_ITEMS,
                "items": { "type": "string" }
            },
            "constraints": {
                "type": "array",
                "maxItems": MAX_LIST_ITEMS,
                "items": { "type": "string" }
            },
            "unknowns": {
                "type": "array",
                "maxItems": MAX_LIST_ITEMS,
                "items": { "type": "string" }
            }
        }
    })
}

fn extract_output_hints(prompt: &str) -> Vec<String> {
    let mut hints = Vec::new();
    for token in prompt.split(|ch: char| {
        ch.is_whitespace()
            || matches!(
                ch,
                '"' | '\'' | '`' | ',' | ';' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>'
            )
    }) {
        let Some(candidate) = normalize_output_hint(token) else {
            continue;
        };
        if !hints.iter().any(|existing| existing == &candidate) {
            hints.push(candidate);
        }
        if hints.len() >= MAX_LIST_ITEMS {
            break;
        }
    }
    hints
}

fn normalize_output_hint(token: &str) -> Option<String> {
    let normalized = token
        .trim()
        .trim_matches(|ch: char| matches!(ch, ':' | '.' | '!' | '?' | '#'))
        .trim_start_matches('@')
        .replace('\\', "/");

    if normalized.is_empty()
        || normalized.len() > 180
        || normalized.contains(' ')
        || normalized.contains("://")
    {
        return None;
    }

    let lower = normalized.to_ascii_lowercase();
    let looks_like_file = lower == ".gitignore"
        || [
            ".md", ".txt", ".json", ".jsonl", ".yaml", ".yml", ".toml", ".js", ".jsx", ".ts",
            ".tsx", ".py", ".rs", ".go", ".cs", ".java", ".html", ".css", ".scss", ".sql",
        ]
        .iter()
        .any(|suffix| lower.ends_with(suffix));

    looks_like_file.then(|| sanitize_text(normalized))
}

fn normalize_string_list(values: &[String], max_items: usize) -> Vec<String> {
    values
        .iter()
        .map(sanitize_text)
        .filter(|item| !item.trim().is_empty())
        .map(|item| {
            if item.len() > MAX_ITEM_BYTES {
                take_bytes_at_char_boundary(&item, MAX_ITEM_BYTES).to_string()
            } else {
                item
            }
        })
        .take(max_items)
        .collect()
}

fn prompt_excerpt(prompt: &str, max_bytes: usize) -> String {
    if prompt.len() > max_bytes {
        format!(
            "{}\n[truncated]",
            take_bytes_at_char_boundary(prompt, max_bytes)
        )
    } else {
        prompt.to_string()
    }
}

fn sanitize_text_or_default(value: &str, default: fn() -> String) -> String {
    let sanitized = sanitize_text(value);
    if sanitized.trim().is_empty() {
        default()
    } else {
        sanitized
    }
}

fn sanitize_text(value: impl AsRef<str>) -> String {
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
#[path = "objective_plan_prepass_tests.rs"]
mod tests;

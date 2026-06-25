use serde::Deserialize;
use serde::Serialize;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct ObjectivePlanPacket {
    #[serde(default = "default_schema_version")]
    pub(crate) schema_version: String,
    #[serde(default = "default_plan_type")]
    pub(crate) plan_type: String,
    #[serde(default)]
    pub(crate) objective: String,
    #[serde(default)]
    pub(crate) visible_plan: Vec<String>,
    #[serde(default)]
    pub(crate) requested_outputs: Vec<String>,
    #[serde(default)]
    pub(crate) ledger_items: Vec<ObjectiveLedgerItem>,
    #[serde(default)]
    pub(crate) current_orbit: String,
    #[serde(default)]
    pub(crate) evidence_needed: Vec<String>,
    #[serde(default)]
    pub(crate) completion_signals: Vec<String>,
    #[serde(default)]
    pub(crate) constraints: Vec<String>,
    #[serde(default)]
    pub(crate) unknowns: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) struct ObjectiveLedgerItem {
    #[serde(default)]
    pub(crate) id: String,
    #[serde(default = "default_ledger_status")]
    pub(crate) status: String,
    #[serde(default)]
    pub(crate) title: String,
    #[serde(default)]
    pub(crate) evidence_needed: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ObjectivePlanLedgerSnapshot {
    pub(crate) latest_packet: Option<ObjectivePlanPacket>,
    pub(crate) updated_turn_id: String,
}

pub(crate) fn default_schema_version() -> String {
    "myte.objective_plan.v1".to_string()
}

pub(crate) fn default_plan_type() -> String {
    "model_inferred".to_string()
}

pub(crate) fn default_ledger_status() -> String {
    "planned".to_string()
}

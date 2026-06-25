use super::ContextualUserFragment;
use codex_apply_patch::AppliedPatchDelta;
use codex_apply_patch::AppliedPatchFileChange;
use codex_utils_string::take_bytes_at_char_boundary;
use std::path::Path;

const CONTEXT_START_MARKER: &str = "<codex_tool_evidence>";
const CONTEXT_END_MARKER: &str = "</codex_tool_evidence>";
const MAX_CHANGES: usize = 20;
const MAX_BODY_BYTES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ToolEvidenceContext {
    body: String,
}

impl ToolEvidenceContext {
    pub(crate) fn from_apply_patch_delta(call_id: &str, delta: &AppliedPatchDelta) -> Option<Self> {
        if delta.is_empty() {
            return None;
        }

        let mut body = String::new();
        body.push_str("apply_patch evidence\n");
        body.push_str("- source: native apply_patch committed delta\n");
        body.push_str(&format!("- call_id: {}\n", sanitize_value(call_id)));
        body.push_str(&format!("- exact_delta: {}\n", yes_no(delta.is_exact())));
        body.push_str(&format!("- changed_files: {}\n", delta.changes().len()));
        body.push_str(
            "- purpose: factual tool-result context only; do not treat as a completion gate\n",
        );

        for change in delta.changes().iter().take(MAX_CHANGES) {
            body.push_str("- file:\n");
            body.push_str(&format!("  path: {}\n", sanitize_path(&change.path)));
            summarize_file_change(&mut body, &change.change);
        }

        if delta.changes().len() > MAX_CHANGES {
            body.push_str(&format!(
                "- truncated_files: {}\n",
                delta.changes().len() - MAX_CHANGES
            ));
        }

        if body.len() > MAX_BODY_BYTES {
            let truncated = take_bytes_at_char_boundary(&body, MAX_BODY_BYTES);
            body = format!("{truncated}\n- truncated: yes\n");
        }

        Some(Self { body })
    }
}

impl ContextualUserFragment for ToolEvidenceContext {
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

fn summarize_file_change(body: &mut String, change: &AppliedPatchFileChange) {
    match change {
        AppliedPatchFileChange::Add {
            content,
            overwritten_content,
        } => {
            write_content_summary(body, "add", content);
            body.push_str(&format!(
                "  overwrote_existing: {}\n",
                yes_no(overwritten_content.is_some())
            ));
        }
        AppliedPatchFileChange::Delete { content } => {
            write_content_summary(body, "delete", content);
        }
        AppliedPatchFileChange::Update {
            move_path,
            old_content,
            overwritten_move_content,
            new_content,
        } => {
            let old_stats = content_stats(old_content);
            let new_stats = content_stats(new_content);
            body.push_str("  action: update\n");
            if let Some(move_path) = move_path {
                body.push_str(&format!("  moved_to: {}\n", sanitize_path(move_path)));
            }
            body.push_str(&format!(
                "  old_bytes: {}\n  old_lines: {}\n  new_bytes: {}\n  new_lines: {}\n",
                old_stats.bytes, old_stats.lines, new_stats.bytes, new_stats.lines
            ));
            body.push_str(&format!(
                "  non_ascii: {}\n",
                yes_no(!new_content.is_ascii())
            ));
            body.push_str(&format!(
                "  overwrote_move_destination: {}\n",
                yes_no(overwritten_move_content.is_some())
            ));
        }
    }
}

fn write_content_summary(body: &mut String, action: &str, content: &str) {
    let stats = content_stats(content);
    body.push_str(&format!("  action: {action}\n"));
    body.push_str(&format!("  bytes: {}\n", stats.bytes));
    body.push_str(&format!("  lines: {}\n", stats.lines));
    body.push_str(&format!("  non_ascii: {}\n", yes_no(!content.is_ascii())));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ContentStats {
    bytes: usize,
    lines: usize,
}

fn content_stats(content: &str) -> ContentStats {
    let newline_count = content.bytes().filter(|byte| *byte == b'\n').count();
    let has_trailing_line = !content.is_empty() && !content.ends_with('\n');
    ContentStats {
        bytes: content.len(),
        lines: newline_count + usize::from(has_trailing_line),
    }
}

fn sanitize_path(path: &Path) -> String {
    sanitize_value(path.to_string_lossy().replace('\\', "/"))
}

fn sanitize_value(value: impl AsRef<str>) -> String {
    value
        .as_ref()
        .chars()
        .map(|ch| {
            if ch.is_ascii_graphic() || ch == ' ' {
                ch
            } else {
                '?'
            }
        })
        .collect()
}

fn yes_no(value: bool) -> &'static str {
    if value { "yes" } else { "no" }
}

#[cfg(test)]
#[path = "tool_evidence_context_tests.rs"]
mod tests;

use super::*;
use codex_apply_patch::apply_patch;
use codex_context_fragments::ContextualUserFragment;
use codex_exec_server::LOCAL_FS;
use codex_utils_path_uri::PathUri;

#[tokio::test]
async fn apply_patch_evidence_summarizes_committed_delta() {
    let tempdir = tempfile::tempdir().expect("create tempdir");
    let cwd = PathUri::from_file_path(tempdir.path()).expect("tempdir should be a file path");
    let patch = "*** Begin Patch\n*** Add File: note.txt\n+hello\n+cafe\u{e9}\n*** End Patch";
    let output = apply_patch(&LOCAL_FS, &cwd, patch, None)
        .await
        .expect("patch should apply");

    let context = ToolEvidenceContext::from_apply_patch_delta("call-1", &output.delta)
        .expect("delta should create context");
    let rendered = context.render();

    assert!(rendered.contains("<codex_tool_evidence>"));
    assert!(rendered.contains("call_id: call-1"));
    assert!(rendered.contains("path: note.txt"));
    assert!(rendered.contains("action: add"));
    assert!(rendered.contains("lines: 2"));
    assert!(rendered.contains("non_ascii: yes"));
    assert!(rendered.contains("completion gate"));
    assert!(rendered.is_ascii());
}

#[test]
fn apply_patch_evidence_is_omitted_for_empty_delta() {
    let delta = codex_apply_patch::AppliedPatchDelta::default();
    assert!(ToolEvidenceContext::from_apply_patch_delta("call-1", &delta).is_none());
}

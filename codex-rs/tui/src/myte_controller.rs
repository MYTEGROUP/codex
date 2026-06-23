use std::env;
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use codex_app_server_protocol::UserInput;
use serde::Deserialize;
use serde_json::json;
use tokio::io::AsyncBufReadExt;
use tokio::io::AsyncReadExt;
use tokio::io::AsyncWriteExt;
use tokio::io::BufReader;
use tokio::process::Command;
use tokio::time::timeout;

use crate::app_command::AppCommand;
use crate::app_event::AppEvent;
use crate::app_event_sender::AppEventSender;

#[derive(Debug, Clone)]
pub(crate) struct MyteControllerRequest {
    prompt: String,
    workspace: PathBuf,
}

#[derive(Debug, Deserialize)]
struct SidecarEvent {
    #[serde(rename = "type")]
    kind: String,
    message: Option<String>,
    run_id: Option<String>,
    status: Option<String>,
    artifact_dir: Option<String>,
    resume: Option<String>,
}

pub(crate) fn request_from_op(op: &AppCommand) -> Option<MyteControllerRequest> {
    if env::var("MYTE_CODY_CONTROLLER").ok().as_deref() != Some("1") {
        return None;
    }

    let AppCommand::UserTurn {
        items,
        cwd,
        final_output_json_schema,
        ..
    } = op
    else {
        return None;
    };

    // Preserve the native path for structured-output and non-text turns until
    // the Myte controller has explicit support for those protocols.
    if final_output_json_schema.is_some() {
        return None;
    }

    let mut parts = Vec::new();
    for item in items {
        match item {
            UserInput::Text { text, .. } => {
                if !text.trim().is_empty() {
                    parts.push(text.trim().to_string());
                }
            }
            _ => return None,
        }
    }

    let prompt = parts.join("\n").trim().to_string();
    if prompt.is_empty() {
        return None;
    }

    Some(MyteControllerRequest {
        prompt,
        workspace: cwd.clone(),
    })
}

pub(crate) fn spawn_controller(request: MyteControllerRequest, tx: AppEventSender) {
    tokio::spawn(async move {
        let timeout_ms = env::var("MYTE_CODY_CONTROLLER_TIMEOUT_MS")
            .ok()
            .and_then(|value| value.parse::<u64>().ok())
            .filter(|value| *value > 0)
            .unwrap_or(1_800_000);

        let result = timeout(
            Duration::from_millis(timeout_ms),
            run_controller_sidecar(request, tx.clone()),
        )
        .await;

        if result.is_err() {
            send_notice(
                &tx,
                "MyteCody controller timed out before returning a result.".to_string(),
                None,
                true,
            );
        }
    });
}

async fn run_controller_sidecar(
    request: MyteControllerRequest,
    tx: AppEventSender,
) -> Result<(), String> {
    let node = env::var("MYTE_CODY_CONTROLLER_NODE").unwrap_or_else(|_| "node".to_string());
    let entry = env::var("MYTE_CODY_CONTROLLER_ENTRY")
        .map_err(|_| "MYTE_CODY_CONTROLLER_ENTRY is not configured.".to_string())?;

    send_notice(
        &tx,
        "MyteCody controller is planning this request.".to_string(),
        Some("objective anchor -> plan -> worker orbits".to_string()),
        false,
    );

    let mut child = Command::new(node)
        .arg(entry)
        .arg("controller-sidecar")
        .current_dir(&request.workspace)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| format!("Failed to start MyteCody controller sidecar: {err}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        let payload = json!({
            "prompt": request.prompt,
            "workspace": request.workspace,
            "command_name": env::var("MYTE_CODY_COMMAND_NAME").unwrap_or_else(|_| "mytecody".to_string()),
            "mode": env::var("MYTE_CODY_CONTROLLER_MODE").unwrap_or_else(|_| "offline".to_string()),
        })
        .to_string();
        stdin
            .write_all(payload.as_bytes())
            .await
            .map_err(|err| format!("Failed to send prompt to MyteCody controller: {err}"))?;
    }

    let stderr_task = child.stderr.take().map(|mut stderr| {
        tokio::spawn(async move {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text).await;
            text
        })
    });

    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| "MyteCody controller sidecar stdout was not available.".to_string())?;
    let mut lines = BufReader::new(stdout).lines();
    let mut saw_event = false;

    while let Some(line) = lines
        .next_line()
        .await
        .map_err(|err| format!("Failed to read MyteCody controller output: {err}"))?
    {
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<SidecarEvent>(&line) {
            Ok(event) => {
                saw_event = true;
                emit_sidecar_event(&tx, event);
            }
            Err(_) => {
                send_notice(&tx, line, None, false);
            }
        }
    }

    let status = child
        .wait()
        .await
        .map_err(|err| format!("Failed to wait for MyteCody controller sidecar: {err}"))?;
    let stderr = match stderr_task {
        Some(task) => task.await.unwrap_or_default(),
        None => String::new(),
    };

    if !status.success() {
        let message = if stderr.trim().is_empty() {
            format!("MyteCody controller exited with status {status}.")
        } else {
            format!(
                "MyteCody controller exited with status {status}: {}",
                stderr.trim()
            )
        };
        send_notice(&tx, message, None, true);
    } else if !saw_event {
        send_notice(
            &tx,
            "MyteCody controller completed without sidecar events.".to_string(),
            None,
            false,
        );
    }

    Ok(())
}

fn emit_sidecar_event(tx: &AppEventSender, event: SidecarEvent) {
    let message = event.message.unwrap_or_else(|| match event.kind.as_str() {
        "started" => "MyteCody controller started.".to_string(),
        "paused" => "MyteCody controller paused.".to_string(),
        "completed" => "MyteCody controller completed.".to_string(),
        "failed" => "MyteCody controller failed.".to_string(),
        _ => format!("MyteCody controller event: {}", event.kind),
    });

    let mut hints = Vec::new();
    if let Some(status) = event.status {
        hints.push(format!("status: {status}"));
    }
    if let Some(run_id) = event.run_id {
        hints.push(format!("run: {run_id}"));
    }
    if let Some(artifact_dir) = event.artifact_dir {
        hints.push(format!("artifacts: {artifact_dir}"));
    }
    if let Some(resume) = event.resume {
        hints.push(format!("resume: {resume}"));
    }

    send_notice(
        tx,
        message,
        (!hints.is_empty()).then(|| hints.join(" | ")),
        event.kind == "failed",
    );
}

fn send_notice(tx: &AppEventSender, message: String, hint: Option<String>, is_error: bool) {
    tx.send(AppEvent::MyteControllerNotice {
        message,
        hint,
        is_error,
    });
}

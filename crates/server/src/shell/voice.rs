//! Voxtype shell adapter: temp WAV file, subprocess execution, and cleanup.
//! Output parsing is pure in [`crate::core::voice`].

use std::process::Command;

use axum::Json;
use axum::body::Bytes;
use hippocompass_core::TranscriptResponse;
use uuid::Uuid;

use crate::core::voice as rules;
use crate::shell::auth;
use crate::shell::error::AppError;

/// Transcribe a 16 kHz mono WAV recording using `voxtype transcribe`.
pub async fn transcribe_wav(wav: Vec<u8>) -> Result<String, AppError> {
    if wav.is_empty() {
        return Err(AppError::BadRequest("empty audio body".to_owned()));
    }
    if wav.len() > 32 * 1024 * 1024 {
        return Err(AppError::BadRequest(
            "audio recording is too large".to_owned(),
        ));
    }
    let dir = auth::data_dir().join("tmp");
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(format!("voice-{}.wav", Uuid::new_v4().simple()));
    std::fs::write(&path, &wav)?;
    let result = tokio::task::spawn_blocking(move || run_voxtype(&path)).await;
    match result {
        Ok(Ok(text)) => Ok(text),
        Ok(Err(message)) => Err(AppError::Upstream(message)),
        Err(join) => Err(AppError::Upstream(format!("voxtype worker failed: {join}"))),
    }
}

fn run_voxtype(path: &std::path::Path) -> Result<String, String> {
    let output = Command::new("voxtype")
        .args(["transcribe"])
        .arg(path)
        .output();
    let _ = std::fs::remove_file(path);
    let output = output.map_err(|error| {
        format!("could not run `voxtype transcribe` ({error}). Is Voxtype installed?")
    })?;
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    if !output.status.success() {
        let message = if stderr.trim().is_empty() {
            stdout.trim().to_owned()
        } else {
            stderr.trim().lines().last().unwrap_or("").to_owned()
        };
        return Err(format!("voxtype transcribe failed: {message}"));
    }
    Ok(rules::parse_voxtype_output(&stdout))
}

pub async fn transcribe_endpoint(body: Bytes) -> Result<Json<TranscriptResponse>, AppError> {
    let text = transcribe_wav(body.to_vec()).await?;
    Ok(Json(TranscriptResponse { text }))
}

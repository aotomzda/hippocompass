//! Voice-to-text bridge: receive a WAV recording from the client, run it
//! through the local Voxtype CLI, and return the transcript.

use std::process::Command;

use axum::Json;
use axum::body::Bytes;
use hippocompass_core::TranscriptResponse;
use uuid::Uuid;

use crate::auth;
use crate::error::AppError;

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
    Ok(parse_voxtype_output(&stdout))
}

fn parse_voxtype_output(stdout: &str) -> String {
    let mut text_lines = Vec::new();
    for line in stdout.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            continue;
        }
        let trimmed = line.trim_start();
        if trimmed.starts_with("Loading audio file:")
            || trimmed.starts_with("Audio format:")
            || trimmed.starts_with("Resampling from")
            || trimmed.starts_with("Processing ")
            || trimmed.starts_with("VAD backend:")
            || trimmed.starts_with("VAD:")
            || trimmed.starts_with("VAD warning:")
        {
            continue;
        }
        if trimmed == "No speech detected, skipping transcription." {
            return String::new();
        }
        text_lines.push(line.to_owned());
    }
    text_lines.join("\n").trim().to_owned()
}

pub async fn transcribe_endpoint(body: Bytes) -> Result<Json<TranscriptResponse>, AppError> {
    let text = transcribe_wav(body.to_vec()).await?;
    Ok(Json(TranscriptResponse { text }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_voxtype_status_and_transcript() {
        let out = "Loading audio file: \"/tmp/a.wav\"\nAudio format: 16000 Hz, 1 channel(s), Int\nProcessing 16000 samples (1.00s)...\nVAD backend: Whisper\nVAD: 0.80s speech (80.0% of audio)\n\nHello from Hippocompass.\n";
        assert_eq!(parse_voxtype_output(out), "Hello from Hippocompass.");
        assert_eq!(
            parse_voxtype_output(
                "Loading audio file: \"x\"\nNo speech detected, skipping transcription.\n"
            ),
            ""
        );
    }
}

//! Pure parsing of Voxtype CLI output.

/// Extract the transcript from `voxtype transcribe` stdout, dropping status
/// lines. Silence / no speech returns an empty transcript.
pub fn parse_voxtype_output(stdout: &str) -> String {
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

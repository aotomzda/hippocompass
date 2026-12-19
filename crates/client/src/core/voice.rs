//! Pure voice-clip audio helpers.
//!
//! Byte-level PCM/WAV conversion, clip duration, waveform levels, dot-matrix
//! trace geometry, and duration formatting live here. No I/O, clock, Rune
//! types, or external crates.

/// Sample rate of captured mono PCM audio (16 kHz).
pub const SAMPLE_RATE: u32 = 16_000;
/// Channel count of captured audio (mono).
pub const CHANNELS: u16 = 1;
/// Number of columns in the composer's dot-matrix waveform display.
pub const MATRIX_COLS: usize = 72;
/// Number of rows in the composer's dot-matrix waveform display.
pub const MATRIX_ROWS: usize = 8;
/// Row of the waveform baseline inside the dot matrix.
pub const BASELINE_ROW: usize = 6;
/// Sample peak that maps to a full-height waveform column.
pub const WAVEFORM_PEAK_REFERENCE: f32 = 4000.0;
/// Maximum recording length in seconds before capture auto-stops (10 minutes).
pub const MAX_RECORDING_SECONDS: u64 = 600;
/// Maximum raw PCM size held in memory for one recording: s16le mono 16 kHz
/// for [`MAX_RECORDING_SECONDS`] (19,200,000 bytes).
pub const MAX_RECORDING_BYTES: usize =
    SAMPLE_RATE as usize * CHANNELS as usize * 2 * MAX_RECORDING_SECONDS as usize;

const WAV_HEADER_LEN: usize = 44;

/// Duration of raw little-endian s16 mono 16 kHz PCM in rounded milliseconds.
///
/// A trailing odd byte is ignored.
pub fn duration_ms(pcm: &[u8]) -> u64 {
    let samples = (pcm.len() / 2) as u64;
    let rate = SAMPLE_RATE as u64;
    (samples * 1000 + rate / 2) / rate
}

/// Append `chunk` to `buffer` while keeping `buffer.len() <= limit`.
///
/// Returns `true` when any bytes of `chunk` were dropped because `limit` was
/// reached. Bytes past the limit are never appended; the caller is expected to
/// keep draining its source so a producing pipe never blocks.
pub fn append_pcm_capped(buffer: &mut Vec<u8>, chunk: &[u8], limit: usize) -> bool {
    let remaining = limit.saturating_sub(buffer.len());
    if chunk.len() <= remaining {
        buffer.extend_from_slice(chunk);
        false
    } else {
        buffer.extend_from_slice(&chunk[..remaining]);
        true
    }
}

/// Prepend a canonical 44-byte RIFF/WAVE PCM header to raw s16le mono PCM.
///
/// A trailing odd byte is truncated so the data chunk holds whole samples.
/// Empty PCM yields a valid 44-byte header with an empty data chunk.
pub fn wav_from_pcm16(pcm: &[u8]) -> Vec<u8> {
    let data_len = pcm.len() & !1;
    let data = &pcm[..data_len];
    let riff_size = 36u32.saturating_add(data_len as u32);
    let data_len = data_len as u32;
    let byte_rate = SAMPLE_RATE * u32::from(CHANNELS) * 2;
    let block_align = CHANNELS * 2;

    let mut wav = Vec::with_capacity(WAV_HEADER_LEN + data.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_size.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&CHANNELS.to_le_bytes());
    wav.extend_from_slice(&SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_len.to_le_bytes());
    wav.extend_from_slice(data);
    wav
}

/// Peak amplitude per column of raw s16le PCM, scaled to `0.0..=1.0`.
///
/// Samples are distributed evenly across `cols` columns with integer ranges
/// `c * n / cols .. (c + 1) * n / cols`; empty bins yield `0.0`. Peaks are
/// measured against [`WAVEFORM_PEAK_REFERENCE`] rather than the clip maximum,
/// so silence is `0.0` and ordinary speech reaches high levels. A trailing odd
/// byte is ignored.
pub fn waveform_levels(pcm: &[u8], cols: usize) -> Vec<f32> {
    if cols == 0 {
        return Vec::new();
    }
    let sample_count = pcm.len() / 2;
    (0..cols)
        .map(|col| {
            let start = col * sample_count / cols;
            let end = (col + 1) * sample_count / cols;
            let mut peak = 0i32;
            for index in start..end {
                let offset = index * 2;
                let sample = i16::from_le_bytes([pcm[offset], pcm[offset + 1]]);
                let amplitude = i32::from(sample).abs();
                if amplitude > peak {
                    peak = amplitude;
                }
            }
            (peak as f32 / WAVEFORM_PEAK_REFERENCE).clamp(0.0, 1.0)
        })
        .collect()
}

/// Lit `(col, row)` cells for a single connected trace on a dot matrix.
///
/// Each column reaches up from the clamped baseline by its scaled level; the
/// first column is a single dot and later columns add vertical connector dots
/// when the row jumps by more than one, giving an ECG-pulse-like stroke.
/// Cells are deduplicated and returned in deterministic col-major order.
pub fn trace_cells(levels: &[f32], rows: usize, baseline_row: usize) -> Vec<(usize, usize)> {
    if levels.is_empty() || rows == 0 {
        return Vec::new();
    }
    let baseline = baseline_row.min(rows - 1);
    let mut lit = vec![vec![false; rows]; levels.len()];
    let mut previous_row: Option<usize> = None;

    for (col, level) in levels.iter().enumerate() {
        let height = (level.clamp(0.0, 1.0) * baseline as f32).round() as usize;
        let row = baseline.saturating_sub(height.min(baseline));
        lit[col][row] = true;
        if let Some(prev) = previous_row
            && row.abs_diff(prev) > 1
        {
            let low = row.min(prev) + 1;
            let high = row.max(prev);
            for connector in low..high {
                lit[col][connector] = true;
            }
        }
        previous_row = Some(row);
    }

    let mut cells = Vec::new();
    for (col, column) in lit.iter().enumerate() {
        for (row, &on) in column.iter().enumerate() {
            if on {
                cells.push((col, row));
            }
        }
    }
    cells
}

/// Clip duration formatted as `"M:SS"` from floor seconds.
pub fn format_duration(ms: u64) -> String {
    let total_seconds = ms / 1000;
    let minutes = total_seconds / 60;
    let seconds = total_seconds % 60;
    format!("{minutes}:{seconds:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pcm(samples: &[i16]) -> Vec<u8> {
        samples
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect()
    }

    fn u16_at(bytes: &[u8], offset: usize) -> u16 {
        u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
    }

    fn u32_at(bytes: &[u8], offset: usize) -> u32 {
        u32::from_le_bytes([
            bytes[offset],
            bytes[offset + 1],
            bytes[offset + 2],
            bytes[offset + 3],
        ])
    }

    #[test]
    fn max_recording_bytes_is_ten_minutes_of_s16_mono_16k() {
        assert_eq!(MAX_RECORDING_SECONDS, 600);
        assert_eq!(MAX_RECORDING_BYTES, 16_000 * 1 * 2 * 600);
        assert_eq!(MAX_RECORDING_BYTES, 19_200_000);
    }

    #[test]
    fn append_pcm_capped_accepts_chunk_under_limit() {
        let mut buffer = vec![1, 2];
        assert!(!append_pcm_capped(&mut buffer, &[3, 4, 5], 8));
        assert_eq!(buffer, vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn append_pcm_capped_accepts_exact_fit() {
        let mut buffer = vec![1, 2, 3];
        assert!(!append_pcm_capped(&mut buffer, &[4, 5], 5));
        assert_eq!(buffer, vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn append_pcm_capped_truncates_overflow_and_reports_drop() {
        let mut buffer = vec![1, 2, 3];
        assert!(append_pcm_capped(&mut buffer, &[4, 5, 6, 7], 5));
        assert_eq!(buffer, vec![1, 2, 3, 4, 5]);
    }

    #[test]
    fn append_pcm_capped_reports_drop_when_already_full() {
        let mut buffer = vec![1, 2, 3, 4];
        assert!(append_pcm_capped(&mut buffer, &[5], 4));
        assert_eq!(buffer, vec![1, 2, 3, 4]);
    }

    #[test]
    fn append_pcm_capped_ignores_empty_chunk() {
        let mut buffer = vec![1, 2];
        assert!(!append_pcm_capped(&mut buffer, &[], 4));
        assert_eq!(buffer, vec![1, 2]);

        let mut full = vec![1, 2, 3, 4];
        assert!(!append_pcm_capped(&mut full, &[], 4));
        assert_eq!(full, vec![1, 2, 3, 4]);
    }

    #[test]
    fn append_pcm_capped_with_zero_limit_drops_everything() {
        let mut buffer = Vec::new();
        assert!(append_pcm_capped(&mut buffer, &[1, 2], 0));
        assert!(buffer.is_empty());
        assert!(!append_pcm_capped(&mut buffer, &[], 0));
        assert!(buffer.is_empty());
    }

    #[test]
    fn wav_header_is_canonical_for_even_pcm() {
        let raw = pcm(&[1, -2, 300, -400]);
        let wav = wav_from_pcm16(&raw);
        assert_eq!(wav.len(), 44 + 8);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(u32_at(&wav, 4), 36 + 8);
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(u32_at(&wav, 16), 16);
        assert_eq!(u16_at(&wav, 20), 1);
        assert_eq!(u16_at(&wav, 22), CHANNELS);
        assert_eq!(u32_at(&wav, 24), SAMPLE_RATE);
        assert_eq!(u32_at(&wav, 28), SAMPLE_RATE * u32::from(CHANNELS) * 2);
        assert_eq!(u16_at(&wav, 32), CHANNELS * 2);
        assert_eq!(u16_at(&wav, 34), 16);
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32_at(&wav, 40), 8);
        assert_eq!(&wav[44..], raw.as_slice());
    }

    #[test]
    fn wav_truncates_trailing_odd_byte() {
        let mut raw = pcm(&[7, -8, 9]);
        raw.push(0xFF);
        let wav = wav_from_pcm16(&raw);
        assert_eq!(wav.len(), 44 + 6);
        assert_eq!(u32_at(&wav, 4), 36 + 6);
        assert_eq!(u32_at(&wav, 40), 6);
        assert_eq!(&wav[44..], &raw[..6]);
    }

    #[test]
    fn wav_empty_pcm_is_valid_header_only() {
        let wav = wav_from_pcm16(&[]);
        assert_eq!(wav.len(), 44);
        assert_eq!(u32_at(&wav, 4), 36);
        assert_eq!(u32_at(&wav, 40), 0);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[36..40], b"data");
    }

    #[test]
    fn duration_rounds_to_nearest_millisecond() {
        // 16 samples is exactly 1 ms at 16 kHz.
        assert_eq!(duration_ms(&pcm(&vec![0; 16])), 1);
        // 8 samples = 0.5 ms, rounds up.
        assert_eq!(duration_ms(&pcm(&vec![0; 8])), 1);
        // 7 samples = 0.4375 ms, rounds down.
        assert_eq!(duration_ms(&pcm(&vec![0; 7])), 0);
        // Full second.
        assert_eq!(duration_ms(&pcm(&vec![0; 16_000])), 1_000);
        // 65.5 seconds rounds to 65_500 ms.
        assert_eq!(duration_ms(&pcm(&vec![0; 16_000 * 65 + 8_000])), 65_500);
        assert_eq!(duration_ms(&[]), 0);
    }

    #[test]
    fn duration_ignores_trailing_odd_byte() {
        let even = pcm(&[0; 32_000]);
        let mut odd = even.clone();
        odd.push(0x7F);
        assert_eq!(duration_ms(&even), 2_000);
        assert_eq!(duration_ms(&odd), 2_000);

        let mut tiny = pcm(&[0; 16]);
        tiny.push(0x7F);
        assert_eq!(duration_ms(&tiny), 1);
    }

    #[test]
    fn waveform_levels_returns_requested_columns() {
        let raw = pcm(&[0; 64]);
        assert_eq!(waveform_levels(&raw, 8), vec![0.0; 8]);
        assert_eq!(waveform_levels(&raw, 3), vec![0.0; 3]);
    }

    #[test]
    fn waveform_levels_silence_is_zero() {
        let raw = pcm(&[0; 32]);
        assert!(waveform_levels(&raw, 16).iter().all(|&level| level == 0.0));
    }

    #[test]
    fn waveform_levels_full_scale_pulse_reaches_one() {
        let raw = pcm(&[0, 0, 0, 0, WAVEFORM_PEAK_REFERENCE as i16, 0, 0, 0]);
        let levels = waveform_levels(&raw, 4);
        assert_eq!(levels[0], 0.0);
        assert_eq!(levels[1], 0.0);
        assert_eq!(levels[2], 1.0);
        assert_eq!(levels[3], 0.0);
    }

    #[test]
    fn waveform_levels_use_reference_not_clip_max() {
        // A quiet clip stays quiet instead of being normalized to 1.0.
        let raw = pcm(&[100, -100]);
        let levels = waveform_levels(&raw, 2);
        assert!((levels[0] - 100.0 / WAVEFORM_PEAK_REFERENCE).abs() < 1e-6);
        assert!((levels[1] - 100.0 / WAVEFORM_PEAK_REFERENCE).abs() < 1e-6);
    }

    #[test]
    fn waveform_levels_clamp_at_one_without_overflow() {
        let raw = pcm(&[i16::MAX, i16::MIN, i16::MAX, i16::MIN]);
        let levels = waveform_levels(&raw, 4);
        assert_eq!(levels, vec![1.0, 1.0, 1.0, 1.0]);

        let above_reference = pcm(&[4_001]);
        assert_eq!(waveform_levels(&above_reference, 1), vec![1.0]);
    }

    #[test]
    fn waveform_levels_handles_empty_input_and_zero_columns() {
        assert_eq!(waveform_levels(&[], 0), Vec::<f32>::new());
        assert_eq!(waveform_levels(&pcm(&[4000, 0]), 0), Vec::<f32>::new());
        assert_eq!(waveform_levels(&[], 4), vec![0.0; 4]);
        // Empty bins (more columns than samples) stay at 0.0.
        let raw = pcm(&[4000]);
        let levels = waveform_levels(&raw, 3);
        assert_eq!(levels.len(), 3);
        assert_eq!(levels[0], 0.0);
        assert_eq!(levels[1], 0.0);
        assert_eq!(levels[2], 1.0);
    }

    #[test]
    fn waveform_levels_ignores_trailing_odd_byte() {
        let even = pcm(&[0, 4000, 4000, 0]);
        let mut odd = even.clone();
        odd.push(0xFF);
        let expected = waveform_levels(&even, 4);
        assert_eq!(waveform_levels(&odd, 4), expected);
        assert_eq!(expected, vec![0.0, 1.0, 1.0, 0.0]);
    }

    #[test]
    fn trace_cells_silence_is_one_dot_per_column_at_baseline() {
        let levels = vec![0.0; 10];
        let cells = trace_cells(&levels, MATRIX_ROWS, BASELINE_ROW);
        let expected: Vec<(usize, usize)> = (0..10).map(|col| (col, BASELINE_ROW)).collect();
        assert_eq!(cells, expected);
    }

    #[test]
    fn trace_cells_full_spike_reaches_row_zero_with_vertical_connectors() {
        let levels = [0.0, 0.0, 1.0, 0.0, 0.0];
        let cells = trace_cells(&levels, 8, 6);
        // Column 2 jumps from row 6 to row 0: own dot at 0 plus intermediate
        // connector rows 1..=5 (strictly between previous row 6 and row 0).
        for row in 0..=5 {
            assert!(cells.contains(&(2, row)), "missing (2, {row})");
        }
        // Column 3 jumps back down from row 0 to row 6, filling rows 1..=5
        // between them, plus its own baseline dot at row 6.
        for row in 1..=6 {
            assert!(cells.contains(&(3, row)), "missing (3, {row})");
        }
        assert!(!cells.contains(&(3, 0)));
        // Flat neighbors stay single dots at baseline.
        assert_eq!(cells.iter().filter(|&&(col, _)| col == 2).count(), 6);
        assert_eq!(cells.iter().filter(|&&(col, _)| col == 3).count(), 6);
        assert_eq!(cells.len(), 1 + 1 + 6 + 6 + 1);
    }

    #[test]
    fn trace_cells_adds_connectors_only_for_jumps_over_one() {
        // Rows 8, baseline 6: level 1/6 rounds to height 1 (row 5), a step of 1.
        let levels = [0.0, 1.0 / 6.0];
        let cells = trace_cells(&levels, 8, 6);
        assert_eq!(cells, vec![(0, 6), (1, 5)]);

        // Height 2 (row 4) creates a jump of 2: row 5 is filled as connector.
        let levels = [0.0, 2.0 / 6.0];
        let cells = trace_cells(&levels, 8, 6);
        assert_eq!(cells, vec![(0, 6), (1, 4), (1, 5)]);
    }

    #[test]
    fn trace_cells_clamps_levels_above_one() {
        let over = trace_cells(&[5.0, 2.0], 8, 6);
        let clamped = trace_cells(&[1.0, 1.0], 8, 6);
        assert_eq!(over, clamped);
        for col in 0..2 {
            assert!(over.contains(&(col, 0)));
        }
    }

    #[test]
    fn trace_cells_handles_empty_rows_and_zero_rows() {
        assert!(trace_cells(&[], 8, 6).is_empty());
        assert!(trace_cells(&[0.0, 1.0], 0, 6).is_empty());
    }

    #[test]
    fn trace_cells_clamps_baseline_to_last_row() {
        let cells = trace_cells(&[0.0, 1.0], 4, 10);
        // Baseline clamps to row 3; full level reaches height 3, row 0, with
        // connectors strictly between rows 3 and 0 (rows 1 and 2).
        assert_eq!(cells, vec![(0, 3), (1, 0), (1, 1), (1, 2)]);
    }

    #[test]
    fn trace_cells_are_unique_and_col_major() {
        let levels = [0.0, 0.25, 1.0, 0.0, 0.5, 0.5, 1.0, 0.0, 0.75, 0.1, 0.0];
        let rows = 8;
        let cells = trace_cells(&levels, rows, 6);
        let mut previous: Option<(usize, usize)> = None;
        for &(col, row) in &cells {
            assert!(col < levels.len());
            assert!(row < rows);
            if let Some(prev) = previous {
                assert!(
                    (prev.0, prev.1) < (col, row),
                    "cells must be strictly increasing in col-major order"
                );
            }
            previous = Some((col, row));
        }
        let mut sorted = cells.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(cells, sorted, "cells must be deduplicated");
    }

    #[test]
    fn format_duration_cases() {
        assert_eq!(format_duration(0), "0:00");
        assert_eq!(format_duration(999), "0:00");
        assert_eq!(format_duration(1000), "0:01");
        assert_eq!(format_duration(3000), "0:03");
        assert_eq!(format_duration(59_999), "0:59");
        assert_eq!(format_duration(60_000), "1:00");
        assert_eq!(format_duration(65_000), "1:05");
        assert_eq!(format_duration(3_600_000), "60:00");
    }
}

//! Shared OLED palette and layout constants for the Rune view shell.

use rune::{Color, Spring};

pub const TOP_H: f32 = 50.0;
pub const MODEL_LABEL: &str = "beam-contributor · free";
/// Shared Plex spring: plaques and halo frames, colours, and connectors (via
/// presented node frames) all move together.
pub const PLEX_SPRING: Spring = Spring::new(0.36, 0.0);

// Rune colors are linear; these values target OLED-friendly sRGB tones:
// pure black canvas, very dark lifted surfaces, light-grey (never white) text,
// and a restrained warm-amber accent.
pub const BG: Color = Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 1.0,
}; // pure black #000
pub const SURFACE: Color = Color {
    r: 0.0035,
    g: 0.0035,
    b: 0.0048,
    a: 1.0,
}; // ~#0C0C10
pub const SURFACE2: Color = Color {
    r: 0.0065,
    g: 0.0062,
    b: 0.0088,
    a: 1.0,
}; // ~#14141A
pub const BORDER: Color = Color {
    r: 0.016,
    g: 0.015,
    b: 0.021,
    a: 1.0,
}; // ~#24232B
pub const TEXT: Color = Color {
    r: 0.58,
    g: 0.57,
    b: 0.64,
    a: 1.0,
}; // light grey, not white
pub const TEXT_DIM: Color = Color {
    r: 0.31,
    g: 0.30,
    b: 0.36,
    a: 1.0,
};
pub const TEXT_FAINT: Color = Color {
    r: 0.15,
    g: 0.14,
    b: 0.185,
    a: 1.0,
};
pub const ACCENT: Color = Color {
    r: 0.456,
    g: 0.283,
    b: 0.078,
    a: 1.0,
}; // muted amber/gold
pub const ACCENT_DIM: Color = Color {
    r: 0.14,
    g: 0.09,
    b: 0.035,
    a: 1.0,
};
pub const LINK_CHILD: Color = Color {
    r: 0.024,
    g: 0.023,
    b: 0.034,
    a: 1.0,
};
pub const ERROR: Color = Color {
    r: 0.48,
    g: 0.15,
    b: 0.15,
    a: 1.0,
};
pub const OK: Color = Color {
    r: 0.21,
    g: 0.34,
    b: 0.25,
    a: 1.0,
};
pub const INLINE_CODE_BG: Color = Color {
    r: 0.0135,
    g: 0.013,
    b: 0.018,
    a: 1.0,
};

/// Warm near-black panel behind the composer's voice dot-matrix waveform
/// (~#1c1a17), matching the mic button's amber palette instead of green.
pub const MATRIX_BG: Color = Color {
    r: 0.010,
    g: 0.0085,
    b: 0.0065,
    a: 1.0,
};

/// Dim amber dots for the unlit dot-matrix grid (~#393122); the waveform
/// itself lights cells in `ACCENT`, the mic button's amber fill.
pub const MATRIX_GRID: Color = Color {
    r: 0.040,
    g: 0.030,
    b: 0.015,
    a: 1.0,
};

/// Dimmed backdrop behind the command palette overlay.
pub const PALETTE_SCRIM: Color = Color {
    r: 0.0,
    g: 0.0,
    b: 0.0,
    a: 0.55,
};

//! Imperative Markdown view adapter.
//!
//! All Markdown parsing and painting is delegated to Rune's reusable
//! `rune-kit::Markdown` component — the same component OpenCode Desktop uses
//! for conversation replies and user bubbles. This module only maps Hippocompass'
//! OLED palette into a `MarkdownStyle` and constructs the element; it never
//! parses or lays out Markdown itself.

use rune::tok::type_;
use rune::{El, TextStyle};
use rune_kit::markdown::Dialect;
use rune_kit::{Markdown, MarkdownStyle};

use crate::shell::theme::{
    ACCENT, ACCENT_DIM, BORDER, INLINE_CODE_BG, SURFACE, SURFACE2, TEXT, TEXT_DIM,
};

/// Chat renders soft line breaks as authored and keeps raw HTML literal, like
/// OpenCode's message dialect.
const CHAT_DIALECT: Dialect = Dialect::new().hard_breaks(true).html_as_text(true);

fn base_style(width: f32) -> MarkdownStyle {
    MarkdownStyle::neutral(true)
        .text(TEXT)
        .muted(TEXT_DIM)
        .link(ACCENT)
        .link_underline(ACCENT_DIM)
        .link_hover(ACCENT)
        .inline_code_bg(INLINE_CODE_BG)
        .inline_code_text(TEXT)
        .inline_code_font(0.92, 520.0)
        .inline_code_pad(4.0)
        .code_block(SURFACE, BORDER)
        .code_block_text(TEXT)
        .plain_code_text(TEXT_DIM)
        .code_block_font(type_::BODY.mono())
        .code_block_padding(12.0, 10.0)
        .code_block_radius(8.0)
        .quote(BORDER, 2.0, 12.0, TEXT_DIM)
        .rule(BORDER)
        .body_font(TextStyle::new(13.5, 440.0).lh(20.5))
        .strong_weight(650.0)
        .heading_font(1, TextStyle::new(18.0, 650.0))
        .heading_font(2, TextStyle::new(16.0, 650.0))
        .heading_font(3, TextStyle::new(14.5, 650.0))
        .heading_font(4, TextStyle::new(13.5, 650.0))
        .list(26.0, 5.0)
        .list_markers_outside(true)
        .list_nested_indent(18.0, 24.0)
        .paragraph_margin(0.0, 10.0)
        .heading_margin(1, 18.0, 8.0)
        .heading_margin(2, 16.0, 7.0)
        .heading_margin(3, 14.0, 6.0)
        .heading_margin(4, 12.0, 5.0)
        .code_margin(10.0, 14.0)
        .rule_margin(14.0, 14.0)
        .list_margin(4.0, 8.0)
        .text_width(width)
}

/// Style for assistant replies rendered directly on the canvas.
pub fn assistant_style(width: f32) -> MarkdownStyle {
    base_style(width)
}

/// Compact style for Markdown inside user bubbles.
pub fn user_style(width: f32) -> MarkdownStyle {
    base_style(width)
        .body_font(TextStyle::new(13.0, 420.0).lh(19.0))
        .heading_font(1, TextStyle::new(15.0, 650.0))
        .heading_font(2, TextStyle::new(14.0, 650.0))
        .heading_font(3, TextStyle::new(13.5, 650.0))
        .heading_font(4, TextStyle::new(13.0, 620.0))
        .list(20.0, 3.0)
        .list_nested_indent(14.0, 18.0)
        .paragraph_margin(0.0, 7.0)
        .heading_margin(1, 10.0, 4.0)
        .heading_margin(2, 8.0, 4.0)
        .heading_margin(3, 8.0, 3.0)
        .heading_margin(4, 6.0, 3.0)
        .code_margin(6.0, 8.0)
        .rule_margin(8.0, 8.0)
        .list_margin(3.0, 5.0)
        .quote(BORDER, 2.0, 8.0, TEXT_DIM)
        .inline_code_bg(SURFACE2)
}

/// Render an assistant message through `rune-kit::Markdown`.
pub fn assistant_message(key: String, text: &str, style: &MarkdownStyle, streaming: bool) -> El {
    Markdown::new(text.to_owned())
        .key(key)
        .dialect(CHAT_DIALECT)
        .selectable(true)
        .wrap_code(true)
        .wrap_anywhere(true)
        .streaming(streaming)
        .render(style)
}

/// Render a user bubble's Markdown through `rune-kit::Markdown`.
pub fn user_message(key: String, text: &str, style: &MarkdownStyle) -> El {
    Markdown::new(text.to_owned())
        .key(key)
        .dialect(CHAT_DIALECT)
        .selectable(true)
        .wrap_code(true)
        .wrap_anywhere(true)
        .copy_source(true)
        .render(style)
}

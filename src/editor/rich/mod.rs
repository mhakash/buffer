//! The block being edited, Notion-style: formatting shows as you type and Markdown markers
//! stay hidden (the block's text is still Markdown underneath).
//!
//! | File | Concern |
//! |---|---|
//! | `inline` | Markdown ⇄ shown text: hidden markers, styles, offset mapping, balanced split (pure, tested) |
//! | `format` | toggling bold/italic/strike/code on a range, typing with given marks: per-character marks written back as clean Markdown (pure, tested) |
//! | `state` | `RichTextState`: text, selection, editing actions, undo, platform text input |
//! | `element` | `RichText`: draws it (text, selection, caret) and takes the mouse |
//! | `tests` | mouse selection replayed as window events, → stepping out of formatting (headless) |

mod element;
pub mod format;
pub mod inline;
mod state;
#[cfg(test)]
mod tests;

pub use element::{LinkMenu, RichText, rich_text_view};
pub use state::{EditLink, Format, RichTextState};

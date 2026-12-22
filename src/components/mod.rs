//! Thin wrappers over gpui-kit components that pin the app's look, plus visual effects.

mod anchored_menu;
mod assets;
mod block_controls;
mod chip;
pub mod confirm;
mod diagram;
mod download;
mod drag_scroll;
pub mod file_editor;
mod file_list;
pub mod fx;
pub mod lightbox;
mod markdown;
pub mod markdown_source;
mod outline;
mod property;
pub mod syntax;

pub use anchored_menu::{AnchoredMenu, nudge};
pub use assets::Assets;
pub use block_controls::{BlockHost, preview_controls};
pub use chip::{CONTROL, category_tag, chip, icon_button};
pub use diagram::{
    Look, diagram_download, diagram_look, diagram_png, diagram_preview, look_items, look_preview,
    open_mermaid, set_diagram_look,
};
pub use download::{Download, download_items};
pub use drag_scroll::DragScroll;
pub use file_list::file_list;
pub use markdown::{
    document_style, hosted_markdown_view, markdown_style, markdown_view, open_link, output_view,
    resolve_image, surface_markdown_view, take_claimed_click,
};
pub use outline::Outline;
pub use property::property_row;

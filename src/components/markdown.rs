//! Markdown rendering shared by task notes and standalone notes: text styles, Mermaid diagrams
//! (see [`super::diagram`]), YAML frontmatter shown as property rows, and image paths relative
//! to the note's folder.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::Arc,
};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable, Icon, Sizable,
    button::Button,
    h_flex,
    text::{
        MarkdownExtensions, MarkdownNode, MarkdownParseContext, MarkdownPlugin, TextView,
        TextViewStyle, markdown_ast,
    },
    v_flex,
};
use gpui_kit::{
    App, CursorStyle, ElementId, Image, ImageFormat, ImageSource, InteractiveElement, IntoElement,
    ObjectFit, ParentElement, SharedString, SharedUri, StatefulInteractiveElement, Styled,
    StyledImage, Window, div, img, prelude::FluentBuilder as _, px, rems,
};

use std::time::{Duration, Instant};

use gpui_kit::{Pixels, Point};

use super::block_controls::{BlockHost, ControlCtx, ControlsPlugin, shown_output};
use super::diagram::MermaidPlugin;
use super::download::Download;
use super::lightbox;
use crate::blocks::{self, model::Config};

/// Markdown notes sit under small section labels: headings stay close to the body size
/// (hierarchy from weight) and paragraphs tight.
pub fn markdown_style() -> TextViewStyle {
    TextViewStyle::default()
        .paragraph_gap(rems(0.5))
        .heading_font_size(|level, _| match level {
            1 => px(18.),
            2 => px(16.),
            3 => px(15.),
            _ => px(14.),
        })
}

/// Full-width notes read like a document: body `text_base`, real heading steps.
pub fn document_style() -> TextViewStyle {
    TextViewStyle::default().heading_font_size(|level, _| match level {
        1 => px(26.),
        2 => px(21.),
        3 => px(18.),
        _ => px(16.),
    })
}

/// A Markdown view with the app's extras. `dir` is the note's folder: relative image paths
/// resolve against it.
pub fn markdown_view(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    style: TextViewStyle,
    dir: PathBuf,
) -> TextView {
    hosted_markdown_view(id, text, style, dir, None)
}

/// [`markdown_view`] for an editor that takes values from controls in block output.
pub fn hosted_markdown_view(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    style: TextViewStyle,
    dir: PathBuf,
    host: Option<BlockHost>,
) -> TextView {
    output_view(id, text, style.clone(), dir.clone()).plugin(BlockPlugin { dir, style, host })
}

/// Everything but programmatic blocks: a block's own output can't run more blocks.
pub fn output_view(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    style: TextViewStyle,
    dir: PathBuf,
) -> TextView {
    let images = dir.clone();
    let links = dir.clone();
    TextView::markdown(id, text)
        .style(style)
        .selectable(true)
        .image_source(move |uri| resolve_image(uri, &images))
        .on_link_click(move |url, event, window, cx| {
            open_link(url, event.position(), &links, window, cx)
        })
        // Replaces the extension set, so it goes before the plugins.
        .markdown_extensions(MarkdownExtensions::default().frontmatter())
        .plugin(FrontmatterPlugin)
        .plugin(MermaidPlugin)
        .plugin(ImagePlugin { dir })
}

/// Remote URLs load through the app's HTTP client (`net.rs`); `data:` URLs decode inline;
/// `file://`, absolute, `~/` and relative paths load from disk.
pub fn resolve_image(uri: &SharedUri, dir: &Path) -> ImageSource {
    let url = uri.as_ref();
    if url.starts_with("http://") || url.starts_with("https://") {
        return uri.clone().into();
    }
    if url.starts_with("data:") {
        return data_image(url).map_or_else(|| uri.clone().into(), ImageSource::Image);
    }
    let path = url.strip_prefix("file://").unwrap_or(url);
    let path = match path.strip_prefix("~/") {
        Some(rest) => dirs::home_dir().unwrap_or_default().join(rest),
        None => dir.join(path), // `join` keeps absolute paths as they are
    };
    path.into()
}

/// URLs open in the browser (or their app); a file path (relative to the note's folder,
/// `~/`, absolute, `file://`) opens through [`super::file_editor::open_path`], except a link to
/// another note (a mention), which opens it. The click is claimed so an editor around the text
/// doesn't also start editing the block.
pub fn open_link(
    url: &str,
    position: Point<Pixels>,
    dir: &Path,
    window: &mut Window,
    cx: &mut App,
) {
    claim_click(position);
    let target = crate::files::percent_decode(url);
    if let Some((id, section)) = crate::notes::mentions::note_link(&target, dir) {
        window.dispatch_action(Box::new(crate::actions::OpenNote { id, section }), cx);
    } else if crate::files::is_local(&target) {
        super::file_editor::open_path(crate::files::resolve(&target, dir), window, cx);
    } else {
        cx.open_url(url);
    }
}

fn data_image(url: &str) -> Option<Arc<Image>> {
    let data = data_url::DataUrl::process(url).ok()?;
    let mime = data.mime_type();
    let format = ImageFormat::from_mime_type(&format!("{}/{}", mime.type_, mime.subtype))?;
    let (bytes, _) = data.decode_to_vec().ok()?;
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

/// [`markdown_view`] in the kit's base text view, which takes a whole style: colors, code and
/// table looks that don't follow the app theme (slides, on a theme of their own).
pub fn surface_markdown_view(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    style: gpui_kit::base::text::TextViewStyle,
    dir: PathBuf,
) -> gpui_kit::base::text::TextView {
    let images = dir.clone();
    let links = dir.clone();
    gpui_kit::base::text::TextView::markdown(id, text)
        .style(style)
        .selectable(false)
        .image_source(move |uri| resolve_image(uri, &images))
        .on_link_click(move |url, event, window, cx| {
            open_link(url, event.position(), &links, window, cx)
        })
        .markdown_extensions(MarkdownExtensions::default().frontmatter())
        .plugin(FrontmatterPlugin)
        .plugin(MermaidPlugin)
        .plugin(ImagePlugin { dir: dir.clone() })
        .plugin(BlockPlugin {
            dir,
            style: TextViewStyle::default(),
            host: None,
        })
}

const IMAGE: &str = "image";

/// Paragraphs holding only images render them as blocks that open the full view on click.
/// Images inside running text stay with the kit's inline renderer.
struct ImagePlugin {
    dir: PathBuf,
}

struct Images(Vec<(SharedUri, SharedString)>);

impl MarkdownPlugin for ImagePlugin {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        IMAGE
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Paragraph(paragraph) = node else {
            return None;
        };
        let mut images = Vec::new();
        for child in &paragraph.children {
            match child {
                markdown_ast::Node::Image(image) => images.push((
                    SharedUri::from(image.url.clone()),
                    SharedString::from(image.alt.clone()),
                )),
                markdown_ast::Node::Text(text) if text.value.trim().is_empty() => {}
                markdown_ast::Node::Break(_) => {}
                _ => return None,
            }
        }
        if images.is_empty() {
            return None;
        }
        let alt = images
            .iter()
            .map(|(_, alt)| alt.to_string())
            .collect::<Vec<_>>()
            .join(" ");
        let source = cx.node_source(node).unwrap_or_default().to_string();
        Some(
            MarkdownNode::new(IMAGE, Images(images))
                .text(alt)
                .markdown(source),
        )
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, _: &mut App) -> impl IntoElement {
        let images = node
            .data::<Images>()
            .map(|i| i.0.as_slice())
            .unwrap_or_default();
        v_flex()
            .w_full()
            .gap_2()
            .children(images.iter().map(|(uri, _)| {
                let source = resolve_image(uri, &self.dir);
                let mut hasher = DefaultHasher::new();
                uri.hash(&mut hasher);
                img(source.clone())
                    .id(("md-image", hasher.finish()))
                    .object_fit(ObjectFit::Contain)
                    .max_w_full()
                    .rounded_lg()
                    .cursor(CursorStyle::PointingHand)
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        lightbox::open(source.clone(), None, Download::of(&source), window, cx);
                    })
            }))
    }
}

const BLOCK: &str = "block";

/// ```` ```block <name> ```` fences: runs the block type's script (see `crate::blocks`) and shows
/// its Markdown in a card. Results are cached; stale ones re-run when shown.
struct BlockPlugin {
    dir: PathBuf,
    /// The surrounding view's style: output reads as part of the note.
    style: TextViewStyle,
    host: Option<BlockHost>,
}

struct Fence {
    name: String,
    config: Config,
    source: String,
}

impl MarkdownPlugin for BlockPlugin {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        BLOCK
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Code(code) = node else {
            return None;
        };
        let info = format!(
            "{} {}",
            code.lang.as_deref().unwrap_or_default(),
            code.meta.as_deref().unwrap_or_default()
        );
        let name = blocks::model::fence_type(&info)?.to_string();
        Some(
            MarkdownNode::new(
                BLOCK,
                Fence {
                    name,
                    config: blocks::model::parse_config(&code.value),
                    source: code.value.clone(),
                },
            )
            .text(code.value.clone())
            .markdown(cx.node_source(node).unwrap_or(&code.value).to_string()),
        )
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme().clone();
        // Flat: no surface of its own, so the output reads as part of the note.
        let flat = v_flex().w_full().my_1().gap_1();
        let Some(fence) = node.data::<Fence>() else {
            return flat.into_any_element();
        };
        let Some(ty) = blocks::find(&fence.name, cx).cloned() else {
            return flat
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(format!("Unknown block type “{}”", fence.name)),
                )
                .child(
                    div()
                        .text_sm()
                        .font_family(theme.mono_font_family.clone())
                        .text_color(theme.muted_foreground)
                        .whitespace_normal()
                        .child(fence.source.clone()),
                )
                .into_any_element();
        };
        blocks::ensure(&ty, &fence.config, cx);
        let status = blocks::status(&ty, &fence.config, cx);
        let shown = shown_output(self.host.as_ref(), &ty.name, status.output.clone(), cx);
        let key = ty.key(&fence.config);
        // Per block instance when hosted, so a new value doesn't rebuild the output.
        let id = self.host.as_ref().map_or_else(
            || u64::from_str_radix(&key, 16).unwrap_or_default(),
            |h| h.id,
        );
        let group: SharedString = format!("block-{key}").into();
        let now = chrono::Utc::now();

        let trusted = crate::workspaces::blocks_trusted(cx);
        let note = match (&status.output, status.running) {
            _ if !trusted => "Scripts off".to_string(),
            (_, true) => "Running…".to_string(),
            (Some(out), _) if out.ok => format!("Updated {}", blocks::model::ago(out.ran_at, now)),
            (Some(out), _) => format!("Failed {}", blocks::model::ago(out.ran_at, now)),
            (None, false) => "Not run yet".to_string(),
        };
        let icon = Icon::empty()
            .path(blocks::icon_path(&ty.icon, cx))
            .xsmall()
            .text_color(theme.muted_foreground);
        let has_output = shown
            .as_ref()
            .is_some_and(|o| !o.markdown.trim().is_empty());
        // The meta line shows on hover, or always when something needs attention.
        let attention = !trusted
            || status.running
            || !has_output
            || status.output.as_ref().is_some_and(|o| !o.ok);
        let ambient = super::fx::ambient(cx);
        let refresh = {
            let (ty, config) = (ty.clone(), fence.config.clone());
            super::icon_button(
                ("block-refresh", id),
                IconName::RefreshCw,
                theme.muted_foreground,
                "Refresh",
            )
            .xsmall()
            .disabled(status.running)
            .on_click(move |_, _, cx| {
                cx.stop_propagation();
                blocks::refresh(&ty, &config, cx);
            })
        };
        let meta = h_flex()
            .w_full()
            .h(px(22.))
            .gap_1p5()
            .items_center()
            .text_xs()
            .text_color(theme.muted_foreground)
            .when(!attention, |m| {
                m.opacity(0.).group_hover(group.clone(), |s| s.opacity(1.))
            })
            .child(if status.running {
                super::fx::pulse(icon, ("block-pulse", id), ambient, 0.35)
            } else {
                icon.into_any_element()
            })
            .child(div().min_w_0().truncate().child(ty.label().to_string()))
            .child("·")
            .child(div().flex_none().child(note))
            .when(trusted, |m| m.child(refresh))
            // Not a button: the click reaches the editor's row, which opens the config.
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .items_center()
                    .cursor(CursorStyle::PointingHand)
                    .hover(|s| s.text_color(theme.foreground))
                    .child(Icon::new(IconName::Pencil).xsmall())
                    .child("Edit"),
            );
        let allow = (!trusted).then(|| {
            h_flex()
                .gap_2()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("Block scripts are off in this workspace."),
                )
                .child(
                    Button::new(("block-allow", id))
                        .small()
                        .rounded(crate::components::CONTROL)
                        .label("Allow…")
                        .on_click(|_, window, cx| {
                            cx.stop_propagation();
                            allow_blocks(window, cx);
                        }),
                )
        });

        let controls = ControlCtx {
            id,
            ty: ty.name.clone(),
            config: fence.config.clone(),
            host: self.host.clone(),
            enabled: trusted && self.host.is_some(),
            running: status.running,
        };
        let body = shown.as_ref().and_then(|out| {
            (!out.markdown.trim().is_empty()).then(|| {
                // Clicks here select text, copy and follow links; the note editor must not take
                // them as "edit this block" (that's the meta line's Edit). The click is claimed
                // instead of stopped: stopping it would also swallow the mouse-up that ends a
                // text selection, which then keeps following the pointer.
                div()
                    .id(("block-body", id))
                    .cursor(CursorStyle::IBeam)
                    .on_click(|event, _, _| claim_click(event.position()))
                    .child(
                        output_view(
                            ("block-out", id),
                            out.markdown.clone(),
                            self.style.clone(),
                            self.dir.clone(),
                        )
                        .plugin(ControlsPlugin(controls)),
                    )
                    .into_any_element()
            })
        });
        let error = status.output.as_ref().filter(|o| !o.ok).map(|out| {
            let open = blocks::details_open(&key, cx);
            let first = out.stderr.lines().next().unwrap_or_default().to_string();
            let more = out.stderr.lines().nth(1).is_some();
            let toggle_key = key.clone();
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .id(("block-err", id))
                        .gap_1()
                        .items_center()
                        .text_xs()
                        .text_color(theme.danger)
                        .when(more, |d| {
                            d.cursor(CursorStyle::PointingHand)
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    blocks::toggle_details(&toggle_key, cx);
                                })
                        })
                        .when(more, |d| {
                            d.child(
                                Icon::new(if open {
                                    IconName::ChevronDown
                                } else {
                                    IconName::ChevronRight
                                })
                                .xsmall()
                                .text_color(theme.danger),
                            )
                        })
                        .child(div().min_w_0().truncate().child(first)),
                )
                .when(open, |d| {
                    d.child(
                        div()
                            .text_xs()
                            .font_family(theme.mono_font_family.clone())
                            .text_color(theme.muted_foreground)
                            .whitespace_normal()
                            .child(out.stderr.clone()),
                    )
                })
        });

        flat.group(group)
            .children(allow)
            .children(body)
            .children(error)
            .child(meta)
            .into_any_element()
    }
}

thread_local! {
    /// Where and when the last click inside a block's output landed.
    static CLAIMED_CLICK: std::cell::Cell<Option<(Point<Pixels>, Instant)>> =
        const { std::cell::Cell::new(None) };
}

fn claim_click(position: Point<Pixels>) {
    CLAIMED_CLICK.set(Some((position, Instant::now())));
}

/// True (once) if the click at `position` was inside a block's output: a surrounding editor
/// should leave it alone. Clicks bubble from the output to its container within one dispatch.
pub fn take_claimed_click(position: Point<Pixels>) -> bool {
    CLAIMED_CLICK
        .take()
        .is_some_and(|(at, when)| at == position && when.elapsed() < Duration::from_millis(500))
}

/// Asks before letting this workspace's custom blocks run their scripts.
fn allow_blocks(window: &mut Window, cx: &mut App) {
    let name = crate::workspaces::get(cx).active().name.clone();
    super::confirm::confirm(
        window,
        cx,
        "Allow block scripts?",
        format!(
            "Custom blocks in “{name}” run the scripts in its blocks folder on this Mac, with \
             your access to files and the network. Allow only if you trust what's in that folder. \
             You can turn this off in Settings."
        ),
        "Allow",
        |_, cx| crate::workspaces::set_blocks_trusted(true, cx),
    );
}

const FRONTMATTER: &str = "frontmatter";

/// A leading `---` YAML block, shown like the note's own properties.
struct FrontmatterPlugin;

/// Top-level `key: value` pairs; lists (`[a, b]` or `- a` lines) become several values.
#[derive(Debug, PartialEq)]
struct Frontmatter(Vec<(String, Vec<String>)>);

fn parse_frontmatter(yaml: &str) -> Frontmatter {
    let unquote = |v: &str| v.trim().trim_matches(['"', '\'']).to_string();
    let mut entries: Vec<(String, Vec<String>)> = Vec::new();
    for line in yaml.lines() {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        let indented = line.starts_with([' ', '\t']);
        if let (false, Some((key, value))) = (indented, line.split_once(':')) {
            let value = value.trim();
            let values = match value.strip_prefix('[').and_then(|v| v.strip_suffix(']')) {
                Some(list) => list
                    .split(',')
                    .map(unquote)
                    .filter(|v| !v.is_empty())
                    .collect(),
                None if value.is_empty() => Vec::new(),
                None => vec![unquote(value)],
            };
            entries.push((key.trim().to_string(), values));
        } else if let Some((_, values)) = entries.last_mut() {
            values.push(unquote(line.trim().trim_start_matches("- ")));
        }
    }
    Frontmatter(entries)
}

impl MarkdownPlugin for FrontmatterPlugin {
    fn is_block(&self) -> bool {
        true
    }

    fn name(&self) -> &str {
        FRONTMATTER
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        cx: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Yaml(yaml) = node else {
            return None;
        };
        Some(
            MarkdownNode::new(FRONTMATTER, parse_frontmatter(&yaml.value))
                .text(yaml.value.clone())
                .markdown(cx.node_source(node).unwrap_or(&yaml.value).to_string()),
        )
    }

    fn render(&self, node: &MarkdownNode, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let entries = node
            .data::<Frontmatter>()
            .map(|f| f.0.as_slice())
            .unwrap_or_default();
        v_flex()
            .w_full()
            .mb_2()
            .pb_2()
            .border_b_1()
            .border_color(theme.border)
            .children(entries.iter().map(|(key, values)| {
                let value = if values.len() > 1 {
                    // Lists read as tags.
                    h_flex()
                        .flex_wrap()
                        .gap_1()
                        .children(values.iter().map(|v| {
                            div()
                                .px_2()
                                .rounded_full()
                                .bg(theme.secondary)
                                .text_xs()
                                .child(v.clone())
                        }))
                        .into_any_element()
                } else {
                    div()
                        .min_w_0()
                        .text_sm()
                        .child(values.first().cloned().unwrap_or_default())
                        .into_any_element()
                };
                super::property_row(IconName::FileText, key.clone(), theme).child(value)
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frontmatter_scalars_and_lists() {
        let f = parse_frontmatter(
            "title: \"What\"\ndate: 2026-03-26\ntags: [\"a\", b]\nowners:\n  - Ann\n  - Bo\n# note\nempty:",
        );
        assert_eq!(
            f.0,
            vec![
                ("title".into(), vec!["What".into()]),
                ("date".into(), vec!["2026-03-26".into()]),
                ("tags".into(), vec!["a".into(), "b".into()]),
                ("owners".into(), vec!["Ann".into(), "Bo".into()]),
                ("empty".into(), vec![]),
            ]
        );
    }
}

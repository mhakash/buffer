//! Images in the editor. A paragraph made only of images (`![name|300](<path>)`, the optional
//! `|300` after the name is the width in points) is drawn as a row: one image at its natural
//! size, several side by side (up to three per line, wrapping). Dragging an image's right edge
//! resizes it, clicking opens it full-window, dragging one over another puts them side by side. ⌘V with an image on the clipboard saves it into
//! the note's files folder and links it, like any uploaded file.

use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _};
use gpui_kit::{
    ClickEvent, ClipboardEntry, Context, CursorStyle, Hsla, MouseButton, MouseDownEvent,
    MouseMoveEvent, ObjectFit, StyledImage, Window, assets::IconName, canvas, div, img, prelude::*,
    px,
};

use super::{
    BlockEditor,
    drag::{DraggedBlocks, drag_preview},
    files::Place,
    model::Kind,
};
use crate::{
    components::{Download, lightbox, resolve_image},
    files,
};

const MIN_WIDTH: f32 = 60.;
const GAP: f32 = 8.;
const PER_ROW: usize = 3;

/// One image of a paragraph.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct ImageRef {
    pub name: String,
    pub url: String,
    pub width: Option<f32>,
}

/// An image being resized: which, and where the drag began.
#[derive(Clone, Copy)]
pub(super) struct Resize {
    id: u64,
    index: usize,
    x0: f32,
    w0: f32,
    width: f32,
}

/// Key of image `index` in block `id` (element ids and `image_bounds`).
fn key(id: u64, index: usize) -> u64 {
    id << 8 | (index as u64 & 0xff)
}

/// The images of a paragraph holding nothing else.
pub(super) fn parse(text: &str) -> Option<Vec<ImageRef>> {
    let mut rest = text.trim();
    let mut out = Vec::new();
    while !rest.is_empty() {
        let after = rest.strip_prefix("![")?;
        let close = after.find("](")?;
        let alt = &after[..close];
        let target = &after[close + 2..];
        let (url, tail) = if let Some(t) = target.strip_prefix('<') {
            let end = t.find(">)")?;
            (&t[..end], &t[end + 2..])
        } else {
            let end = target.find(')')?;
            (&target[..end], &target[end + 1..])
        };
        if url.is_empty() || alt.contains(']') {
            return None;
        }
        let (name, width) = match alt.rsplit_once('|') {
            Some((name, w)) => match w.trim().parse::<f32>() {
                Ok(w) if w > 0. => (name, Some(w)),
                _ => (alt, None),
            },
            None => (alt, None),
        };
        out.push(ImageRef {
            name: name.to_string(),
            url: url.to_string(),
            width,
        });
        rest = tail.trim_start();
    }
    (!out.is_empty()).then_some(out)
}

/// A row's images as full-view gallery items.
fn gallery(images: &[ImageRef], dir: &std::path::Path) -> Vec<lightbox::Item> {
    images
        .iter()
        .map(|image| {
            let source = resolve_image(&image.url.clone().into(), dir);
            lightbox::Item {
                download: Download::of(&source),
                source,
                canvas: None,
            }
        })
        .collect()
}

fn format(images: &[ImageRef]) -> String {
    images
        .iter()
        .map(|i| {
            let alt = match i.width {
                Some(w) => format!("{}|{}", i.name, w.round() as u32),
                None => i.name.clone(),
            };
            format!("![{alt}](<{}>)", i.url)
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Runs of consecutive image links become one paragraph, so they lay out as a row.
pub(super) fn group(links: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut prev_image = false;
    for link in links {
        let image = link.starts_with("![");
        match out.last_mut() {
            Some(last) if image && prev_image => {
                last.push(' ');
                last.push_str(&link);
            }
            _ => out.push(link),
        }
        prev_image = image;
    }
    out
}

impl BlockEditor {
    /// ⌘V with images on the clipboard: saved into the files folder and inserted at `place`.
    /// False when there's nothing to paste (or nowhere to save it).
    pub(super) fn paste_images(&mut self, place: Place, cx: &mut Context<Self>) -> bool {
        let Some(item) = cx.read_from_clipboard() else {
            return false;
        };
        let (Some(dir), Some(sub)) = (self.files_dir(), self.files.clone()) else {
            return false;
        };
        let stamp = chrono::Local::now().format("%Y-%m-%d at %H.%M.%S");
        let mut links = Vec::new();
        for entry in item.entries() {
            if let ClipboardEntry::Image(image) = entry {
                let name = format!("Pasted image {stamp}.{}", image.format.extension());
                match files::save_bytes(&dir, &name, image.bytes()) {
                    Ok(name) => links.push(files::markdown_link(&name, &format!("{sub}/{name}"))),
                    Err(err) => eprintln!("couldn't save the pasted image: {err:#}"),
                }
            }
        }
        if links.is_empty() {
            return false;
        }
        self.insert_links(place, links, cx);
        true
    }

    /// Opens block `ix`'s images in the full view as a gallery, at its first image. False
    /// when the block isn't a row of images.
    pub(super) fn open_images(
        &self,
        ix: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(images) = self
            .doc
            .blocks
            .get(ix)
            .filter(|b| b.kind == Kind::Paragraph)
            .and_then(|b| parse(&b.text))
        else {
            return false;
        };
        lightbox::open_gallery(gallery(&images, &self.dir), 0, window, cx);
        true
    }

    /// The row of images for block `ix`.
    pub(super) fn render_images(
        &self,
        ix: usize,
        images: &[ImageRef],
        cx: &Context<Self>,
    ) -> gpui_kit::AnyElement {
        let block = &self.doc.blocks[ix];
        let id = block.id;
        let theme = cx.theme().clone();
        let avail = self.row_bounds.borrow().get(ix).map_or(0., |b| {
            f32::from(b.size.width) - self.gutter() - block.indent as f32 * 24.
        });
        let avail = if avail > 100. { avail } else { 640. };
        let per_row = images.len().clamp(1, PER_ROW) as f32;
        let share = (avail - GAP * (per_row - 1.)) / per_row - 0.5;
        let multi = images.len() > 1;
        let selected = self.is_selected(ix);
        let items = gallery(images, &self.dir);

        div()
            .id(("blk-images", id))
            .flex_1()
            .min_w_0()
            .flex()
            .flex_row()
            .flex_wrap()
            .items_start()
            .gap(px(GAP))
            .py_1()
            .children(images.iter().enumerate().map(|(i, image)| {
                let source = resolve_image(&image.url.clone().into(), &self.dir);
                let k = key(id, i);
                let resizing = self.resize.filter(|r| r.id == id && r.index == i);
                let width = resizing
                    .map(|r| r.width)
                    .or(image.width)
                    .or(multi.then_some(share));
                let bounds = self.image_bounds.clone();
                let download = Download::of(&source);
                let group = format!("blk-img-{k}");
                let drag = DraggedBlocks {
                    editor: cx.entity_id(),
                    ids: vec![id],
                    label: if image.name.is_empty() {
                        "Image".into()
                    } else {
                        image.name.clone().into()
                    },
                    part: Some(i),
                };
                let lands = |pos: usize| self.side_drop == Some((id, pos));
                let line = |left: bool| {
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .when(left, |d| d.left(px(-GAP / 2. - 1.5)))
                        .when(!left, |d| d.right(px(-GAP / 2. - 1.5)))
                        .w(px(3.))
                        .rounded_full()
                        .bg(theme.primary)
                };
                let picture = img(source)
                    .object_fit(ObjectFit::Contain)
                    .rounded_lg()
                    .max_w_full()
                    .when_some(width, |p, w| p.w(px(w)));
                div()
                    .id(("blk-img", k))
                    .group(group.clone())
                    .relative()
                    .flex_none()
                    .max_w_full()
                    .when(self.dragging_image == Some((id, i)), |d| d.opacity(0.4))
                    .cursor(CursorStyle::PointingHand)
                    .on_drag(drag, |drag: &DraggedBlocks, _, _, cx| {
                        drag_preview(drag, cx)
                    })
                    .on_click({
                        let items = items.clone();
                        move |_, window, cx| {
                            cx.stop_propagation();
                            lightbox::open_gallery(items.clone(), i, window, cx);
                        }
                    })
                    .child(
                        canvas(
                            move |b, _, _| {
                                bounds.borrow_mut().insert(k, b);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full(),
                    )
                    .child(picture)
                    // Outside the picture, so its own edge colors can't hide the ring.
                    .when(selected, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top(px(-3.))
                                .bottom(px(-3.))
                                .left(px(-3.))
                                .right(px(-3.))
                                .rounded_xl()
                                .border_2()
                                .border_color(theme.primary),
                        )
                    })
                    .when_some(download, |d, download| {
                        d.child(
                            div()
                                .id(("blk-img-download", k))
                                .absolute()
                                .top(px(8.))
                                .right(px(16.))
                                .p_1()
                                .rounded_md()
                                .border_1()
                                .border_color(theme.border)
                                .bg(theme.background.opacity(0.85))
                                .text_color(theme.muted_foreground)
                                .hover(|s| s.text_color(theme.foreground))
                                .opacity(0.)
                                .group_hover(group.clone(), |s| s.opacity(1.))
                                .child(Icon::new(IconName::Download).xsmall())
                                .on_click(cx.listener(
                                    move |this, event: &ClickEvent, window, cx| {
                                        cx.stop_propagation();
                                        this.open_download_menu(
                                            download.clone(),
                                            event.position(),
                                            window,
                                            cx,
                                        );
                                    },
                                )),
                        )
                    })
                    .when(lands(i), |d| d.child(line(true)))
                    .when(lands(i + 1) && i + 1 == images.len(), |d| {
                        d.child(line(false))
                    })
                    .child(
                        div()
                            .id(("blk-img-edge", k))
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .right(px(-2.))
                            .w(px(12.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor(CursorStyle::ResizeLeftRight)
                            .opacity(if resizing.is_some() { 1. } else { 0. })
                            .group_hover(group, |s| s.opacity(1.))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    let w0 = this
                                        .image_bounds
                                        .borrow()
                                        .get(&k)
                                        .map_or(MIN_WIDTH * 3., |b| f32::from(b.size.width));
                                    this.resize = Some(Resize {
                                        id,
                                        index: i,
                                        x0: f32::from(event.position.x),
                                        w0,
                                        width: w0,
                                    });
                                    cx.notify();
                                }),
                            )
                            .child(
                                div()
                                    .w(px(5.))
                                    .h(px(44.))
                                    .max_h_full()
                                    .rounded_full()
                                    .bg(Hsla::from(theme.foreground).opacity(0.55))
                                    .border_1()
                                    .border_color(Hsla::from(theme.background).opacity(0.8)),
                            ),
                    )
            }))
            .into_any_element()
    }

    /// Range a "side by side" menu item acts on: the selection, or for a single image row also
    /// the image row above it.
    fn join_range(&self, range: std::ops::Range<usize>) -> std::ops::Range<usize> {
        if range.len() == 1 && range.start > 0 {
            range.start - 1..range.end
        } else {
            range
        }
    }

    /// Menu availability for `range`: (images can be put side by side, a row can be split).
    pub(super) fn image_menu(&self, range: &std::ops::Range<usize>) -> (bool, bool) {
        let rows = |r: std::ops::Range<usize>| -> Option<Vec<usize>> {
            self.doc.blocks[r]
                .iter()
                .map(|b| {
                    (b.kind == Kind::Paragraph)
                        .then(|| parse(&b.text))
                        .flatten()
                        .map(|i| i.len())
                })
                .collect()
        };
        let join = self.join_range(range.clone());
        let joinable = join.len() >= 2 && rows(join).is_some();
        let splittable = rows(range.clone()).is_some_and(|counts| counts.iter().any(|n| *n > 1));
        (joinable, splittable)
    }

    /// Menu: the image rows in (or just above) `range` become one row.
    pub(super) fn join_images(
        &mut self,
        range: std::ops::Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.join_range(range);
        let mut all = Vec::new();
        for block in &self.doc.blocks[range.clone()] {
            match (block.kind == Kind::Paragraph)
                .then(|| parse(&block.text))
                .flatten()
            {
                Some(images) => all.extend(images),
                None => return,
            }
        }
        if range.len() < 2 {
            return;
        }
        self.checkpoint();
        self.deactivate(cx);
        self.doc.blocks[range.start].set_text(format(&all));
        self.doc.blocks.drain(range.start + 1..range.end);
        self.doc.tidy();
        self.select(super::selection::Selection::one(range.start), window, cx);
        self.changed(cx);
    }

    /// Menu: every image in `range` gets its own line.
    pub(super) fn split_images(
        &mut self,
        range: std::ops::Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.checkpoint();
        self.deactivate(cx);
        let mut at = range.start;
        let mut end = range.end;
        while at < end {
            let images = (self.doc.blocks[at].kind == Kind::Paragraph)
                .then(|| parse(&self.doc.blocks[at].text))
                .flatten();
            if let Some(images) = images.filter(|i| i.len() > 1) {
                self.doc.blocks[at].set_text(format(&images[..1]));
                for (n, image) in images[1..].iter().enumerate() {
                    let block = self
                        .doc
                        .block(Kind::Paragraph, format(std::slice::from_ref(image)));
                    self.doc.blocks.insert(at + 1 + n, block);
                }
                end += images.len() - 1;
                at += images.len();
            } else {
                at += 1;
            }
        }
        self.doc.tidy();
        self.select(
            super::selection::Selection::span(range.start..end),
            window,
            cx,
        );
        self.changed(cx);
    }

    /// The images `drag` carries, when they're all images (so they can go beside others).
    fn dragged_images(&self, drag: &DraggedBlocks) -> Option<Vec<ImageRef>> {
        let images = |id: u64| {
            let block = &self.doc.blocks[self.index_of(id)?];
            (block.kind == Kind::Paragraph)
                .then(|| parse(&block.text))
                .flatten()
        };
        match drag.part {
            Some(part) => images(drag.ids[0])?.get(part).cloned().map(|i| vec![i]),
            None => {
                let mut all = Vec::new();
                for id in &drag.ids {
                    all.extend(images(*id)?);
                }
                Some(all)
            }
        }
    }

    /// Dragged images over an image: which row and position they'd land at (left or right
    /// half of the image under the pointer).
    pub(super) fn side_target(
        &self,
        drag: &DraggedBlocks,
        pos: gpui_kit::Point<gpui_kit::Pixels>,
    ) -> Option<(u64, usize)> {
        self.dragged_images(drag)?;
        let bounds = self.image_bounds.borrow();
        let (key, b) = bounds.iter().find(|(_, b)| b.contains(&pos))?;
        let (id, index) = (key >> 8, (*key & 0xff) as usize);
        let row = parse(&self.doc.blocks[self.index_of(id)?].text)?;
        if index >= row.len() || (drag.part.is_none() && drag.ids.contains(&id)) {
            return None;
        }
        let at = if pos.x < b.center().x {
            index
        } else {
            index + 1
        };
        // Dropping an image where it already is does nothing.
        match drag.part {
            Some(part) if drag.ids[0] == id && (at == part || at == part + 1) => None,
            _ => Some((id, at)),
        }
    }

    /// Takes the dragged images out of the document and returns them.
    fn detach(&mut self, drag: &DraggedBlocks) -> Option<Vec<ImageRef>> {
        let images = self.dragged_images(drag)?;
        match drag.part {
            Some(part) => {
                let ix = self.index_of(drag.ids[0])?;
                let mut rest = parse(&self.doc.blocks[ix].text)?;
                rest.remove(part);
                if rest.is_empty() {
                    self.doc.blocks.remove(ix);
                } else {
                    self.doc.blocks[ix].set_text(format(&rest));
                }
            }
            None => self.doc.blocks.retain(|b| !drag.ids.contains(&b.id)),
        }
        Some(images)
    }

    /// Dropped beside an image: they join that row at `pos`.
    pub(super) fn drop_beside(
        &mut self,
        drag: &DraggedBlocks,
        target: u64,
        pos: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dragged_images(drag).is_none() {
            return;
        }
        // Taking an image out of its own row first shifts what follows it.
        let pos = match drag.part {
            Some(part) if drag.ids[0] == target && part < pos => pos - 1,
            _ => pos,
        };
        self.checkpoint();
        let Some(images) = self.detach(drag) else {
            return;
        };
        let Some(ix) = self.index_of(target) else {
            return;
        };
        let Some(mut row) = parse(&self.doc.blocks[ix].text) else {
            return;
        };
        let at = pos.min(row.len());
        row.splice(at..at, images);
        self.doc.blocks[ix].set_text(format(&row));
        self.doc.tidy();
        self.select(super::selection::Selection::one(ix), window, cx);
        self.changed(cx);
    }

    /// One image dragged out of its row to between blocks: it gets a line of its own at
    /// `at` (an insertion index before the drag began).
    pub(super) fn drop_image_row(
        &mut self,
        drag: &DraggedBlocks,
        at: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.dragged_images(drag).is_none() {
            return;
        }
        let anchor = self.doc.blocks.get(at).map(|b| b.id);
        self.checkpoint();
        let Some(images) = self.detach(drag) else {
            return;
        };
        let at = anchor
            .and_then(|id| self.index_of(id))
            .unwrap_or(self.doc.blocks.len());
        let block = self.doc.block(Kind::Paragraph, format(&images));
        self.doc.blocks.insert(at, block);
        self.doc.tidy();
        self.select(super::selection::Selection::one(at), window, cx);
        self.changed(cx);
    }

    /// Pointer moved with an image's edge held: follow it.
    pub(super) fn drag_resize(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_resize(cx);
            return;
        }
        let Some(mut r) = self.resize else { return };
        let max = self
            .index_of(r.id)
            .and_then(|ix| self.row_bounds.borrow().get(ix).copied())
            .map_or(4000., |b| f32::from(b.size.width) - self.gutter());
        r.width = (r.w0 + f32::from(event.position.x) - r.x0).clamp(MIN_WIDTH, max.max(MIN_WIDTH));
        self.resize = Some(r);
        cx.notify();
    }

    /// Button released: the dragged width goes into the image's Markdown.
    pub(super) fn finish_resize(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.resize.take() else { return };
        let Some(ix) = self.index_of(r.id) else {
            return;
        };
        let block = &self.doc.blocks[ix];
        if block.kind != Kind::Paragraph {
            return;
        }
        let Some(mut images) = parse(&block.text) else {
            return;
        };
        let Some(image) = images.get_mut(r.index) else {
            return;
        };
        if image.width.is_some_and(|w| (w - r.width).abs() < 1.) || (r.width - r.w0).abs() < 1. {
            cx.notify();
            return;
        }
        image.width = Some(r.width.round());
        self.checkpoint();
        self.doc.blocks[ix].set_text(format(&images));
        self.changed(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_images_with_width() {
        let images = parse("![a b|300](<files/a b.png>) ![](x.png)").unwrap();
        assert_eq!(images.len(), 2);
        assert_eq!(images[0].name, "a b");
        assert_eq!(images[0].url, "files/a b.png");
        assert_eq!(images[0].width, Some(300.));
        assert_eq!(images[1].width, None);
        assert_eq!(format(&images), "![a b|300](<files/a b.png>) ![](<x.png>)");
    }

    #[test]
    fn text_is_not_an_image_row() {
        assert!(parse("hello ![a](b.png)").is_none());
        assert!(parse("![a](b.png) tail").is_none());
        assert!(parse("").is_none());
    }

    #[test]
    fn groups_adjacent_images() {
        let out = group(vec![
            "![a](<1>)".into(),
            "![b](<2>)".into(),
            "[f](<x>)".into(),
        ]);
        assert_eq!(out, vec!["![a](<1>) ![b](<2>)", "[f](<x>)"]);
    }
}

# GPUI and kit gotchas

Pitfalls of GPUI Kit `=0.12.0` and its pinned GPUI fork `gpui-pre 0.3.15`, and their fixes. Add a row when you hit a new one.

API source of truth: `~/.cargo/registry/src/*/{gpui-pre-0.3.15,gpui-base-0.12.0,gpui-component-0.12.0}/src`. Online docs track newer versions — verify there before using.

| Gotcha | Fix |
|---|---|
| Upgrading gpui-kit | bumps the pinned GPUI too; expect API breaks, do it as its own change. Rust 1.100.1 is pinned in `rust-toolchain.toml` (`str::trim_prefix`). Keep default features: `gpui-pre` is one of them |
| Date picker | kit dates are `jiff::civil`. Task due dates stay `chrono::NaiveDate`; convert in `pages/task_detail.rs` (`picker_date`, `naive_date`) |
| `KeyBinding::new("secondary-…")` panics at startup | use `actions::bind` (`KeyBinding::load` resolves `secondary` per OS) |
| Focus during window construction is dropped | `cx.defer_in(window, …)` (see `Workspace::new`) |
| `FocusHandle::focus` / `InputState::set_value` need `window, cx` | thread `window` through; subscribe with `subscribe_in` |
| macOS build needs full Xcode `metal` | not needed: gpui-kit enables `runtime_shaders` |
| Content in the kit `TitleBar` pushes the right side off-window | its inner bar sizes from content; give your growing child `.w_0().flex_1().min_w_0()` (see `render_title_bar`) |
| Filled child shows square corners inside a rounded `overflow_hidden` box | GPUI clips to a rectangle: round the child's own corners to match (see settings nav) |
| Overlay lets wheel/hover reach the page beneath | `.occlude()` on the overlay (see `render_settings`) |
| Window chrome | transparent title bar (`TitleBar::title_bar_options` + `TitleBar::window_options`); kit `TitleBar` owns dragging, so keep it rendered at the top |
| Focus state of an `InputState` | `entity.focus_handle(cx)` needs `gpui_kit::Focusable` in scope |
| `BoxShadow` literal | needs `inset: false` |
| Big text in `Input`/`Textarea` ignores parent `text_*` | kit pins height/size/padding; override on the input (`.h() .text_size() .px_0()`); Textarea padding comes from `with_size` (see `pages/notes.rs`) |
| `on_reopen` isn't on `App` | call on `Application` before `.run()` (see `main.rs`) |
| Closure in `.map()` needs `cx` → "captured variable cannot escape `FnMut`" | take `cx: &Context<Self>` (not `&mut`) in render helpers; `cx.listener` only needs `&` |
| Borrow conflict reading theme then calling `cx.listener` | `let theme = cx.theme().clone();` at top of render |
| Store read + later `cx` use | copy data out of `self.store.read(cx)` first (`to_vec()`, `cloned()`) |
| Intercept keys a focused `Textarea` would handle (Enter, Backspace, arrows, Tab) | `.capture_action` on an ancestor + `cx.stop_propagation()`; caret display row via `state.display_map().buffer_pos_to_display_pos` (see `editor/editing.rs`) |
| Our binding loses to a kit `Input` binding on the same keys | bind with context `"YourContext > Input"` (same depth, registered later, wins; see `editor/keymap.rs`) |
| Click on a child (handle, checkbox, button) also fires the parent row's `on_click` | `cx.stop_propagation()` in the child's handler |
| Selectable text (`TextView`) inside a clickable parent: stopping the click also swallows the mouse-up that ends the text selection (it keeps following the pointer) | don't stop it; claim it and let the parent check (`components::take_claimed_click`, used by block output in the editor) |
| `canvas` used to measure an element can report a shifted origin | prefer the element's own geometry (e.g. `InputState::text_bounds()`); a drag/drop target must contain the pointer (`on_drag_move` bounds, `on_drop` hitbox), so widen the root rather than letting children overflow it |
| Caret at a click on text that becomes an input | after it lays out (`text_bounds()` changed; retry `on_next_frame`), `window.dispatch_event` a MouseDown/Up clamped into it (`editor::replay_click`) |
| Hover-only row actions | parent `.group(name)`, child `.opacity(0.).group_hover(name, \|s\| s.opacity(1.))`; group name unique per row |
| `group_hover`/`hover` changing `display` (`.hidden()` → `.flex()`) panics "must call prepaint before paint" | only change opacity/colors on hover; to take no width, overlay the actions (`absolute`, see `pages/note_tree.rs`) |
| Element IDs | tuple form `("prefix", u64)`; keep prefixes unique per view |
| Mermaid look | `merman` (Mermaid.js port, as in Zed), all in `components/diagram.rs`; `Look` = app or a merman built-in theme (`with_native_theme`, `ThemePrecedence::Source` so a source Mermaid `theme` wins; then the app passes run); native output: `use_fonts` maps every `font-family` to an installed font by generic family (themes name uninstalled fonts; the measurer uses the same `font_for`, so boxes fit), `strip_canvas` drops the theme's canvas layer and the card takes its color (`Rendered::surface`), `contrast_labels` runs with the theme's text/canvas (its hex is upper case), no `round_boxes`; app look: config from the app theme in `diagram_config`, passed as site config via `SemanticParser::with_site_config` (merman ≥0.12 has no `Engine`) (neutral nodes, ELK layout = right-angle edges, sequence `wrap`; `json!` there is at its recursion limit, insert extra vars into the map; a global `fontSize` overrides `sequence.*FontSize`, as in Mermaid), edge label chips in `chip_labels` (paint inline: Mermaid's CSS beats SVG attributes; pill for one line, rounded box for more), arrowheads re-aimed along the route's last leg in `orient_arrows` (merman trims the end by the arrow, so a bend just before a node tilts `orient="auto"`, and ELK can end a route with a leg along the node's border; the route is base64 JSON in `data-points`), labels on author-colored shapes (`style`/`classDef`/subgraph fill, inline on the shape) switched to the theme text or background color, whichever contrasts more, in `contrast_labels` (an author `color:` is kept), mindmap branches started at the parent's center in `root_mindmap_edges` (merman starts them on the border with a sideways jog: wedge gaps under the node at thick strokes), sequence avatars/lifelines in `polish_sequence` (Mermaid's `#id line` rule widens every line), root size + rounded boxes in `polish_svg`; labels measured with GPUI's text system in `DIAGRAM_FONT` (usvg can't see the system font). usvg rejects a duplicate attribute and then draws nothing: check a blank diagram with resvg 0.49 (what gpui-pre 0.3.15 links) |
| Box with `w_full` + `max_w` + `aspect_ratio` is far too tall | Taffy takes height from the unclamped width; also set `max_h` (see `components/diagram.rs`) |
| SVG → bitmap file drawn with the on-screen fonts | `cx.svg_renderer()` `parse_svg` + `render_parsed`: pixels are straight-alpha **BGRA**, and a `ScaleFactor` is multiplied by `SMOOTH_SVG_SCALE_FACTOR` (2); see `components/download.rs` |
| SVG `img` shown larger than natural size is blurry (rasterized at natural × 2) | re-emit the SVG with scaled `width`/`height` (`scale_svg`) |
| Synthetic Esc (CGEvent) ignored in UI checks | macOS routes Esc through the input context; set the event's unicode string to `\u{1b}` |
| Enter in a single-line `Input` inside a kit dialog closes the dialog (the input propagates `Enter` → `Confirm`) | `.on_action(\|_: &Enter, …\|)` on a wrapper and don't propagate (see `components/file_editor.rs`) |
| Global shortcuts | bind with `secondary-` (cmd on mac, ctrl elsewhere), `None` context; handle on `Workspace` root via `.on_action` |
| `cx.notify()` on a non-view entity (e.g. `RichTextState`) doesn't repaint the view that draws it | the view `cx.observe(&entity, \|_, _, cx\| cx.notify())` |
| A mouse handler changes state but the screen updates only on the next pointer move | GPUI draws a frame only when something notified: `cx.notify()` whenever drawn state changes (e.g. `RichTextState::end_selecting` on release). A missed mouse-up shows as a move with `pressed_button: None` |
| Event tests that would catch a missing `cx.notify()` | the kit's `TestWindowExt` helpers (`click`, `drag`) redraw after every event and hide it: dispatch raw events with `window.dispatch_event` and draw only when the entity notified; `window.activate_window()` first or focus/blur listeners never fire (`editor/rich/tests.rs`) |
| Press on rendered Markdown (`markdown_view`) also starts its own selection and takes focus | take the press with `capture_any_mouse_down` + `cx.stop_propagation()` (see `render_body`) |
| Listener for ⌘ (or any modifier) going down/up never fires | `ModifiersChangedEvent` only travels the focus path: put `.on_modifiers_changed` on the focused element, not a sibling overlay (see `RichText`) |
| Padding or rounded corners on part of a text (inline code) | a highlight's `background_color` fills the glyphs' exact rectangle and text has no letter spacing: draw pads (narrow no-break spaces) into the laid-out text and paint rounded quads behind it; layout offsets are then drawn offsets (`rich::inline::Pads` maps them, see `editor/rich/element.rs` `code_backgrounds`) |
| Component `TextView` follows its container's text color only with no `.style()` (and `markdown_view` always sets one); its code block size is a fixed theme token | for text on a surface of its own use the base view, `gpui_kit::base::text::TextView`, with a full `gpui_kit::base::text::TextViewStyle` (colors, `with_code_block` size) — `components::surface_markdown_view`. `Window::with_rem_size` around it breaks table column widths |
| A second window (e.g. full screen on another display) | `gpui_kit::open_window` works from inside a view's update; give `display_id` and `WindowBounds::Windowed(display.bounds())`, `focus: false` to keep keys in the first window, then `window.defer(cx, |w, _| w.toggle_fullscreen())` in the new view's constructor. A view that should close it holds the `AnyWindowHandle` and calls `remove_window` (also from `cx.on_release`) — `slides/view.rs` |
| `with_font_family_overrides` does nothing on a range | it only changes runs lying wholly inside the range: give the range its own highlight run (e.g. a transparent `background_color`) |
| Pointer cursor over part of a text | hitboxes from `TextLayout::position_for_index` in a `canvas` prepaint, `set_cursor_style` in paint (`link_cursor` in `editor/rich/element.rs`) |
| Trackpad pinch / ⌘-scroll zoom | `.on_pinch` (`PinchEvent.delta`, macOS `magnifyWithEvent`) and `.on_scroll` with `modifiers.platform\|control`; see `components/lightbox.rs` |
| An image's natural size before layout | `window.use_asset::<ImgResourceLoader>` / `Image::use_render_image` → `RenderImage::size(0)` in device px; SVG ones are 2× (`render_size` is private), see `lightbox::natural_size` |
| Rendering a view to an image or file (export) | GPUI can't: `render_to_image` is test-support only. Lay out yourself (`slides/export/`); SVG → PNG works via `cx.svg_renderer()` (`components::diagram_png`) |
| Drawing a big vector scene with pan/zoom | `Path`s are binned in absolute window pixels (no reuse when panning) and stroked by tiny-skia per build: rasterize the visible part on a background thread instead (`resvg::render` with a transform into a `tiny_skia::Pixmap` → BGRA straight alpha → `RenderImage::new([image::Frame])`) and `paint_image` the last one moved/scaled meanwhile; `window.drop_image` each replaced one or the atlas grows (`pages/labs/excalidraw.rs`) |
| resvg slow on big viewports | every SVG `<image>` gets a pixmap-sized layer, raster images are decoded on each render, isolated groups (clip, opacity) get a layer up to 5× the pixmap: traverse the tree yourself (`excalidraw::Drawing::draw`), avoid clip paths. `resvg::render_node` positions a node at its bounds' origin (pre-translate back) and draws nothing for a zero-area bbox (a horizontal line), so hand it whole groups |
| Focus after page switch | `Workspace::navigate` must focus something rendered (composer or workspace handle) or actions stop dispatching |

## Windows

| Gotcha | Fix |
|---|---|
| Title-bar buttons/drag/double-click miss while something animates | GPUI answers the caption hit test (`WM_NCHITTEST`) only between frames, and drops input that lands mid-frame; `workspace::watch_title_bar` polls the OS cursor and pauses ambient motion (`fx::TitleBarHovered`) over the title bar. New looping animations must go through `fx::ambient`. Don't drive the pause from GPUI hover: the client→caption switch reports the pointer as leaving |
| `observe_window_bounds` fires with a zero/negative frame while the window is destroyed | `session::frame` returns `None` for it, so closing keeps the last good frame |
| A click on a title-bar control moves the window instead | The kit `TitleBar`'s drag area spans the whole bar and the caption hit test sees through plain elements. Wrap every clickable thing in the bar with `workspace::title_control` (or give it `.occlude()`, as tabs do) |
| Shortcut hints and "Reveal in Finder" read wrong | write labels in macOS form through `actions::keys` (⌘ → Ctrl+, ⇧ → Shift+…); use `actions::SHOW_IN_FOLDER` |

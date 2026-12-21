//! Slide themes. Their colors are data (like the diagram themes): fixed palettes a deck picks
//! by id, except **App**, which follows the app's light/dark theme.

use gpui_kit::base::text::TextViewStyle;
use gpui_kit::component::{ActiveTheme, h_flex, v_flex};
use gpui_kit::{
    App, Div, HighlightStyle, Hsla, ParentElement, SharedString, StyleRefinement, Styled, div, px,
    rems, rgb,
};

/// One slide look. `font`: a family for slide text (none: the app's font).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlideTheme {
    pub id: &'static str,
    pub name: &'static str,
    palette: Option<Palette>,
    font: Option<&'static str>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Palette {
    bg: u32,
    fg: u32,
    accent: u32,
    dark: bool,
}

/// A theme resolved against the app theme.
#[derive(Clone, Debug)]
pub struct Colors {
    pub bg: Hsla,
    pub fg: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    /// Controls, code and cards on the slide.
    pub surface: Hsla,
    pub border: Hsla,
    pub dark: bool,
    pub font: SharedString,
}

const fn fixed(
    id: &'static str,
    name: &'static str,
    bg: u32,
    fg: u32,
    accent: u32,
    dark: bool,
    font: Option<&'static str>,
) -> SlideTheme {
    SlideTheme {
        id,
        name,
        palette: Some(Palette {
            bg,
            fg,
            accent,
            dark,
        }),
        font,
    }
}

pub const APP: SlideTheme = SlideTheme {
    id: "app",
    name: "App",
    palette: None,
    font: None,
};

pub const ALL: [SlideTheme; 9] = [
    APP,
    fixed("white", "White", 0xffffff, 0x222222, 0x2a76dd, false, None),
    fixed("black", "Black", 0x191919, 0xeeeeee, 0x42affa, true, None),
    fixed(
        "paper",
        "Paper",
        0xf7f3e8,
        0x3b3226,
        0xb5542f,
        false,
        Some("Georgia"),
    ),
    fixed("night", "Night", 0x111111, 0xeeeeee, 0xe7ad52, true, None),
    fixed("moon", "Moon", 0x002b36, 0x93a1a1, 0x2aa198, true, None),
    fixed(
        "solarized",
        "Solarized",
        0xfdf6e3,
        0x586e75,
        0x268bd2,
        false,
        None,
    ),
    fixed("sky", "Sky", 0xeaf3fb, 0x2b3a4a, 0x3b82c4, false, None),
    fixed(
        "contrast",
        "High contrast",
        0x000000,
        0xffffff,
        0xffd60a,
        true,
        None,
    ),
];

impl SlideTheme {
    /// The theme with this id (case ignored, spaces as `-`).
    pub fn find(id: &str) -> Option<Self> {
        let id = id.trim().to_ascii_lowercase().replace(' ', "-");
        ALL.into_iter()
            .find(|t| t.id == id || t.name.to_ascii_lowercase().replace(' ', "-") == id)
    }

    /// The Settings default (**App** when unset or unknown).
    pub fn default(cx: &App) -> Self {
        crate::prefs::get(cx)
            .slide_theme
            .as_deref()
            .and_then(Self::find)
            .unwrap_or(APP)
    }

    pub fn next(self) -> Self {
        let ix = ALL.iter().position(|t| *t == self).unwrap_or(0);
        ALL[(ix + 1) % ALL.len()]
    }

    pub fn colors(&self, cx: &App) -> Colors {
        let theme = cx.theme();
        let font = self
            .font
            .map(SharedString::from)
            .unwrap_or_else(|| theme.font_family.clone());
        let Some(p) = self.palette else {
            return Colors {
                bg: theme.background,
                fg: theme.foreground,
                muted: theme.muted_foreground,
                accent: theme.ring,
                surface: theme.group_box,
                border: theme.border,
                dark: theme.is_dark(),
                font,
            };
        };
        let fg: Hsla = rgb(p.fg).into();
        let bg: Hsla = rgb(p.bg).into();
        Colors {
            bg,
            fg,
            muted: fg.opacity(0.62),
            accent: rgb(p.accent).into(),
            surface: if p.dark {
                gpui_kit::white().opacity(0.07)
            } else {
                gpui_kit::black().opacity(0.045)
            },
            border: fg.opacity(0.14),
            dark: p.dark,
            font,
        }
    }
}

impl Colors {
    /// Markdown on a slide whose body text is `size` points.
    pub fn text_style(&self, size: f32) -> TextViewStyle {
        let radius = px(size * 0.3);
        let rounded = |s: StyleRefinement| s.rounded(radius);
        TextViewStyle::default()
            .with_foreground(self.fg)
            .with_muted_foreground(self.muted)
            .with_link(self.accent)
            .with_link_hover(self.accent)
            .with_selection(self.accent.opacity(0.25))
            .with_code_background(self.surface)
            .with_border(self.border)
            // Rems are the window's (16 px): gaps follow the slide's text size instead.
            .with_paragraph_gap(rems(size * 0.55 / 16.))
            .with_code_block(rounded(
                StyleRefinement::default()
                    .text_size(px(size * 0.72))
                    .px(px(size * 0.8))
                    .pt(px(size * 1.1))
                    .pb(px(size * 0.6)),
            ))
            .with_table(rounded(StyleRefinement::default().bg(self.bg)))
            .with_table_head(
                StyleRefinement::default()
                    .bg(self.surface)
                    .text_color(self.fg),
            )
            .with_inline_code(HighlightStyle {
                background_color: Some(self.surface),
                ..Default::default()
            })
            .with_list_style(StyleRefinement::default().text_color(self.accent))
            .with_blockquote_style(
                StyleRefinement::default()
                    .border_color(self.accent)
                    .text_color(self.muted),
            )
            .with_dark(self.dark)
    }
}

/// A small picture of a theme: its background, a heading in its font and an accent line.
pub fn preview(theme: SlideTheme, cx: &App) -> Div {
    let c = theme.colors(cx);
    v_flex()
        .w_full()
        .h(px(64.))
        .px_3()
        .justify_center()
        .gap_1p5()
        .bg(c.bg)
        .font_family(c.font.clone())
        .child(
            h_flex()
                .gap_1()
                .items_baseline()
                .child(
                    div()
                        .text_size(px(17.))
                        .font_weight(gpui_kit::FontWeight::SEMIBOLD)
                        .text_color(c.fg)
                        .child("Aa"),
                )
                .child(div().text_size(px(11.)).text_color(c.muted).child("Slide")),
        )
        .child(div().w(px(28.)).h(px(3.)).rounded_sm().bg(c.accent))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_by_id_or_name() {
        assert_eq!(SlideTheme::find("Night").map(|t| t.id), Some("night"));
        assert_eq!(
            SlideTheme::find("high contrast").map(|t| t.id),
            Some("contrast")
        );
        assert!(SlideTheme::find("nope").is_none());
        assert_eq!(APP.next().id, "white");
        assert_eq!(ALL[ALL.len() - 1].next(), APP);
    }
}

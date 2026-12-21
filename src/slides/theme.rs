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
    pub mono: SharedString,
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
                mono: theme.mono_font_family.clone(),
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
            mono: theme.mono_font_family.clone(),
        }
    }
}

impl Colors {
    /// These colors on background `bg`: text turns light or dark when the theme's would not read.
    pub fn on(mut self, bg: Hsla) -> Self {
        let dark_bg = bg.l < 0.5;
        if dark_bg != self.dark {
            let fg: Hsla = if dark_bg {
                gpui_kit::white()
            } else {
                rgb(0x1f1f1f).into()
            };
            self.fg = fg;
            self.muted = fg.opacity(0.68);
            self.border = fg.opacity(0.16);
            self.surface = fg.opacity(if dark_bg { 0.1 } else { 0.06 });
            self.dark = dark_bg;
            if (self.accent.l < 0.5) == dark_bg {
                self.accent = fg;
            }
        }
        self.bg = bg;
        self
    }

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

/// `#rgb`, `#rrggbb`, `rgb(r, g, b)` or a common color name.
pub fn parse_color(value: &str) -> Option<Hsla> {
    let v = value.trim().to_ascii_lowercase();
    if let Some(hex) = v.strip_prefix('#') {
        let hex: String = match hex.len() {
            3 => hex.chars().flat_map(|c| [c, c]).collect(),
            6 => hex.to_string(),
            8 => hex[..6].to_string(),
            _ => return None,
        };
        return u32::from_str_radix(&hex, 16).ok().map(|n| rgb(n).into());
    }
    if let Some(args) = v
        .strip_prefix("rgba(")
        .or_else(|| v.strip_prefix("rgb("))
        .and_then(|r| r.strip_suffix(')'))
    {
        let parts: Vec<u32> = args
            .split(',')
            .take(3)
            .filter_map(|p| p.trim().parse::<f32>().ok())
            .map(|n| n.clamp(0., 255.) as u32)
            .collect();
        if let [r, g, b] = parts[..] {
            return Some(rgb((r << 16) | (g << 8) | b).into());
        }
        return None;
    }
    super::named_color(&v).map(|n| rgb(n).into())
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
        let white: Hsla = rgb(0xffffff).into();
        assert_eq!(parse_color("#fff"), Some(white));
        assert_eq!(parse_color("rgb(255, 255, 255)"), Some(white));
        assert_eq!(parse_color("White"), Some(white));
        assert!(parse_color("img.png").is_none());
    }
}

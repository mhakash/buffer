//! Excalidraw colors (CSS strings) and its dark mode, which draws every color through the
//! filter `invert(93%) hue-rotate(180deg)` (images are left as they are).

/// A color as SVG paint: `#rrggbb` and an alpha in 0–1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub r: f64,
    pub g: f64,
    pub b: f64,
    pub a: f64,
}

impl Rgba {
    pub const BLACK: Rgba = Rgba::rgb(0x1e as f64 / 255., 0x1e as f64 / 255., 0x1e as f64 / 255.);
    pub const WHITE: Rgba = Rgba::rgb(1., 1., 1.);

    pub const fn rgb(r: f64, g: f64, b: f64) -> Self {
        Self { r, g, b, a: 1. }
    }

    pub fn hex(self) -> String {
        let c = |v: f64| (v.clamp(0., 1.) * 255.).round() as u8;
        format!("#{:02x}{:02x}{:02x}", c(self.r), c(self.g), c(self.b))
    }

    /// 8-bit channels, alpha included.
    pub fn bytes(self) -> [u8; 4] {
        let c = |v: f64| (v.clamp(0., 1.) * 255.).round() as u8;
        [c(self.r), c(self.g), c(self.b), c(self.a)]
    }

    /// Excalidraw's dark mode: `invert(93%)` then `hue-rotate(180deg)`.
    pub fn dark(self) -> Self {
        let inv = |c: f64| 0.93 - 0.86 * c;
        let (r, g, b) = (inv(self.r), inv(self.g), inv(self.b));
        Self {
            r: (-0.574 * r + 1.43 * g + 0.144 * b).clamp(0., 1.),
            g: (0.426 * r + 0.43 * g + 0.144 * b).clamp(0., 1.),
            b: (0.426 * r + 1.43 * g - 0.856 * b).clamp(0., 1.),
            a: self.a,
        }
    }
}

/// A CSS color: `#rgb`, `#rgba`, `#rrggbb`, `#rrggbbaa`, `rgb()`/`rgba()`, `transparent` or a
/// common name. `None` for anything else and for fully transparent colors.
pub fn parse(css: &str) -> Option<Rgba> {
    let s = css.trim().to_ascii_lowercase();
    let color = if let Some(hex) = s.strip_prefix('#') {
        parse_hex(hex)?
    } else if let Some(args) = s
        .strip_prefix("rgba(")
        .or_else(|| s.strip_prefix("rgb("))
        .and_then(|rest| rest.strip_suffix(')'))
    {
        let parts: Vec<f64> = args
            .split([',', ' ', '/'])
            .filter(|p| !p.is_empty())
            .map(|p| match p.strip_suffix('%') {
                Some(pct) => pct.parse::<f64>().map(|v| v / 100. * 255.),
                None => p.parse::<f64>(),
            })
            .collect::<Result<_, _>>()
            .ok()?;
        let [r, g, b] = [*parts.first()?, *parts.get(1)?, *parts.get(2)?];
        let a = parts.get(3).copied().unwrap_or(1.);
        Rgba {
            r: r / 255.,
            g: g / 255.,
            b: b / 255.,
            a: if a > 1. { a / 255. } else { a },
        }
    } else {
        named(&s)?
    };
    (color.a > 0.).then_some(color)
}

fn parse_hex(hex: &str) -> Option<Rgba> {
    let digit = |i: usize, len: usize| -> Option<f64> {
        let v = u8::from_str_radix(hex.get(i..i + len)?, 16).ok()?;
        Some(if len == 1 { v * 17 } else { v } as f64 / 255.)
    };
    let (len, n) = match hex.len() {
        3 | 4 => (1, hex.len()),
        6 | 8 => (2, hex.len() / 2),
        _ => return None,
    };
    Some(Rgba {
        r: digit(0, len)?,
        g: digit(len, len)?,
        b: digit(2 * len, len)?,
        a: if n == 4 { digit(3 * len, len)? } else { 1. },
    })
}

fn named(name: &str) -> Option<Rgba> {
    let hex = match name {
        "transparent" => {
            return Some(Rgba {
                a: 0.,
                ..Rgba::WHITE
            });
        }
        "black" => "000000",
        "white" => "ffffff",
        "red" => "ff0000",
        "green" => "008000",
        "blue" => "0000ff",
        "yellow" => "ffff00",
        "orange" => "ffa500",
        "purple" => "800080",
        "pink" => "ffc0cb",
        "gray" | "grey" => "808080",
        "lightgray" | "lightgrey" => "d3d3d3",
        "darkgray" | "darkgrey" => "a9a9a9",
        "brown" => "a52a2a",
        "cyan" | "aqua" => "00ffff",
        "magenta" | "fuchsia" => "ff00ff",
        "navy" => "000080",
        "teal" => "008080",
        "lime" => "00ff00",
        "maroon" => "800000",
        "olive" => "808000",
        "silver" => "c0c0c0",
        "gold" => "ffd700",
        "indigo" => "4b0082",
        "violet" => "ee82ee",
        "salmon" => "fa8072",
        "coral" => "ff7f50",
        "tomato" => "ff6347",
        "beige" => "f5f5dc",
        _ => return None,
    };
    parse_hex(hex)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_css_colors() {
        assert_eq!(parse("#1e1e1e").unwrap().hex(), "#1e1e1e");
        assert_eq!(parse("#FFF").unwrap().hex(), "#ffffff");
        assert_eq!(parse("#ff000080").unwrap().a, 128. / 255.);
        assert_eq!(parse("rgb(255, 0, 0)").unwrap().hex(), "#ff0000");
        assert_eq!(parse("rgba(0,0,255,0.5)").unwrap().a, 0.5);
        assert_eq!(parse("Red").unwrap().hex(), "#ff0000");
        assert_eq!(parse("transparent"), None);
        assert_eq!(parse("#00000000"), None);
        assert_eq!(parse(""), None);
        assert_eq!(parse("nonsense"), None);
    }

    #[test]
    fn dark_mode_matches_excalidraw() {
        // White canvas → Excalidraw's dark canvas (#121212); default stroke → near white.
        assert_eq!(Rgba::WHITE.dark().hex(), "#121212");
        let stroke = Rgba::BLACK.dark();
        assert!(stroke.r > 0.75 && stroke.g > 0.75 && stroke.b > 0.75);
        // Hue turns back around: red stays reddish.
        let red = parse("#e03131").unwrap().dark();
        assert!(red.r > red.g && red.r > red.b);
    }
}

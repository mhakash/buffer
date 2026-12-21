//! System fonts for exported slides: the theme's family (or a close stand-in for the app's
//! system font), measured glyph by glyph, with a fallback face for characters it lacks.

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use fontdb::{Database, Family, Query, Source, Stretch, Style, Weight};

/// One face exported text uses: its file's bytes and metrics (in ems).
pub struct Face {
    pub data: Arc<Vec<u8>>,
    pub index: u32,
    pub family: String,
    pub ascender: f32,
    pub descender: f32,
    upem: f32,
}

/// Which face of a family a run wants.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct FontSpec {
    pub mono: bool,
    pub bold: bool,
    pub italic: bool,
}

pub struct Fonts {
    db: Database,
    files: HashMap<PathBuf, Arc<Vec<u8>>>,
    pub faces: Vec<Face>,
    by_id: HashMap<fontdb::ID, usize>,
    chosen: HashMap<(String, FontSpec), usize>,
    fallback: HashMap<char, Option<usize>>,
    advances: HashMap<(usize, char), Option<f32>>,
}

const SANS: &[&str] = if cfg!(windows) {
    &["Segoe UI", "Arial"]
} else if cfg!(target_os = "macos") {
    &["Helvetica Neue", "Helvetica", "Arial"]
} else {
    &[
        "Inter",
        "Noto Sans",
        "DejaVu Sans",
        "Liberation Sans",
        "Arial",
    ]
};

const MONO: &[&str] = if cfg!(windows) {
    &["Cascadia Mono", "Consolas", "Courier New"]
} else if cfg!(target_os = "macos") {
    &["Menlo", "SF Mono", "Monaco", "Courier New"]
} else {
    &["DejaVu Sans Mono", "Noto Sans Mono", "Liberation Mono"]
};

/// Families tried for characters the slide's font lacks (emoji, CJK, symbols).
const FALLBACK: &[&str] = &[
    "Apple Color Emoji",
    "Segoe UI Emoji",
    "Noto Color Emoji",
    "Apple Symbols",
    "Segoe UI Symbol",
    "PingFang SC",
    "Hiragino Sans",
    "Apple SD Gothic Neo",
    "Microsoft YaHei",
    "Yu Gothic",
    "Malgun Gothic",
    "Noto Sans CJK SC",
    "Arial Unicode MS",
];

impl Fonts {
    pub fn system() -> Self {
        let mut db = Database::new();
        db.load_system_fonts();
        Self {
            db,
            files: HashMap::new(),
            faces: Vec::new(),
            by_id: HashMap::new(),
            chosen: HashMap::new(),
            fallback: HashMap::new(),
            advances: HashMap::new(),
        }
    }

    /// The face for `spec` in `family` (a theme font name; `.`-names are the system font),
    /// else in a common stand-in.
    pub fn face(&mut self, family: &str, spec: FontSpec) -> usize {
        let key = (family.to_string(), spec);
        if let Some(&ix) = self.chosen.get(&key) {
            return ix;
        }
        let defaults = if spec.mono { MONO } else { SANS };
        let named: Vec<&str> = (!family.is_empty() && !family.starts_with('.'))
            .then_some(family)
            .into_iter()
            .chain(defaults.iter().copied())
            .collect();
        let mut families: Vec<Family> = named.iter().map(|n| Family::Name(n)).collect();
        families.push(if spec.mono {
            Family::Monospace
        } else {
            Family::SansSerif
        });
        let query = Query {
            families: &families,
            weight: if spec.bold {
                Weight::BOLD
            } else {
                Weight::NORMAL
            },
            stretch: Stretch::Normal,
            style: if spec.italic {
                Style::Italic
            } else {
                Style::Normal
            },
        };
        let id = self
            .db
            .query(&query)
            .or_else(|| self.db.faces().next().map(|f| f.id));
        let ix = id.and_then(|id| self.load(id)).unwrap_or(0);
        self.chosen.insert(key, ix);
        ix
    }

    fn load(&mut self, id: fontdb::ID) -> Option<usize> {
        if let Some(&ix) = self.by_id.get(&id) {
            return Some(ix);
        }
        let info = self.db.face(id)?;
        let family = info
            .families
            .first()
            .map(|f| f.0.clone())
            .unwrap_or_default();
        let index = info.index;
        let data = match &info.source {
            Source::File(path) | Source::SharedFile(path, _) => match self.files.get(path) {
                Some(data) => data.clone(),
                None => {
                    let data = Arc::new(std::fs::read(path).ok()?);
                    self.files.insert(path.clone(), data.clone());
                    data
                }
            },
            Source::Binary(data) => Arc::new(data.as_ref().as_ref().to_vec()),
        };
        let face = ttf_parser::Face::parse(&data, index).ok()?;
        let upem = face.units_per_em() as f32;
        let face = Face {
            ascender: face.ascender() as f32 / upem,
            descender: face.descender() as f32 / upem,
            upem,
            data,
            index,
            family,
        };
        self.faces.push(face);
        let ix = self.faces.len() - 1;
        self.by_id.insert(id, ix);
        Some(ix)
    }

    /// Advance of `c` in face `face`, in ems; `None` when the face has no glyph for it.
    fn advance(&mut self, face: usize, c: char) -> Option<f32> {
        if let Some(a) = self.advances.get(&(face, c)) {
            return *a;
        }
        let f = &self.faces[face];
        let a = ttf_parser::Face::parse(&f.data, f.index)
            .ok()
            .and_then(|parsed| {
                let glyph = parsed.glyph_index(c)?;
                Some(parsed.glyph_hor_advance(glyph).unwrap_or(0) as f32 / f.upem)
            });
        self.advances.insert((face, c), a);
        a
    }

    /// A face that has `c`, for text the slide's face can't show.
    fn fallback(&mut self, c: char) -> Option<usize> {
        if let Some(f) = self.fallback.get(&c) {
            return *f;
        }
        let mut found = None;
        let named: Vec<fontdb::ID> = FALLBACK
            .iter()
            .filter_map(|name| {
                self.db.query(&Query {
                    families: &[Family::Name(name)],
                    ..Query::default()
                })
            })
            .collect();
        let all: Vec<fontdb::ID> = self.db.faces().map(|f| f.id).collect();
        for id in named.into_iter().chain(all) {
            let has = self
                .db
                .with_face_data(id, |data, index| {
                    ttf_parser::Face::parse(data, index)
                        .ok()
                        .and_then(|f| f.glyph_index(c))
                        .is_some()
                })
                .unwrap_or(false);
            if has {
                found = self.load(id);
                break;
            }
        }
        self.fallback.insert(c, found);
        found
    }

    /// `text` split into pieces drawn in `face` or, for characters it lacks, a fallback face.
    pub fn segments(&mut self, face: usize, text: &str) -> Vec<(usize, String)> {
        let mut out: Vec<(usize, String)> = Vec::new();
        for c in text.chars() {
            let f = if c.is_whitespace() || c.is_control() || self.advance(face, c).is_some() {
                face
            } else {
                self.fallback(c).unwrap_or(face)
            };
            match out.last_mut() {
                Some((last, s)) if *last == f => s.push(c),
                _ => out.push((f, c.to_string())),
            }
        }
        out
    }

    /// Width of `text` in face `face` at `size`.
    pub fn width(&mut self, face: usize, text: &str, size: f32) -> f32 {
        text.chars()
            .map(|c| self.advance(face, c).unwrap_or(0.55))
            .sum::<f32>()
            * size
    }
}

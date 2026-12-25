//! The `.excalidraw` file format (JSON), read leniently: every field has a default, unknown
//! fields and element types are ignored, so files from older and newer Excalidraw versions load.

use std::collections::HashMap;

use serde::{Deserialize, Deserializer};

/// A whole `.excalidraw` file.
#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct File {
    pub elements: Vec<Element>,
    pub app_state: AppState,
    /// Images, by `Element::file_id`.
    pub files: HashMap<String, BinaryFile>,
}

#[derive(Debug, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppState {
    #[serde(deserialize_with = "or_default")]
    pub view_background_color: String,
}

impl Default for AppState {
    fn default() -> Self {
        Self {
            view_background_color: "#ffffff".into(),
        }
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct BinaryFile {
    #[serde(rename = "dataURL")]
    pub data_url: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Rectangle,
    Diamond,
    Ellipse,
    Arrow,
    Line,
    Freedraw,
    Text,
    Image,
    Frame,
    MagicFrame,
    Embeddable,
    Iframe,
    Selection,
    #[default]
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum FillStyle {
    #[default]
    Hachure,
    CrossHatch,
    Solid,
    Zigzag,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StrokeStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextAlign {
    #[default]
    Left,
    Center,
    Right,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VerticalAlign {
    #[default]
    Top,
    Middle,
    Bottom,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(default)]
pub struct Roundness {
    /// 1 legacy, 2 proportional, 3 adaptive.
    #[serde(rename = "type")]
    pub kind: u8,
    pub value: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Crop {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub natural_width: f64,
    pub natural_height: f64,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Element {
    pub id: String,
    #[serde(rename = "type")]
    pub kind: Kind,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    /// Radians, clockwise, around the element's center.
    pub angle: f64,
    #[serde(deserialize_with = "or_default")]
    pub stroke_color: String,
    #[serde(deserialize_with = "or_default")]
    pub background_color: String,
    #[serde(deserialize_with = "or_default")]
    pub fill_style: FillStyle,
    pub stroke_width: f64,
    #[serde(deserialize_with = "or_default")]
    pub stroke_style: StrokeStyle,
    /// 0 architect (clean), 1 artist, 2 cartoonist.
    pub roughness: f64,
    /// 0–100.
    pub opacity: f64,
    pub roundness: Option<Roundness>,
    pub seed: i64,
    pub is_deleted: bool,
    pub frame_id: Option<String>,
    // Linear elements and freedraw: points relative to `x`, `y`.
    #[serde(deserialize_with = "points")]
    pub points: Vec<[f64; 2]>,
    pub start_arrowhead: Option<String>,
    pub end_arrowhead: Option<String>,
    pub elbowed: bool,
    pub polygon: bool,
    // Text.
    #[serde(deserialize_with = "or_default")]
    pub text: String,
    pub font_size: f64,
    pub font_family: Option<u32>,
    #[serde(deserialize_with = "or_default")]
    pub text_align: TextAlign,
    #[serde(deserialize_with = "or_default")]
    pub vertical_align: VerticalAlign,
    pub line_height: Option<f64>,
    /// The shape or arrow this text labels.
    pub container_id: Option<String>,
    // Images.
    pub file_id: Option<String>,
    pub scale: Option<[f64; 2]>,
    pub crop: Option<Crop>,
    // Frames, embeds.
    pub name: Option<String>,
    pub link: Option<String>,
}

impl Default for Element {
    fn default() -> Self {
        Self {
            id: String::new(),
            kind: Kind::Unknown,
            x: 0.,
            y: 0.,
            width: 0.,
            height: 0.,
            angle: 0.,
            stroke_color: "#1e1e1e".into(),
            background_color: "transparent".into(),
            fill_style: FillStyle::Hachure,
            stroke_width: 2.,
            stroke_style: StrokeStyle::Solid,
            roughness: 1.,
            opacity: 100.,
            roundness: None,
            seed: 1,
            is_deleted: false,
            frame_id: None,
            points: Vec::new(),
            start_arrowhead: None,
            end_arrowhead: None,
            elbowed: false,
            polygon: false,
            text: String::new(),
            font_size: 20.,
            font_family: None,
            text_align: TextAlign::Left,
            vertical_align: VerticalAlign::Top,
            line_height: None,
            container_id: None,
            file_id: None,
            scale: None,
            crop: None,
            name: None,
            link: None,
        }
    }
}

impl Element {
    pub fn is_linear(&self) -> bool {
        matches!(self.kind, Kind::Arrow | Kind::Line)
    }

    pub fn is_frame(&self) -> bool {
        matches!(self.kind, Kind::Frame | Kind::MagicFrame)
    }
}

/// `null` (or a value of the wrong type) reads as the field's default.
fn or_default<'de, D, T>(de: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    let value = serde_json::Value::deserialize(de)?;
    Ok(T::deserialize(value).unwrap_or_default())
}

/// Points as `[[x, y], …]`; entries that aren't two finite numbers are dropped.
fn points<'de, D: Deserializer<'de>>(de: D) -> Result<Vec<[f64; 2]>, D::Error> {
    let value = serde_json::Value::deserialize(de)?;
    let Some(items) = value.as_array() else {
        return Ok(Vec::new());
    };
    Ok(items
        .iter()
        .filter_map(|p| {
            let p = p.as_array()?;
            let x = p.first()?.as_f64()?;
            let y = p.get(1)?.as_f64()?;
            (x.is_finite() && y.is_finite()).then_some([x, y])
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_leniently() {
        let file: File = serde_json::from_str(
            r##"{"type":"excalidraw","elements":[
                {"type":"rectangle","x":1,"y":2,"width":3,"height":4,"strokeColor":null,
                 "roundness":{"type":3},"fillStyle":"weird","newField":true},
                {"type":"sticker","x":0},
                {"type":"arrow","points":[[0,0],[10,"x"],[20,5]],"endArrowhead":"arrow"}
            ],"appState":{"viewBackgroundColor":null}}"##,
        )
        .unwrap();
        assert_eq!(file.elements.len(), 3);
        let rect = &file.elements[0];
        assert_eq!(rect.kind, Kind::Rectangle);
        assert_eq!(rect.stroke_color, "");
        assert_eq!(rect.fill_style, FillStyle::Other);
        assert_eq!(rect.roundness.unwrap().kind, 3);
        assert_eq!(rect.opacity, 100.);
        assert_eq!(file.elements[1].kind, Kind::Unknown);
        assert_eq!(file.elements[2].points, vec![[0., 0.], [20., 5.]]);
        assert_eq!(file.app_state.view_background_color, "");
    }
}

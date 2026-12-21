//! Laid-out slides as a PowerPoint file: every text block an editable text box at the place the
//! slide shows it, code in a box, tables as real tables, pictures cropped as on screen, speaker
//! notes in the notes pane. Written as Office Open XML into a zip.

use std::{collections::HashMap, fmt::Write as _};

use super::{
    fonts::Fonts,
    layout::{Align, Page, Para, Pic, Rgba, Run, Shape, Table, TextBox, bullet_x},
    zip::Zip,
};

/// EMUs per canvas unit: a 1280-wide slide is 12 192 000 EMU (13.33 in).
const EMU: f32 = 9525.;
/// Font sizes are in hundredths of a point; a canvas unit is 0.75 pt.
const SZ: f32 = 75.;

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
const REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const GROUP: &str = r#"<p:nvGrpSpPr><p:cNvPr id="1" name=""/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="0" cy="0"/><a:chOff x="0" y="0"/><a:chExt cx="0" cy="0"/></a:xfrm></p:grpSpPr>"#;
const CLR_MAP: &str = r#"bg1="lt1" tx1="dk1" bg2="lt2" tx2="dk2" accent1="accent1" accent2="accent2" accent3="accent3" accent4="accent4" accent5="accent5" accent6="accent6" hlink="hlink" folHlink="folHlink""#;

fn emu(v: f32) -> i64 {
    (v * EMU).round() as i64
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            // XML 1.0 has no other control characters.
            c if (c as u32) < 0x20 && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

fn rels(items: &[(String, &str, String, bool)]) -> String {
    let mut s = format!(
        "{XML}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">"
    );
    for (id, kind, target, external) in items {
        let mode = if *external {
            " TargetMode=\"External\""
        } else {
            ""
        };
        let kind = if kind.starts_with("http") {
            kind.to_string()
        } else {
            format!("{REL}/{kind}")
        };
        let _ = write!(
            s,
            "<Relationship Id=\"{id}\" Type=\"{kind}\" Target=\"{}\"{mode}/>",
            esc(target)
        );
    }
    s.push_str("</Relationships>");
    s
}

/// A slide's relationships while writing it: layout, notes, pictures, links.
struct SlideRels {
    items: Vec<(String, &'static str, String, bool)>,
    links: HashMap<String, String>,
    pics: HashMap<usize, String>,
}

impl SlideRels {
    fn next(&self) -> String {
        format!("rId{}", self.items.len() + 1)
    }

    fn link(&mut self, url: &str) -> String {
        if let Some(id) = self.links.get(url) {
            return id.clone();
        }
        let id = self.next();
        self.items
            .push((id.clone(), "hyperlink", url.to_string(), true));
        self.links.insert(url.to_string(), id.clone());
        id
    }

    fn pic(&mut self, pic: usize, media: &str) -> String {
        if let Some(id) = self.pics.get(&pic) {
            return id.clone();
        }
        let id = self.next();
        self.items
            .push((id.clone(), "image", format!("../media/{media}"), false));
        self.pics.insert(pic, id.clone());
        id
    }
}

pub fn write(
    title: &str,
    pages: &[Page],
    fonts: &mut Fonts,
    pics: &[Pic],
) -> anyhow::Result<Vec<u8>> {
    let (w, h) = pages
        .first()
        .map(|p| (p.w, p.h))
        .unwrap_or((super::layout::W, super::layout::W * 9. / 16.));
    let (cx, cy) = (emu(w), emu(h));
    let media = |pic: usize| format!("image{}.{}", pic + 1, pics[pic].ext);
    let mut zip = Zip::default();
    let mut used_pics: Vec<usize> = Vec::new();
    let mut slides_xml = Vec::new();
    let has_notes = pages.iter().any(|p| !p.notes.trim().is_empty());

    for (n, page) in pages.iter().enumerate() {
        let mut r = SlideRels {
            items: vec![(
                "rId1".into(),
                "slideLayout",
                "../slideLayouts/slideLayout1.xml".into(),
                false,
            )],
            links: HashMap::new(),
            pics: HashMap::new(),
        };
        if !page.notes.trim().is_empty() {
            r.items.push((
                "rId2".into(),
                "notesSlide",
                format!("../notesSlides/notesSlide{}.xml", n + 1),
                false,
            ));
        }
        let mut body = String::new();
        let mut id = 2;
        for shape in &page.shapes {
            shape_xml(
                &mut body,
                shape,
                &mut id,
                fonts,
                &mut r,
                &media,
                &mut used_pics,
            );
        }
        let name = page
            .title
            .as_deref()
            .map(|t| format!(" name=\"{}\"", esc(t)))
            .unwrap_or_default();
        let xml = format!(
            "{XML}<p:sld {NS}><p:cSld{name}><p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree>{GROUP}{body}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sld>",
            page.bg.hex()
        );
        slides_xml.push((xml, rels(&r.items)));
    }

    let first = pages.first();
    let theme = theme_xml(
        first.map(|p| p.bg).unwrap_or(Rgba([255, 255, 255, 255])),
        fonts
            .faces
            .first()
            .map(|f| f.family.clone())
            .unwrap_or_else(|| "Arial".into()),
    );

    // Content types first, as Office expects.
    let mut types = format!(
        "{XML}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\"><Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/><Default Extension=\"gif\" ContentType=\"image/gif\"/>"
    );
    let pml = "application/vnd.openxmlformats-officedocument.presentationml";
    let mut over = |part: &str, kind: &str| {
        let _ = write!(
            types,
            "<Override PartName=\"/{part}\" ContentType=\"{kind}\"/>"
        );
    };
    over(
        "ppt/presentation.xml",
        &format!("{pml}.presentation.main+xml"),
    );
    over(
        "ppt/slideMasters/slideMaster1.xml",
        &format!("{pml}.slideMaster+xml"),
    );
    over(
        "ppt/slideLayouts/slideLayout1.xml",
        &format!("{pml}.slideLayout+xml"),
    );
    over(
        "ppt/theme/theme1.xml",
        "application/vnd.openxmlformats-officedocument.theme+xml",
    );
    over("ppt/presProps.xml", &format!("{pml}.presProps+xml"));
    over("ppt/viewProps.xml", &format!("{pml}.viewProps+xml"));
    over("ppt/tableStyles.xml", &format!("{pml}.tableStyles+xml"));
    over(
        "docProps/core.xml",
        "application/vnd.openxmlformats-package.core-properties+xml",
    );
    over(
        "docProps/app.xml",
        "application/vnd.openxmlformats-officedocument.extended-properties+xml",
    );
    for n in 1..=pages.len() {
        over(
            &format!("ppt/slides/slide{n}.xml"),
            &format!("{pml}.slide+xml"),
        );
    }
    if has_notes {
        over(
            "ppt/notesMasters/notesMaster1.xml",
            &format!("{pml}.notesMaster+xml"),
        );
        over(
            "ppt/theme/theme2.xml",
            "application/vnd.openxmlformats-officedocument.theme+xml",
        );
        for (n, page) in pages.iter().enumerate() {
            if !page.notes.trim().is_empty() {
                over(
                    &format!("ppt/notesSlides/notesSlide{}.xml", n + 1),
                    &format!("{pml}.notesSlide+xml"),
                );
            }
        }
    }
    types.push_str("</Types>");
    zip.add("[Content_Types].xml", types.as_bytes())?;

    zip.add(
        "_rels/.rels",
        rels(&[
            ("rId1".into(), "officeDocument", "ppt/presentation.xml".into(), false),
            (
                "rId2".into(),
                "http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties",
                "docProps/core.xml".into(),
                false,
            ),
            ("rId3".into(), "extended-properties", "docProps/app.xml".into(), false),
        ])
        .as_bytes(),
    )?;
    zip.add(
        "docProps/core.xml",
        format!(
            "{XML}<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\"><dc:title>{}</dc:title><dc:creator>Buffer</dc:creator></cp:coreProperties>",
            esc(title)
        )
        .as_bytes(),
    )?;
    zip.add(
        "docProps/app.xml",
        format!(
            "{XML}<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"><Application>Buffer</Application><Slides>{}</Slides><Notes>{}</Notes></Properties>",
            pages.len(),
            pages.iter().filter(|p| !p.notes.trim().is_empty()).count()
        )
        .as_bytes(),
    )?;

    // The presentation and its parts.
    let mut pres_rels = vec![(
        "rId1".to_string(),
        "slideMaster",
        "slideMasters/slideMaster1.xml".to_string(),
        false,
    )];
    let mut slide_ids = String::new();
    for n in 1..=pages.len() {
        let rid = format!("rId{}", pres_rels.len() + 1);
        let _ = write!(slide_ids, "<p:sldId id=\"{}\" r:id=\"{rid}\"/>", 255 + n);
        pres_rels.push((rid, "slide", format!("slides/slide{n}.xml"), false));
    }
    let mut notes_master = String::new();
    if has_notes {
        let rid = format!("rId{}", pres_rels.len() + 1);
        notes_master =
            format!("<p:notesMasterIdLst><p:notesMasterId r:id=\"{rid}\"/></p:notesMasterIdLst>");
        pres_rels.push((
            rid,
            "notesMaster",
            "notesMasters/notesMaster1.xml".into(),
            false,
        ));
    }
    for (kind, target) in [
        ("theme", "theme/theme1.xml"),
        ("presProps", "presProps.xml"),
        ("viewProps", "viewProps.xml"),
        ("tableStyles", "tableStyles.xml"),
    ] {
        let rid = format!("rId{}", pres_rels.len() + 1);
        pres_rels.push((rid, kind, target.into(), false));
    }
    zip.add(
        "ppt/presentation.xml",
        format!(
            "{XML}<p:presentation {NS} saveSubsetFonts=\"1\"><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst>{notes_master}<p:sldIdLst>{slide_ids}</p:sldIdLst><p:sldSz cx=\"{cx}\" cy=\"{cy}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/></p:presentation>"
        )
        .as_bytes(),
    )?;
    zip.add(
        "ppt/_rels/presentation.xml.rels",
        rels(&pres_rels).as_bytes(),
    )?;
    zip.add(
        "ppt/presProps.xml",
        format!("{XML}<p:presentationPr {NS}/>").as_bytes(),
    )?;
    zip.add(
        "ppt/viewProps.xml",
        format!("{XML}<p:viewPr {NS}><p:normalViewPr><p:restoredLeft sz=\"15620\"/><p:restoredTop sz=\"94660\"/></p:normalViewPr><p:gridSpacing cx=\"76200\" cy=\"76200\"/></p:viewPr>").as_bytes(),
    )?;
    zip.add(
        "ppt/tableStyles.xml",
        format!("{XML}<a:tblStyleLst xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" def=\"{{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}}\"/>").as_bytes(),
    )?;
    zip.add("ppt/theme/theme1.xml", theme.as_bytes())?;
    zip.add(
        "ppt/slideMasters/slideMaster1.xml",
        format!(
            "{XML}<p:sldMaster {NS}><p:cSld><p:bg><p:bgRef idx=\"1001\"><a:schemeClr val=\"bg1\"/></p:bgRef></p:bg><p:spTree>{GROUP}</p:spTree></p:cSld><p:clrMap {CLR_MAP}/><p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst><p:txStyles><p:titleStyle><a:lvl1pPr><a:defRPr sz=\"4400\"/></a:lvl1pPr></p:titleStyle><p:bodyStyle><a:lvl1pPr><a:defRPr sz=\"2800\"/></a:lvl1pPr></p:bodyStyle><p:otherStyle><a:lvl1pPr><a:defRPr sz=\"1800\"/></a:lvl1pPr></p:otherStyle></p:txStyles></p:sldMaster>"
        )
        .as_bytes(),
    )?;
    zip.add(
        "ppt/slideMasters/_rels/slideMaster1.xml.rels",
        rels(&[
            (
                "rId1".into(),
                "slideLayout",
                "../slideLayouts/slideLayout1.xml".into(),
                false,
            ),
            ("rId2".into(), "theme", "../theme/theme1.xml".into(), false),
        ])
        .as_bytes(),
    )?;
    zip.add(
        "ppt/slideLayouts/slideLayout1.xml",
        format!(
            "{XML}<p:sldLayout {NS} type=\"blank\" preserve=\"1\"><p:cSld name=\"Blank\"><p:spTree>{GROUP}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>"
        )
        .as_bytes(),
    )?;
    zip.add(
        "ppt/slideLayouts/_rels/slideLayout1.xml.rels",
        rels(&[(
            "rId1".into(),
            "slideMaster",
            "../slideMasters/slideMaster1.xml".into(),
            false,
        )])
        .as_bytes(),
    )?;
    for (n, (xml, r)) in slides_xml.iter().enumerate() {
        zip.add(&format!("ppt/slides/slide{}.xml", n + 1), xml.as_bytes())?;
        zip.add(
            &format!("ppt/slides/_rels/slide{}.xml.rels", n + 1),
            r.as_bytes(),
        )?;
    }
    if has_notes {
        zip.add("ppt/theme/theme2.xml", theme.as_bytes())?;
        zip.add(
            "ppt/notesMasters/notesMaster1.xml",
            notes_master_xml().as_bytes(),
        )?;
        zip.add(
            "ppt/notesMasters/_rels/notesMaster1.xml.rels",
            rels(&[("rId1".into(), "theme", "../theme/theme2.xml".into(), false)]).as_bytes(),
        )?;
        for (n, page) in pages.iter().enumerate() {
            if page.notes.trim().is_empty() {
                continue;
            }
            zip.add(
                &format!("ppt/notesSlides/notesSlide{}.xml", n + 1),
                notes_xml(&page.notes).as_bytes(),
            )?;
            zip.add(
                &format!("ppt/notesSlides/_rels/notesSlide{}.xml.rels", n + 1),
                rels(&[
                    (
                        "rId1".into(),
                        "notesMaster",
                        "../notesMasters/notesMaster1.xml".into(),
                        false,
                    ),
                    (
                        "rId2".into(),
                        "slide",
                        format!("../slides/slide{}.xml", n + 1),
                        false,
                    ),
                ])
                .as_bytes(),
            )?;
        }
    }
    used_pics.sort_unstable();
    used_pics.dedup();
    for pic in used_pics {
        zip.add(&format!("ppt/media/{}", media(pic)), &pics[pic].bytes)?;
    }
    Ok(zip.finish())
}

fn fill_xml(c: Rgba) -> String {
    if c.alpha() >= 0.999 {
        format!(
            "<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>",
            c.hex()
        )
    } else {
        format!(
            "<a:solidFill><a:srgbClr val=\"{}\"><a:alpha val=\"{}\"/></a:srgbClr></a:solidFill>",
            c.hex(),
            (c.alpha() * 100_000.).round() as i64
        )
    }
}

fn xfrm(x: f32, y: f32, w: f32, h: f32) -> String {
    format!(
        "<a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>",
        emu(x),
        emu(y),
        emu(w.max(0.5)),
        emu(h.max(0.5))
    )
}

#[allow(clippy::too_many_arguments)]
fn shape_xml(
    out: &mut String,
    shape: &Shape,
    id: &mut u32,
    fonts: &mut Fonts,
    r: &mut SlideRels,
    media: &dyn Fn(usize) -> String,
    used: &mut Vec<usize>,
) {
    *id += 1;
    let n = *id;
    match shape {
        Shape::Rect {
            x,
            y,
            w,
            h,
            fill,
            radius,
            stroke,
        } => {
            let geom = if *radius > 0. {
                let adj = (radius / w.min(*h).max(0.01) * 100_000.)
                    .min(50_000.)
                    .round() as i64;
                format!(
                    "<a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val {adj}\"/></a:avLst></a:prstGeom>"
                )
            } else {
                "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>".into()
            };
            let fill = fill.map(fill_xml).unwrap_or_else(|| "<a:noFill/>".into());
            let line = match stroke {
                Some((c, width)) => format!("<a:ln w=\"{}\">{}</a:ln>", emu(*width), fill_xml(*c)),
                None => "<a:ln><a:noFill/></a:ln>".into(),
            };
            let _ = write!(
                out,
                "<p:sp><p:nvSpPr><p:cNvPr id=\"{n}\" name=\"Shape {n}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{}{geom}{fill}{line}</p:spPr></p:sp>",
                xfrm(*x, *y, *w, *h)
            );
        }
        Shape::Text(tb) => {
            let _ = write!(
                out,
                "<p:sp><p:nvSpPr><p:cNvPr id=\"{n}\" name=\"Text {n}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr>{}</p:sp>",
                text_xfrm(tb),
                text_body(tb, fonts, r, "p:txBody")
            );
        }
        Shape::Image {
            x,
            y,
            w,
            h,
            pic,
            crop,
        } => {
            let rid = r.pic(*pic, &media(*pic));
            used.push(*pic);
            let src = if crop.iter().any(|c| *c > 0.) {
                let v = |c: f32| (c * 100_000.).round() as i64;
                format!(
                    "<a:srcRect l=\"{}\" t=\"{}\" r=\"{}\" b=\"{}\"/>",
                    v(crop[0]),
                    v(crop[1]),
                    v(crop[2]),
                    v(crop[3])
                )
            } else {
                String::new()
            };
            let _ = write!(
                out,
                "<p:pic><p:nvPicPr><p:cNvPr id=\"{n}\" name=\"Picture {n}\"/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"{rid}\"/>{src}<a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",
                xfrm(*x, *y, *w, *h)
            );
        }
        Shape::Table(t) => table_xml(out, t, n, fonts, r),
    }
}

/// PowerPoint may set a line a hair wider than measured: wrapping boxes get a little slack
/// (on both sides when centered, so the center stays put).
fn text_xfrm(tb: &TextBox) -> String {
    if tb.nowrap {
        return xfrm(tb.x, tb.y, tb.w, tb.h);
    }
    let slack = tb.w * 0.03;
    match tb.paras.first().map(|p| p.align) {
        Some(Align::Center) => xfrm(tb.x - slack / 2., tb.y, tb.w + slack, tb.h),
        Some(Align::Right) => xfrm(tb.x - slack, tb.y, tb.w + slack, tb.h),
        _ => xfrm(tb.x, tb.y, tb.w + slack, tb.h),
    }
}

fn text_body(tb: &TextBox, fonts: &mut Fonts, r: &mut SlideRels, tag: &str) -> String {
    let wrap = if tb.nowrap { "none" } else { "square" };
    let mut s = format!(
        "<{tag}><a:bodyPr wrap=\"{wrap}\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" rtlCol=\"0\" anchor=\"t\"><a:noAutofit/></a:bodyPr><a:lstStyle/>"
    );
    if tag == "a:txBody" {
        // Table cells: no body properties of their own.
        s = format!("<{tag}><a:bodyPr/><a:lstStyle/>");
    }
    for para in &tb.paras {
        para_xml(&mut s, para, fonts, r);
    }
    let _ = write!(s, "</{tag}>");
    s
}

fn run_props(run: &Run, fonts: &mut Fonts, r: &mut SlideRels, tag: &str) -> String {
    let face = fonts.face(&run.family, run.spec);
    let family = esc(&fonts.faces[face].family);
    let mut attrs = format!(
        "lang=\"en-US\" sz=\"{}\" b=\"{}\" i=\"{}\"",
        (run.size * SZ).round() as i64,
        run.spec.bold as u8,
        run.spec.italic as u8
    );
    if run.strike {
        attrs.push_str(" strike=\"sngStrike\"");
    }
    if run.link.is_some() {
        attrs.push_str(" u=\"sng\"");
    }
    let mut inner = fill_xml(run.color);
    if let Some(bg) = run.code_bg {
        let _ = write!(
            inner,
            "<a:highlight><a:srgbClr val=\"{}\"/></a:highlight>",
            bg.hex()
        );
    }
    let _ = write!(
        inner,
        "<a:latin typeface=\"{family}\"/><a:ea typeface=\"{family}\"/><a:cs typeface=\"{family}\"/>"
    );
    if let Some(url) = &run.link {
        let rid = r.link(url);
        let _ = write!(inner, "<a:hlinkClick r:id=\"{rid}\"/>");
    }
    format!("<{tag} {attrs} dirty=\"0\">{inner}</{tag}>")
}

fn para_xml(s: &mut String, para: &Para, fonts: &mut Fonts, r: &mut SlideRels) {
    let algn = match para.align {
        Align::Left => "l",
        Align::Center => "ctr",
        Align::Right => "r",
    };
    let mut ppr = format!("<a:pPr algn=\"{algn}\"");
    if para.margin > 0. {
        let indent = match &para.bullet {
            Some(_) => bullet_x(para, fonts) - para.margin,
            None => 0.,
        };
        let _ = write!(
            ppr,
            " marL=\"{}\" indent=\"{}\"",
            emu(para.margin),
            emu(indent)
        );
    }
    let _ = write!(
        ppr,
        "><a:lnSpc><a:spcPts val=\"{}\"/></a:lnSpc><a:spcBef><a:spcPts val=\"{}\"/></a:spcBef>",
        (para.line * SZ).round() as i64,
        (para.before * SZ).round() as i64
    );
    match &para.bullet {
        Some(b) => {
            let family = esc(&fonts.faces[b.face].family);
            let number = b.text.strip_suffix('.').and_then(|n| n.parse::<u32>().ok());
            let _ = write!(
                ppr,
                "<a:buClr><a:srgbClr val=\"{}\"/></a:buClr><a:buSzPct val=\"100000\"/><a:buFont typeface=\"{family}\"/>",
                b.color.hex()
            );
            match number {
                Some(n) => {
                    let _ = write!(ppr, "<a:buAutoNum type=\"arabicPeriod\" startAt=\"{n}\"/>");
                }
                None => {
                    let _ = write!(ppr, "<a:buChar char=\"{}\"/>", esc(&b.text));
                }
            }
        }
        None => ppr.push_str("<a:buNone/>"),
    }
    ppr.push_str("</a:pPr>");
    s.push_str("<a:p>");
    s.push_str(&ppr);
    for run in &para.runs {
        let props = run_props(run, fonts, r, "a:rPr");
        for (i, part) in run.text.split('\n').enumerate() {
            if i > 0 {
                let _ = write!(s, "<a:br>{props}</a:br>");
            }
            if !part.is_empty() {
                let _ = write!(s, "<a:r>{props}<a:t>{}</a:t></a:r>", esc(part));
            }
        }
    }
    if let Some(run) = para.runs.last() {
        s.push_str(&run_props(run, fonts, r, "a:endParaRPr"));
    }
    s.push_str("</a:p>");
}

fn table_xml(out: &mut String, t: &Table, n: u32, fonts: &mut Fonts, r: &mut SlideRels) {
    let w: f32 = t.cols.iter().sum();
    let h: f32 = t.rows.iter().sum();
    let pad = emu(t.pad);
    let line = |side: &str| {
        format!(
            "<a:{side} w=\"9525\"><a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill></a:{side}>",
            t.border.hex()
        )
    };
    let mut s = format!(
        "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{n}\" name=\"Table {n}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr firstRow=\"1\"/><a:tblGrid>",
        emu(t.x),
        emu(t.y),
        emu(w),
        emu(h)
    );
    for c in &t.cols {
        let _ = write!(s, "<a:gridCol w=\"{}\"/>", emu(*c));
    }
    s.push_str("</a:tblGrid>");
    for (ri, (row, height)) in t.cells.iter().zip(&t.rows).enumerate() {
        let _ = write!(s, "<a:tr h=\"{}\">", emu(*height));
        for cell in row {
            s.push_str("<a:tc>");
            s.push_str(&text_body(cell, fonts, r, "a:txBody"));
            let fill = match (ri, t.header) {
                (0, Some(c)) => fill_xml(c),
                _ => "<a:noFill/>".into(),
            };
            let _ = write!(
                s,
                "<a:tcPr marL=\"{pad}\" marR=\"{pad}\" marT=\"{pad}\" marB=\"{pad}\">{}{}{}{}{fill}</a:tcPr></a:tc>",
                line("lnL"),
                line("lnR"),
                line("lnT"),
                line("lnB")
            );
        }
        s.push_str("</a:tr>");
    }
    s.push_str("</a:tbl></a:graphicData></a:graphic></p:graphicFrame>");
    out.push_str(&s);
}

fn notes_xml(notes: &str) -> String {
    let mut paras = String::new();
    for line in notes.lines() {
        if line.is_empty() {
            paras.push_str("<a:p><a:endParaRPr lang=\"en-US\" dirty=\"0\"/></a:p>");
        } else {
            let _ = write!(
                paras,
                "<a:p><a:r><a:rPr lang=\"en-US\" dirty=\"0\"/><a:t>{}</a:t></a:r></a:p>",
                esc(line)
            );
        }
    }
    format!(
        "{XML}<p:notes {NS}><p:cSld><p:spTree>{GROUP}<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image Placeholder 1\"/><p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"sldImg\"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp><p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes Placeholder 2\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{paras}</p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>"
    )
}

fn notes_master_xml() -> String {
    format!(
        "{XML}<p:notesMaster {NS}><p:cSld><p:bg><p:bgRef idx=\"1001\"><a:schemeClr val=\"bg1\"/></p:bgRef></p:bg><p:spTree>{GROUP}<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image Placeholder 1\"/><p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"sldImg\" idx=\"2\"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"381000\" y=\"685800\"/><a:ext cx=\"6096000\" cy=\"3429000\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/><a:ln w=\"12700\"><a:solidFill><a:prstClr val=\"black\"/></a:solidFill></a:ln></p:spPr></p:sp><p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes Placeholder 2\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" sz=\"quarter\" idx=\"3\"/></p:nvPr></p:nvSpPr><p:spPr><a:xfrm><a:off x=\"685800\" y=\"4400550\"/><a:ext cx=\"5486400\" cy=\"3600450\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr><p:txBody><a:bodyPr vert=\"horz\" lIns=\"91440\" tIns=\"45720\" rIns=\"91440\" bIns=\"45720\" rtlCol=\"0\"/><a:lstStyle/><a:p><a:pPr lvl=\"0\"/><a:r><a:rPr lang=\"en-US\"/><a:t>Notes</a:t></a:r></a:p></p:txBody></p:sp></p:spTree></p:cSld><p:clrMap {CLR_MAP}/><p:notesStyle><a:lvl1pPr marL=\"0\" algn=\"l\" defTabSz=\"914400\" rtl=\"0\" eaLnBrk=\"1\" latinLnBrk=\"0\" hangingPunct=\"1\"><a:defRPr sz=\"1200\" kern=\"1200\"><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill><a:latin typeface=\"+mn-lt\"/><a:ea typeface=\"+mn-ea\"/><a:cs typeface=\"+mn-cs\"/></a:defRPr></a:lvl1pPr></p:notesStyle></p:notesMaster>"
    )
}

/// A complete Office theme (PowerPoint wants every part), with the deck's font as both
/// heading and body font.
fn theme_xml(bg: Rgba, font: String) -> String {
    let font = esc(&font);
    let bg = bg.hex();
    let fills = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    let lines = "<a:ln w=\"6350\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill></a:ln>";
    format!(
        "{XML}<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"Buffer\"><a:themeElements><a:clrScheme name=\"Buffer\"><a:dk1><a:srgbClr val=\"000000\"/></a:dk1><a:lt1><a:srgbClr val=\"FFFFFF\"/></a:lt1><a:dk2><a:srgbClr val=\"1F1F1F\"/></a:dk2><a:lt2><a:srgbClr val=\"{bg}\"/></a:lt2><a:accent1><a:srgbClr val=\"4472C4\"/></a:accent1><a:accent2><a:srgbClr val=\"ED7D31\"/></a:accent2><a:accent3><a:srgbClr val=\"A5A5A5\"/></a:accent3><a:accent4><a:srgbClr val=\"FFC000\"/></a:accent4><a:accent5><a:srgbClr val=\"5B9BD5\"/></a:accent5><a:accent6><a:srgbClr val=\"70AD47\"/></a:accent6><a:hlink><a:srgbClr val=\"0563C1\"/></a:hlink><a:folHlink><a:srgbClr val=\"954F72\"/></a:folHlink></a:clrScheme><a:fontScheme name=\"Buffer\"><a:majorFont><a:latin typeface=\"{font}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:majorFont><a:minorFont><a:latin typeface=\"{font}\"/><a:ea typeface=\"\"/><a:cs typeface=\"\"/></a:minorFont></a:fontScheme><a:fmtScheme name=\"Buffer\"><a:fillStyleLst>{fills}{fills}{fills}</a:fillStyleLst><a:lnStyleLst>{lines}{lines}{lines}</a:lnStyleLst><a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst><a:bgFillStyleLst>{fills}{fills}{fills}</a:bgFillStyleLst></a:fmtScheme></a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>"
    )
}

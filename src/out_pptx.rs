//! PowerPoint backend: a deck to open, present and keep editing in PowerPoint
//! (or Keynote, LibreOffice, Google Slides), built from PowerPoint's own
//! elements and looking as close to mekuru's as they allow.
//!
//! A paragraph is one text box, a list one text box of bulleted or numbered
//! paragraphs, a table a PowerPoint table, a code block a filled text box, a
//! box of a diagram a shape with its label inside, an arrow a line with its
//! heads. Formulas are PowerPoint equations inside their paragraphs; readers
//! without them get mekuru's drawing. Pictures are pictures (SVG with a PNG
//! beside it), notes are notes.
//!
//! The fonts are embedded, cut down to the characters the deck uses and
//! turned into TrueType, which is what PowerPoint embeds.
//!
//! PowerPoint sets the text again, a little differently. So that nothing
//! falls apart, mekuru's line breaks stay in as breaks within the paragraph,
//! every line has mekuru's height, and each box has room beyond mekuru's width
//! for a line PowerPoint sets wider: no line wraps where mekuru did not, and
//! nothing below moves. What has no element of its own (a callout's box,
//! a plugin's drawing) is drawn with shapes, its text in boxes a line each.
//!
//! Steps become click animations: what appears at a step appears on that
//! click (a list item as its paragraph), what fades (code lines a highlight
//! leaves) takes that transparency. Elements with the same id on consecutive
//! slides are named `!!id` and the later slide gets the Morph transition,
//! which moves them as the HTML does.

use crate::base::{Color, Rect};
use crate::lir::*;
use crate::source::Diags;
use crate::text::Fonts;
use crate::view::{ImageData, ImageFormat, Role, Timeline};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;
use std::io::Write as _;

/// The canvas is in CSS pixels (1280 × 720 for 16:9), PowerPoint counts in
/// EMU: 914400 to the inch, 96 px to the inch, so 16:9 is PowerPoint's own
/// 13.333 × 7.5 in.
const EMU: f32 = 9525.0;

fn emu(v: f32) -> i64 {
    (v * EMU).round() as i64
}

/// Point size in hundredths, from px.
fn sz(px: f32) -> i64 {
    ((px * 0.75 * 100.0).round() as i64).clamp(100, 400000)
}

fn hex(c: Color) -> String {
    format!("{:02X}{:02X}{:02X}", c.r, c.g, c.b)
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            // XML 1.0 has no place for the other control characters.
            '\t' | '\n' | '\r' => o.push(ch),
            c if (c as u32) < 0x20 || c == '\u{fffe}' || c == '\u{ffff}' => {}
            c => o.push(c),
        }
    }
    o
}

const NS: &str = r#"xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main""#;
const XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";
const REL_IMAGE: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image";
const REL_LINK: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink";

pub fn pptx(deck: &LDeck, fonts: &Fonts, diags: &mut Diags) -> Result<Vec<u8>, String> {
    let mut media = Media::default();
    let mut parts: Vec<(String, Vec<u8>)> = Vec::new();
    // The characters each font sets, by its place in `fonts.list`.
    let mut used_fonts: BTreeMap<usize, BTreeSet<char>> = BTreeMap::new();
    let mut morphs = 0;
    let mut clicks = 0;

    for (i, s) in deck.slides.iter().enumerate() {
        let n = i + 1;
        let morph = i > 0 && shares_key(&deck.slides[i - 1].root, &s.root);
        morphs += morph as usize;
        let mut w = SlideWriter { fonts, next_id: 2, rels: Vec::new(), links: Vec::new(), media: &mut media, effects: Vec::new(), used_fonts: &mut used_fonts };
        let tree = w.slide(&s.root);
        w.uses(crate::text::FontId::Sans, &s.notes);
        clicks += w.effects.iter().filter(|e| e.step > 0).map(|e| e.step).collect::<BTreeSet<_>>().len();
        let timing = timing(&w.effects);
        let mut rels = String::new();
        rels.push_str("<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/>");
        rels.push_str(&format!("<Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesSlide\" Target=\"../notesSlides/notesSlide{n}.xml\"/>"));
        for (id, target) in &w.rels {
            rels.push_str(&format!("<Relationship Id=\"{id}\" Type=\"{REL_IMAGE}\" Target=\"../media/{target}\"/>"));
        }
        for (id, url) in &w.links {
            rels.push_str(&format!("<Relationship Id=\"{id}\" Type=\"{REL_LINK}\" Target=\"{}\" TargetMode=\"External\"/>", esc(url)));
        }
        let name = s.title.as_deref().map(|t| format!(" name=\"{}\"", esc(t))).unwrap_or_default();
        let xml = format!(
            "{XML}<p:sld {NS}><p:cSld{name}><p:bg><p:bgPr><a:solidFill><a:srgbClr val=\"{bg}\"/></a:solidFill><a:effectLst/></p:bgPr></p:bg><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>{tree}</p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr>{trans}{timing}</p:sld>",
            bg = hex(s.bg),
            trans = if morph { MORPH } else { "" },
        );
        parts.push((format!("ppt/slides/slide{n}.xml"), xml.into_bytes()));
        parts.push((format!("ppt/slides/_rels/slide{n}.xml.rels"), rels_doc(&rels).into_bytes()));
        parts.push((format!("ppt/notesSlides/notesSlide{n}.xml"), notes_slide(&s.notes).into_bytes()));
        parts.push((
            format!("ppt/notesSlides/_rels/notesSlide{n}.xml.rels"),
            rels_doc(&format!("<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesMaster\" Target=\"../notesMasters/notesMaster1.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"../slides/slide{n}.xml\"/>")).into_bytes(),
        ));
    }

    let count = deck.slides.len();
    let (font_parts, font_list, font_rels, font_note) = embed_fonts(fonts, &used_fonts);
    let (cx, cy) = (emu(deck.size.w), emu(deck.size.h));
    let sans = fonts.list.first().map(|f| f.name.clone()).unwrap_or_else(|| "Noto Sans JP".into());
    let theme = theme(&sans);

    // The package, its parts in the order readers expect.
    let mut ct = String::from("<Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/><Default Extension=\"xml\" ContentType=\"application/xml\"/><Default Extension=\"png\" ContentType=\"image/png\"/><Default Extension=\"jpeg\" ContentType=\"image/jpeg\"/><Default Extension=\"gif\" ContentType=\"image/gif\"/><Default Extension=\"svg\" ContentType=\"image/svg+xml\"/><Default Extension=\"fntdata\" ContentType=\"application/x-fontdata\"/>");
    let mut over = |part: &str, t: &str| write!(ct, "<Override PartName=\"/{part}\" ContentType=\"application/vnd.openxmlformats-{t}\"/>").unwrap();
    over("ppt/presentation.xml", "officedocument.presentationml.presentation.main+xml");
    over("ppt/presProps.xml", "officedocument.presentationml.presProps+xml");
    over("ppt/viewProps.xml", "officedocument.presentationml.viewProps+xml");
    over("ppt/tableStyles.xml", "officedocument.presentationml.tableStyles+xml");
    over("ppt/slideMasters/slideMaster1.xml", "officedocument.presentationml.slideMaster+xml");
    over("ppt/slideLayouts/slideLayout1.xml", "officedocument.presentationml.slideLayout+xml");
    over("ppt/notesMasters/notesMaster1.xml", "officedocument.presentationml.notesMaster+xml");
    over("ppt/theme/theme1.xml", "officedocument.theme+xml");
    over("ppt/theme/theme2.xml", "officedocument.theme+xml");
    for n in 1..=count {
        over(&format!("ppt/slides/slide{n}.xml"), "officedocument.presentationml.slide+xml");
        over(&format!("ppt/notesSlides/notesSlide{n}.xml"), "officedocument.presentationml.notesSlide+xml");
    }
    over("docProps/core.xml", "package.core-properties+xml");
    over("docProps/app.xml", "officedocument.extended-properties+xml");

    let mut files: Vec<(String, Vec<u8>)> = vec![
        ("[Content_Types].xml".into(), format!("{XML}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">{ct}</Types>").into_bytes()),
        (
            "_rels/.rels".into(),
            rels_doc("<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"ppt/presentation.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/package/2006/relationships/metadata/core-properties\" Target=\"docProps/core.xml\"/><Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/extended-properties\" Target=\"docProps/app.xml\"/>").into_bytes(),
        ),
        ("docProps/core.xml".into(), core(deck).into_bytes()),
        ("docProps/app.xml".into(), format!("{XML}<Properties xmlns=\"http://schemas.openxmlformats.org/officeDocument/2006/extended-properties\"><Application>mekuru</Application><Slides>{count}</Slides><Notes>{count}</Notes></Properties>").into_bytes()),
    ];
    let mut prels = String::from("<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"slideMasters/slideMaster1.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/notesMaster\" Target=\"notesMasters/notesMaster1.xml\"/><Relationship Id=\"rId3\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"theme/theme1.xml\"/><Relationship Id=\"rId4\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/presProps\" Target=\"presProps.xml\"/><Relationship Id=\"rId5\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/viewProps\" Target=\"viewProps.xml\"/><Relationship Id=\"rId6\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/tableStyles\" Target=\"tableStyles.xml\"/>");
    prels.push_str(&font_rels);
    let mut ids = String::new();
    for n in 1..=count {
        write!(prels, "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slide\" Target=\"slides/slide{n}.xml\"/>", n + 10).unwrap();
        write!(ids, "<p:sldId id=\"{}\" r:id=\"rId{}\"/>", 255 + n, n + 10).unwrap();
    }
    files.push((
        "ppt/presentation.xml".into(),
        format!("{XML}<p:presentation {NS} saveSubsetFonts=\"1\"{}><p:sldMasterIdLst><p:sldMasterId id=\"2147483648\" r:id=\"rId1\"/></p:sldMasterIdLst><p:notesMasterIdLst><p:notesMasterId r:id=\"rId2\"/></p:notesMasterIdLst><p:sldIdLst>{ids}</p:sldIdLst><p:sldSz cx=\"{cx}\" cy=\"{cy}\"/><p:notesSz cx=\"6858000\" cy=\"9144000\"/>{font_list}</p:presentation>", if font_list.is_empty() { "" } else { " embedTrueTypeFonts=\"1\"" }).into_bytes(),
    ));
    files.push(("ppt/_rels/presentation.xml.rels".into(), rels_doc(&prels).into_bytes()));
    files.push(("ppt/presProps.xml".into(), format!("{XML}<p:presentationPr {NS}/>").into_bytes()));
    files.push(("ppt/viewProps.xml".into(), format!("{XML}<p:viewPr {NS}><p:normalViewPr><p:restoredLeft sz=\"15620\"/><p:restoredTop sz=\"94660\"/></p:normalViewPr><p:gridSpacing cx=\"76200\" cy=\"76200\"/></p:viewPr>").into_bytes()));
    files.push(("ppt/tableStyles.xml".into(), format!("{XML}<a:tblStyleLst xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" def=\"{{5C22544A-7EE6-4342-B048-85BDC9FD1C3A}}\"/>").into_bytes()));
    files.push(("ppt/slideMasters/slideMaster1.xml".into(), MASTER.replace("{NS}", NS).into_bytes()));
    files.push((
        "ppt/slideMasters/_rels/slideMaster1.xml.rels".into(),
        rels_doc("<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideLayout\" Target=\"../slideLayouts/slideLayout1.xml\"/><Relationship Id=\"rId2\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"../theme/theme1.xml\"/>").into_bytes(),
    ));
    files.push(("ppt/slideLayouts/slideLayout1.xml".into(), format!("{XML}<p:sldLayout {NS} type=\"blank\" preserve=\"1\"><p:cSld name=\"Blank\">{EMPTY_TREE}</p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:sldLayout>").into_bytes()));
    files.push(("ppt/slideLayouts/_rels/slideLayout1.xml.rels".into(), rels_doc("<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/slideMaster\" Target=\"../slideMasters/slideMaster1.xml\"/>").into_bytes()));
    files.push(("ppt/notesMasters/notesMaster1.xml".into(), NOTES_MASTER.replace("{NS}", NS).into_bytes()));
    files.push(("ppt/notesMasters/_rels/notesMaster1.xml.rels".into(), rels_doc("<Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/theme\" Target=\"../theme/theme2.xml\"/>").into_bytes()));
    files.push(("ppt/theme/theme1.xml".into(), theme.clone().into_bytes()));
    files.push(("ppt/theme/theme2.xml".into(), theme.into_bytes()));
    files.extend(parts);
    files.extend(font_parts);
    for (name, bytes) in media.files {
        files.push((format!("ppt/media/{name}"), bytes));
    }

    if let Some((note, hint)) = font_note {
        let d = diags.note(None, note);
        if let Some(h) = hint {
            d.hint(h);
        }
    }
    if clicks > 0 {
        diags.note(None, format!("pptx: {clicks} build step(s) became click animations"));
    }
    if morphs > 0 {
        diags.note(None, format!("pptx: {morphs} slide(s) morph elements that share an id"));
    }
    if !media.failed.is_empty() {
        diags.warn(None, format!("pptx: {} picture(s) could not be converted and were left out: {}", media.failed.len(), media.failed.join("; ")));
    }
    zip(&files).map_err(|e| format!("pptx: {e}"))
}

fn rels_doc(body: &str) -> String {
    format!("{XML}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{body}</Relationships>")
}

fn core(deck: &LDeck) -> String {
    let m = &deck.meta;
    let mut s = format!("{XML}<cp:coreProperties xmlns:cp=\"http://schemas.openxmlformats.org/package/2006/metadata/core-properties\" xmlns:dc=\"http://purl.org/dc/elements/1.1/\" xmlns:dcterms=\"http://purl.org/dc/terms/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\">");
    if !deck.title.is_empty() {
        write!(s, "<dc:title>{}</dc:title>", esc(&deck.title)).unwrap();
    }
    if !m.author.is_empty() {
        write!(s, "<dc:creator>{}</dc:creator>", esc(&m.author)).unwrap();
    }
    if !m.description.is_empty() {
        write!(s, "<dc:description>{}</dc:description>", esc(&m.description)).unwrap();
    }
    if !m.event.is_empty() {
        write!(s, "<cp:keywords>{}</cp:keywords>", esc(&m.event)).unwrap();
    }
    if let Some(d) = m.date {
        write!(s, "<dcterms:created xsi:type=\"dcterms:W3CDTF\">{}T00:00:00Z</dcterms:created>", d.iso()).unwrap();
    }
    s.push_str("<dc:language>ja-JP</dc:language></cp:coreProperties>");
    s
}

fn notes_slide(notes: &str) -> String {
    let mut paras = String::new();
    for line in notes.trim().lines() {
        if line.is_empty() {
            paras.push_str("<a:p><a:endParaRPr lang=\"ja-JP\"/></a:p>");
        } else {
            write!(paras, "<a:p><a:r><a:rPr lang=\"ja-JP\"/><a:t>{}</a:t></a:r></a:p>", esc(line)).unwrap();
        }
    }
    if paras.is_empty() {
        paras.push_str("<a:p><a:endParaRPr lang=\"ja-JP\"/></a:p>");
    }
    format!(
        "{XML}<p:notes {NS}><p:cSld><p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr/><p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image\"/><p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"sldImg\"/></p:nvPr></p:nvSpPr><p:spPr/></p:sp><p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" idx=\"1\"/></p:nvPr></p:nvSpPr><p:spPr/><p:txBody><a:bodyPr/><a:lstStyle/>{paras}</p:txBody></p:sp></p:spTree></p:cSld><p:clrMapOvr><a:masterClrMapping/></p:clrMapOvr></p:notes>"
    )
}

fn shares_key(a: &LNode, b: &LNode) -> bool {
    let mut ka = Vec::new();
    a.walk(&mut |n, _| ka.extend(n.key.clone()));
    let mut found = false;
    b.walk(&mut |n, _| found |= n.key.as_ref().is_some_and(|k| ka.contains(k)));
    found
}

/// Opacity of `a` and `b` together, at every step either changes.
fn compose(a: &Timeline, b: &Timeline) -> Timeline {
    let steps: BTreeSet<u32> = a.0.iter().chain(&b.0).map(|x| x.0).chain([0]).collect();
    let mut out: Vec<(u32, f32)> = Vec::new();
    for s in steps {
        let v = a.at(s) * b.at(s);
        if out.last().is_none_or(|l| (l.1 - v).abs() > 1e-4) {
            out.push((s, v));
        }
    }
    Timeline(out)
}

fn animated(t: &Timeline) -> bool {
    t.0.iter().any(|&(_, v)| (v - 1.0).abs() > 1e-4)
}

fn subtree_animated(n: &LNode) -> bool {
    n.children.iter().any(|c| animated(&c.op) || subtree_animated(c))
}

/// One change of one shape's visibility, on a click (`step` > 0) or as the
/// slide begins (0).
struct Effect {
    step: u32,
    spid: u32,
    /// One paragraph of the shape's text, from 0.
    para: Option<u32>,
    kind: Kind,
}

enum Kind {
    Appear(f32),
    Hide,
    Opacity(f32),
}

fn effects_for(spid: u32, t: &Timeline, out: &mut Vec<Effect>) {
    effects_on(spid, None, t, out)
}

fn effects_on(spid: u32, para: Option<u32>, t: &Timeline, out: &mut Vec<Effect>) {
    let start = t.at(0);
    if start > 0.0 && start < 0.999 {
        out.push(Effect { step: 0, spid, para, kind: Kind::Opacity(start) });
    }
    let mut prev = start;
    for &(s, v) in &t.0 {
        if s == 0 || (v - prev).abs() < 1e-4 {
            continue;
        }
        let kind = if prev <= 0.001 {
            Kind::Appear(v)
        } else if v <= 0.001 {
            Kind::Hide
        } else {
            Kind::Opacity(v)
        };
        out.push(Effect { step: s, spid, para, kind });
        prev = v;
    }
}

/// The slide's animation: one click for each step, everything of that step
/// together. A shape hidden at the start has an entrance effect, which is
/// what keeps it hidden until its click.
fn timing(effects: &[Effect]) -> String {
    if effects.is_empty() {
        return String::new();
    }
    let mut id = 2;
    let mut next = || {
        id += 1;
        id
    };
    let steps: BTreeSet<u32> = effects.iter().map(|e| e.step).collect();
    let mut groups = String::new();
    for step in steps {
        let auto = step == 0;
        let outer = next();
        let inner = next();
        let mut body = String::new();
        for (i, e) in effects.iter().filter(|e| e.step == step).enumerate() {
            let node = match (auto, i) {
                (true, _) => "withEffect",
                (false, 0) => "clickEffect",
                _ => "withEffect",
            };
            let tgt = match e.para {
                Some(k) => format!("<p:spTgt spid=\"{}\"><p:txEl><p:pRg st=\"{k}\" end=\"{k}\"/></p:txEl></p:spTgt>", e.spid),
                None => format!("<p:spTgt spid=\"{}\"/>", e.spid),
            };
            let (preset, class, sets) = match e.kind {
                Kind::Appear(v) => {
                    let mut s = set(next(), &tgt, "style.visibility", "visible", "1");
                    if v < 0.999 {
                        s.push_str(&set(next(), &tgt, "style.opacity", &format!("{v:.2}"), "indefinite"));
                    }
                    (1, "entr", s)
                }
                Kind::Hide => (1, "exit", set(next(), &tgt, "style.visibility", "hidden", "1")),
                Kind::Opacity(v) => (9, "emph", set(next(), &tgt, "style.opacity", &format!("{v:.2}"), "indefinite")),
            };
            let eid = next();
            write!(
                body,
                "<p:par><p:cTn id=\"{eid}\" presetID=\"{preset}\" presetClass=\"{class}\" presetSubtype=\"0\" fill=\"hold\" grpId=\"0\" nodeType=\"{node}\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>{sets}</p:childTnLst></p:cTn></p:par>"
            )
            .unwrap();
        }
        let start = if auto { "<p:cond delay=\"indefinite\"/><p:cond evt=\"onBegin\" delay=\"0\"><p:tn val=\"2\"/></p:cond>" } else { "<p:cond delay=\"indefinite\"/>" };
        write!(
            groups,
            "<p:par><p:cTn id=\"{outer}\" fill=\"hold\"><p:stCondLst>{start}</p:stCondLst><p:childTnLst><p:par><p:cTn id=\"{inner}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst><p:childTnLst>{body}</p:childTnLst></p:cTn></p:par></p:childTnLst></p:cTn></p:par>"
        )
        .unwrap();
    }
    format!(
        "<p:timing><p:tnLst><p:par><p:cTn id=\"1\" dur=\"indefinite\" restart=\"never\" nodeType=\"tmRoot\"><p:childTnLst><p:seq concurrent=\"1\" nextAc=\"seek\"><p:cTn id=\"2\" dur=\"indefinite\" nodeType=\"mainSeq\"><p:childTnLst>{groups}</p:childTnLst></p:cTn><p:prevCondLst><p:cond evt=\"onPrev\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:prevCondLst><p:nextCondLst><p:cond evt=\"onNext\" delay=\"0\"><p:tgtEl><p:sldTgt/></p:tgtEl></p:cond></p:nextCondLst></p:seq></p:childTnLst></p:cTn></p:par></p:tnLst>{}</p:timing>",
        builds(effects)
    )
}

/// Text built a paragraph at a time is declared as such.
fn builds(effects: &[Effect]) -> String {
    let paras: BTreeSet<u32> = effects.iter().filter(|e| e.para.is_some()).map(|e| e.spid).collect();
    if paras.is_empty() {
        return String::new();
    }
    let list: String = paras.iter().map(|id| format!("<p:bldP spid=\"{id}\" grpId=\"0\" build=\"p\"/>")).collect();
    format!("<p:bldLst>{list}</p:bldLst>")
}

fn set(id: u32, tgt: &str, attr: &str, val: &str, dur: &str) -> String {
    format!(
        "<p:set><p:cBhvr><p:cTn id=\"{id}\" dur=\"{dur}\" fill=\"hold\"><p:stCondLst><p:cond delay=\"0\"/></p:stCondLst></p:cTn><p:tgtEl>{tgt}</p:tgtEl><p:attrNameLst><p:attrName>{attr}</p:attrName></p:attrNameLst></p:cBhvr><p:to><p:strVal val=\"{val}\"/></p:to></p:set>"
    )
}

/// Pictures, each stored once however often it is used.
#[derive(Default)]
struct Media {
    files: Vec<(String, Vec<u8>)>,
    /// Content hash → the stored names (the picture, and its SVG if any).
    seen: HashMap<u64, (String, Option<String>)>,
    failed: Vec<String>,
}

impl Media {
    fn add(&mut self, img: &ImageData, r: Rect) -> Option<(String, Option<String>)> {
        let key = fnv1a(&img.bytes) ^ (r.w.to_bits() as u64) << 7 ^ (r.h.to_bits() as u64) << 31;
        if let Some(v) = self.seen.get(&key) {
            return Some(v.clone());
        }
        let n = self.files.len() + 1;
        let stored = match img.format {
            ImageFormat::Png => Some((format!("image{n}.png"), img.bytes.to_vec(), None)),
            ImageFormat::Jpeg => Some((format!("image{n}.jpeg"), img.bytes.to_vec(), None)),
            ImageFormat::Gif => Some((format!("image{n}.gif"), img.bytes.to_vec(), None)),
            ImageFormat::Webp => match webp_to_png(&img.bytes) {
                Ok(png) => Some((format!("image{n}.png"), png, None)),
                Err(e) => {
                    self.failed.push(format!("webp: {e}"));
                    None
                }
            },
            ImageFormat::Svg => {
                let tree = img.svg.as_ref()?;
                match svg_to_png(tree, r) {
                    Ok(png) => Some((format!("image{n}.png"), png, Some(tree.to_string(&usvg::WriteOptions::default()).into_bytes()))),
                    Err(e) => {
                        self.failed.push(format!("svg: {e}"));
                        None
                    }
                }
            }
        }?;
        let (name, bytes, svg) = stored;
        self.files.push((name.clone(), bytes));
        let svg_name = svg.map(|b| {
            let s = format!("image{n}.svg");
            self.files.push((s.clone(), b));
            s
        });
        self.seen.insert(key, (name.clone(), svg_name.clone()));
        Some((name, svg_name))
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

/// A tree as PNG pixels, `w` × `h` of them: the tree scaled to that size.
/// Shared with the command's PNG output, which rasterises its SVG frames.
pub fn tree_png(tree: &usvg::Tree, w: u32, h: u32) -> Result<Vec<u8>, String> {
    let mut pix = resvg::tiny_skia::Pixmap::new(w, h).ok_or("empty picture")?;
    let ts = tree.size();
    let t = resvg::tiny_skia::Transform::from_scale(w as f32 / ts.width(), h as f32 / ts.height());
    resvg::render(tree, t, &mut pix.as_mut());
    pix.encode_png().map_err(|e| e.to_string())
}

/// The picture for readers without SVG, at twice the size it is drawn.
fn svg_to_png(tree: &usvg::Tree, r: Rect) -> Result<Vec<u8>, String> {
    let scale = (2.0f32).min(4096.0 / r.w.max(r.h).max(1.0));
    let (w, h) = (((r.w * scale).round() as u32).max(1), ((r.h * scale).round() as u32).max(1));
    tree_png(tree, w, h)
}

fn webp_to_png(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut d = image_webp::WebPDecoder::new(std::io::Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let (w, h) = d.dimensions();
    let alpha = d.has_alpha();
    let mut buf = vec![0; d.output_buffer_size().ok_or("too large")?];
    d.read_image(&mut buf).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(if alpha { png::ColorType::Rgba } else { png::ColorType::Rgb });
    enc.set_depth(png::BitDepth::Eight);
    let mut wr = enc.write_header().map_err(|e| e.to_string())?;
    wr.write_image_data(&buf).map_err(|e| e.to_string())?;
    wr.finish().map_err(|e| e.to_string())?;
    Ok(out)
}

/// The extent of what has been drawn, to size the groups around it.
#[derive(Clone, Copy)]
struct Bounds(f32, f32, f32, f32);

impl Bounds {
    const NONE: Bounds = Bounds(f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    fn add(&mut self, r: Rect) {
        self.0 = self.0.min(r.x);
        self.1 = self.1.min(r.y);
        self.2 = self.2.max(r.right());
        self.3 = self.3.max(r.bottom());
    }
    fn join(&mut self, b: Bounds) {
        if !b.empty() {
            self.add(b.rect());
        }
    }
    fn empty(&self) -> bool {
        self.0 > self.2
    }
    fn rect(&self) -> Rect {
        Rect::new(self.0, self.1, self.2 - self.0, self.3 - self.1)
    }
}

fn xfrm(r: Rect) -> String {
    format!("<a:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm>", emu(r.x), emu(r.y), emu(r.w).max(1), emu(r.h).max(1))
}

fn solid(c: Color) -> String {
    format!("<a:solidFill><a:srgbClr val=\"{}\"/></a:solidFill>", hex(c))
}

fn line(stroke: Option<(Color, f32)>) -> String {
    match stroke {
        Some((c, w)) => format!("<a:ln w=\"{}\">{}</a:ln>", emu(w), solid(c)),
        None => "<a:ln><a:noFill/></a:ln>".into(),
    }
}

struct SlideWriter<'a> {
    fonts: &'a Fonts,
    next_id: u32,
    /// The slide's pictures: relationship id, file under media/.
    rels: Vec<(String, String)>,
    /// The slide's links: relationship id, where it leads.
    links: Vec<(String, String)>,
    media: &'a mut Media,
    effects: Vec<Effect>,
    used_fonts: &'a mut BTreeMap<usize, BTreeSet<char>>,
}

impl SlideWriter<'_> {
    fn id(&mut self) -> u32 {
        let i = self.next_id;
        self.next_id += 1;
        i
    }

    fn rel(&mut self, target: &str) -> String {
        if let Some((id, _)) = self.rels.iter().find(|(_, t)| t == target) {
            return id.clone();
        }
        let id = format!("rId{}", self.rels.len() + self.links.len() + 3);
        self.rels.push((id.clone(), target.to_string()));
        id
    }

    /// `<a:hlinkClick>` to `url`, in the colour of the text it is on, as
    /// mekuru draws links, not the theme's link colour.
    fn hlink(&mut self, url: &str) -> String {
        let id = match self.links.iter().find(|(_, u)| u == url) {
            Some((id, _)) => id.clone(),
            None => {
                let id = format!("rId{}", self.rels.len() + self.links.len() + 3);
                self.links.push((id.clone(), url.to_string()));
                id
            }
        };
        format!("<a:hlinkClick r:id=\"{id}\"><a:extLst><a:ext uri=\"{{A12FA001-AC4F-418D-AE19-62706E023703}}\"><ahyp:hlinkClr xmlns:ahyp=\"http://schemas.microsoft.com/office/drawing/2018/hyperlinkcolor\" val=\"tx\"/></a:ext></a:extLst></a:hlinkClick>")
    }

    fn slide(&mut self, root: &LNode) -> String {
        let mut out = String::new();
        let mut b = Bounds::NONE;
        self.node(root, &Timeline::constant(), &mut out, &mut b, None);
        out
    }

    /// Draw `n`, which shows with opacity `inherited` × its own. A node whose
    /// opacity changes, or that has an id, becomes a group, so one effect
    /// (or one Morph name) covers all of it; PowerPoint cannot animate inside
    /// a group, so a node with animated parts lends its timeline to them
    /// instead.
    fn node(&mut self, n: &LNode, inherited: &Timeline, out: &mut String, bounds: &mut Bounds, alt: Option<&str>) {
        let eff = compose(inherited, &n.op);
        let figure_alt;
        let alt = if matches!(n.role, Role::Figure | Role::Diagram | Role::Formula) {
            figure_alt = alt_text(n);
            Some(figure_alt.as_str())
        } else {
            alt
        };
        let whole = !subtree_animated(n);
        if eff.0.iter().all(|&(_, v)| v <= 0.001) {
            return;
        }
        if self.native(n, &eff, out, bounds, alt) {
            return;
        }
        let group = (whole && (animated(&eff) || n.key.is_some())) || (!whole && animated(&eff) && !n.prims.is_empty());
        if !group {
            self.prims(n, out, bounds, alt);
            for c in &n.children {
                self.node(c, &eff, out, bounds, alt);
            }
            return;
        }
        let gid = self.id();
        let mut inner = String::new();
        let mut b = Bounds::NONE;
        self.prims(n, &mut inner, &mut b, alt);
        if whole {
            let constant = Timeline::constant();
            for c in &n.children {
                self.node(c, &constant, &mut inner, &mut b, alt);
            }
        }
        if !b.empty() {
            let name = match (&n.key, whole) {
                (Some(k), true) => format!("!!{k}"),
                _ => format!("{} {gid}", n.role.name()),
            };
            let descr = alt.filter(|a| !a.is_empty()).map(|a| format!(" descr=\"{}\"", esc(a))).unwrap_or_default();
            let r = b.rect();
            let (off, ext) = (format!("<a:off x=\"{}\" y=\"{}\"/>", emu(r.x), emu(r.y)), format!("<a:ext cx=\"{}\" cy=\"{}\"/>", emu(r.w).max(1), emu(r.h).max(1)));
            write!(
                out,
                "<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{gid}\" name=\"{}\"{descr}/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm>{off}{ext}<a:chOff x=\"{}\" y=\"{}\"/><a:chExt cx=\"{}\" cy=\"{}\"/></a:xfrm></p:grpSpPr>{inner}</p:grpSp>",
                esc(&name),
                emu(r.x),
                emu(r.y),
                emu(r.w).max(1),
                emu(r.h).max(1)
            )
            .unwrap();
            bounds.join(b);
            effects_for(gid, &eff, &mut self.effects);
        }
        if !whole {
            for c in &n.children {
                self.node(c, &eff, out, bounds, alt);
            }
        }
    }

    fn prims(&mut self, n: &LNode, out: &mut String, b: &mut Bounds, alt: Option<&str>) {
        let mut i = 0;
        while i < n.prims.len() {
            match &n.prims[i] {
                Prim::Glyphs(run) if run.math => {
                    // A formula's glyphs in one shape per colour.
                    let mut j = i;
                    let mut runs = Vec::new();
                    while let Some(Prim::Glyphs(r)) = n.prims.get(j) {
                        if !r.math || r.color != run.color {
                            break;
                        }
                        runs.push(r);
                        j += 1;
                    }
                    self.outlines(&runs, out, b, alt);
                    i = j;
                }
                Prim::Glyphs(_) => {
                    // Runs that continue one another on a line share a box.
                    let mut line: Vec<&GlyphRun> = Vec::new();
                    let mut j = i;
                    while let Some(Prim::Glyphs(r)) = n.prims.get(j) {
                        if r.math {
                            break;
                        }
                        if line.last().is_some_and(|last| (last.y - r.y).abs() > 0.01 || (last.x + run_width(last) - r.x).abs() > 0.5) {
                            self.text(&line, out, b);
                            line.clear();
                        }
                        line.push(r);
                        j += 1;
                    }
                    self.text(&line, out, b);
                    i = j;
                }
                p => {
                    self.prim(p, out, b, alt);
                    i += 1;
                }
            }
        }
    }

    fn text(&mut self, runs: &[&GlyphRun], out: &mut String, b: &mut Bounds) {
        let runs: Vec<&&GlyphRun> = runs.iter().collect();
        if runs.iter().all(|r| r.text.trim().is_empty()) {
            return;
        }
        let first = runs[0];
        let asc = runs.iter().map(|r| self.fonts.list[r.font].ascent * r.size).fold(0.0, f32::max);
        let desc = runs.iter().map(|r| self.fonts.list[r.font].descent * r.size).fold(0.0, f32::max);
        let w: f32 = runs.iter().map(|r| run_width(r)).sum();
        let r = Rect::new(first.x, first.y - asc, w.max(1.0), asc + desc);
        let id = self.id();
        let mut body = String::new();
        for run in &runs {
            let fe = &self.fonts.list[run.font];
            self.used_fonts.entry(run.font).or_default().extend(run.text.chars().filter(|c| !c.is_control()));
            let bold = if fe.face.weight().to_number() >= 600 { " b=\"1\"" } else { "" };
            let face = esc(&fe.name);
            write!(
                body,
                "<a:r><a:rPr lang=\"ja-JP\" altLang=\"en-US\" sz=\"{}\"{bold} dirty=\"0\">{}<a:latin typeface=\"{face}\"/><a:ea typeface=\"{face}\"/><a:cs typeface=\"{face}\"/></a:rPr><a:t>{}</a:t></a:r>",
                sz(run.size),
                solid(run.color),
                esc(&run.text)
            )
            .unwrap();
        }
        let text: String = runs.iter().map(|r| r.text.as_str()).collect();
        let name: String = text.trim().chars().take(30).collect();
        write!(
            out,
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/></p:spPr><p:txBody><a:bodyPr wrap=\"none\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" rtlCol=\"0\" anchor=\"t\"><a:noAutofit/></a:bodyPr><a:lstStyle/><a:p><a:pPr><a:lnSpc><a:spcPct val=\"100000\"/></a:lnSpc></a:pPr>{body}</a:p></p:txBody></p:sp>",
            esc(&name),
            xfrm(r)
        )
        .unwrap();
        b.add(r);
    }

    /// Glyphs as filled outlines, exactly where the layout put them.
    fn outlines(&mut self, runs: &[&GlyphRun], out: &mut String, b: &mut Bounds, alt: Option<&str>) {
        let mut segs: Vec<Seg> = Vec::new();
        let mut ext = Bounds::NONE;
        for run in runs {
            let fe = &self.fonts.list[run.font];
            let k = run.size / fe.upem;
            for g in &run.glyphs {
                let (ox, oy) = (run.x + g.pen + g.dx, run.y - g.dy);
                let mut p = Outline { segs: Vec::new(), ox, oy, k };
                if fe.face.outline_glyph(rustybuzz::ttf_parser::GlyphId(g.id), &mut p).is_some() {
                    for s in &p.segs {
                        for (x, y) in s.points() {
                            ext.add(Rect::new(x, y, 0.0, 0.0));
                        }
                    }
                    segs.extend(p.segs);
                }
            }
        }
        if segs.is_empty() || ext.empty() {
            return;
        }
        let r = ext.rect();
        let (w, h) = (emu(r.w).max(1), emu(r.h).max(1));
        let pt = |x: f32, y: f32| format!("<a:pt x=\"{}\" y=\"{}\"/>", emu(x - r.x), emu(y - r.y));
        let mut path = String::new();
        for s in &segs {
            match *s {
                Seg::Move(x, y) => write!(path, "<a:moveTo>{}</a:moveTo>", pt(x, y)),
                Seg::Line(x, y) => write!(path, "<a:lnTo>{}</a:lnTo>", pt(x, y)),
                Seg::Quad(x1, y1, x, y) => write!(path, "<a:quadBezTo>{}{}</a:quadBezTo>", pt(x1, y1), pt(x, y)),
                Seg::Cubic(x1, y1, x2, y2, x, y) => write!(path, "<a:cubicBezTo>{}{}{}</a:cubicBezTo>", pt(x1, y1), pt(x2, y2), pt(x, y)),
                Seg::Close => write!(path, "<a:close/>"),
            }
            .unwrap();
        }
        let id = self.id();
        let text: String = runs.iter().map(|r| r.text.as_str()).collect();
        let descr = alt.unwrap_or(&text);
        write!(
            out,
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"formula {id}\" descr=\"{}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{}<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l=\"0\" t=\"0\" r=\"r\" b=\"b\"/><a:pathLst><a:path w=\"{w}\" h=\"{h}\">{path}</a:path></a:pathLst></a:custGeom>{}<a:ln><a:noFill/></a:ln></p:spPr></p:sp>",
            esc(descr),
            xfrm(r),
            solid(runs[0].color)
        )
        .unwrap();
        b.add(r);
    }

    #[allow(clippy::too_many_arguments)]
    fn shape(&mut self, name: &str, r: Rect, geom: &str, fill: Option<Color>, stroke: Option<(Color, f32)>, out: &mut String, b: &mut Bounds) {
        let id = self.id();
        let fill = fill.map(solid).unwrap_or_else(|| "<a:noFill/>".into());
        write!(out, "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{name} {id}\"/><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{}{geom}{fill}{}</p:spPr></p:sp>", xfrm(r), line(stroke)).unwrap();
        let grow = stroke.map_or(0.0, |s| s.1 / 2.0);
        b.add(Rect::new(r.x - grow, r.y - grow, r.w + 2.0 * grow, r.h + 2.0 * grow));
    }

    fn prim(&mut self, p: &Prim, out: &mut String, b: &mut Bounds, alt: Option<&str>) {
        match p {
            Prim::Rect { r, fill, stroke, radius } => {
                if r.w <= 0.0 || r.h <= 0.0 {
                    return;
                }
                let rad = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
                let geom = if rad > 0.01 {
                    format!("<a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val {}\"/></a:avLst></a:prstGeom>", ((rad / r.w.min(r.h)) * 100000.0).round().min(50000.0) as i64)
                } else {
                    "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>".into()
                };
                self.shape("rect", *r, &geom, *fill, *stroke, out, b);
            }
            Prim::Ellipse { r, fill, stroke } => self.shape("ellipse", *r, "<a:prstGeom prst=\"ellipse\"><a:avLst/></a:prstGeom>", *fill, *stroke, out, b),
            Prim::Line { a, b: e, color, width } => {
                let r = Rect::new(a.0.min(e.0), a.1.min(e.1), (a.0 - e.0).abs(), (a.1 - e.1).abs());
                let flip = format!("{}{}", if e.0 < a.0 { " flipH=\"1\"" } else { "" }, if e.1 < a.1 { " flipV=\"1\"" } else { "" });
                let id = self.id();
                write!(
                    out,
                    "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"line {id}\"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr><a:xfrm{flip}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm><a:prstGeom prst=\"line\"><a:avLst/></a:prstGeom><a:ln w=\"{}\" cap=\"rnd\">{}</a:ln></p:spPr></p:cxnSp>",
                    emu(r.x),
                    emu(r.y),
                    emu(r.w),
                    emu(r.h),
                    emu(*width),
                    solid(*color)
                )
                .unwrap();
                let g = width / 2.0;
                b.add(Rect::new(r.x - g, r.y - g, r.w + 2.0 * g, r.h + 2.0 * g));
            }
            Prim::Poly { pts, fill } => {
                if pts.len() < 3 {
                    return;
                }
                let mut ext = Bounds::NONE;
                for &(x, y) in pts {
                    ext.add(Rect::new(x, y, 0.0, 0.0));
                }
                let r = ext.rect();
                let mut path = String::new();
                for (i, &(x, y)) in pts.iter().enumerate() {
                    let tag = if i == 0 { "moveTo" } else { "lnTo" };
                    write!(path, "<a:{tag}><a:pt x=\"{}\" y=\"{}\"/></a:{tag}>", emu(x - r.x), emu(y - r.y)).unwrap();
                }
                let geom = format!("<a:custGeom><a:avLst/><a:gdLst/><a:ahLst/><a:cxnLst/><a:rect l=\"0\" t=\"0\" r=\"r\" b=\"b\"/><a:pathLst><a:path w=\"{}\" h=\"{}\">{path}<a:close/></a:path></a:pathLst></a:custGeom>", emu(r.w).max(1), emu(r.h).max(1));
                self.shape("shape", r, &geom, Some(*fill), None, out, b);
            }
            Prim::Image { r, img } => {
                let Some((png, svg)) = self.media.add(img, *r) else { return };
                let rid = self.rel(&png);
                let ext = match svg {
                    Some(s) => format!("<a:extLst><a:ext uri=\"{{96DAC541-7B7A-43D3-8B79-37D633B846F1}}\"><asvg:svgBlip xmlns:asvg=\"http://schemas.microsoft.com/office/drawing/2016/SVG/main\" r:embed=\"{}\"/></a:ext></a:extLst>", self.rel(&s)),
                    None => String::new(),
                };
                let id = self.id();
                let descr = alt.filter(|a| !a.is_empty()).map(|a| format!(" descr=\"{}\"", esc(a))).unwrap_or_default();
                write!(
                    out,
                    "<p:pic><p:nvPicPr><p:cNvPr id=\"{id}\" name=\"picture {id}\"{descr}/><p:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></p:cNvPicPr><p:nvPr/></p:nvPicPr><p:blipFill><a:blip r:embed=\"{rid}\">{ext}</a:blip><a:stretch><a:fillRect/></a:stretch></p:blipFill><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr></p:pic>",
                    xfrm(*r)
                )
                .unwrap();
                b.add(*r);
            }
            Prim::Glyphs(_) => unreachable!("glyphs are drawn by runs"),
            Prim::Link { r, url } => {
                // Text drawn as outlines: a clear shape over it that leads there.
                let link = self.hlink(url);
                let id = self.id();
                write!(out, "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"link {id}\">{link}</p:cNvPr><p:cNvSpPr/><p:nvPr/></p:nvSpPr><p:spPr>{}<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/><a:ln><a:noFill/></a:ln></p:spPr></p:sp>", xfrm(*r)).unwrap();
                b.add(*r);
            }
        }
    }
}

fn run_width(r: &GlyphRun) -> f32 {
    r.glyphs.last().map_or(0.0, |g| g.pen + g.adv)
}

fn alt_text(n: &LNode) -> String {
    let mut parts = Vec::new();
    n.walk(&mut |c, _| parts.extend(c.text.clone()));
    parts.join(" / ")
}

enum Seg {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
    Close,
}

impl Seg {
    /// Every point, control points too: the outline stays inside them.
    fn points(&self) -> Vec<(f32, f32)> {
        match *self {
            Seg::Move(x, y) | Seg::Line(x, y) => vec![(x, y)],
            Seg::Quad(a, b, x, y) => vec![(a, b), (x, y)],
            Seg::Cubic(a, b, c, d, x, y) => vec![(a, b), (c, d), (x, y)],
            Seg::Close => Vec::new(),
        }
    }
}

struct Outline {
    segs: Vec<Seg>,
    ox: f32,
    oy: f32,
    k: f32,
}

impl Outline {
    fn p(&self, x: f32, y: f32) -> (f32, f32) {
        (self.ox + x * self.k, self.oy - y * self.k)
    }
}

impl rustybuzz::ttf_parser::OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.p(x, y);
        self.segs.push(Seg::Move(x, y));
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let (x, y) = self.p(x, y);
        self.segs.push(Seg::Line(x, y));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, b) = self.p(x1, y1);
        let (x, y) = self.p(x, y);
        self.segs.push(Seg::Quad(a, b, x, y));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b) = self.p(x1, y1);
        let (c, d) = self.p(x2, y2);
        let (x, y) = self.p(x, y);
        self.segs.push(Seg::Cubic(a, b, c, d, x, y));
    }
    fn close(&mut self) {
        self.segs.push(Seg::Close);
    }
}

const EMPTY_TREE: &str = "<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr></p:spTree>";

const MORPH: &str = "<mc:AlternateContent xmlns:mc=\"http://schemas.openxmlformats.org/markup-compatibility/2006\"><mc:Choice xmlns:p159=\"http://schemas.microsoft.com/office/powerpoint/2015/09/main\" Requires=\"p159\"><p:transition spd=\"slow\"><p159:morph option=\"byObject\"/></p:transition></mc:Choice><mc:Fallback><p:transition spd=\"slow\"><p:fade/></p:transition></mc:Fallback></mc:AlternateContent>";

const MASTER: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:sldMaster {NS}><p:cSld><p:bg><p:bgRef idx=\"1001\"><a:schemeClr val=\"bg1\"/></p:bgRef></p:bg>",
    "<p:spTree><p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr></p:spTree></p:cSld>",
    "<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/>",
    "<p:sldLayoutIdLst><p:sldLayoutId id=\"2147483649\" r:id=\"rId1\"/></p:sldLayoutIdLst>",
    "<p:txStyles><p:titleStyle><a:lvl1pPr><a:defRPr lang=\"ja-JP\"/></a:lvl1pPr></p:titleStyle><p:bodyStyle><a:lvl1pPr><a:defRPr lang=\"ja-JP\"/></a:lvl1pPr></p:bodyStyle><p:otherStyle><a:lvl1pPr><a:defRPr lang=\"ja-JP\"/></a:lvl1pPr></p:otherStyle></p:txStyles></p:sldMaster>"
);

const NOTES_MASTER: &str = concat!(
    "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<p:notesMaster {NS}><p:cSld><p:bg><p:bgRef idx=\"1001\"><a:schemeClr val=\"bg1\"/></p:bgRef></p:bg><p:spTree>",
    "<p:nvGrpSpPr><p:cNvPr id=\"1\" name=\"\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"0\" cy=\"0\"/><a:chOff x=\"0\" y=\"0\"/><a:chExt cx=\"0\" cy=\"0\"/></a:xfrm></p:grpSpPr>",
    "<p:sp><p:nvSpPr><p:cNvPr id=\"2\" name=\"Slide Image\"/><p:cNvSpPr><a:spLocks noGrp=\"1\" noRot=\"1\" noChangeAspect=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"sldImg\" idx=\"2\"/></p:nvPr></p:nvSpPr>",
    "<p:spPr><a:xfrm><a:off x=\"381000\" y=\"685800\"/><a:ext cx=\"6096000\" cy=\"3429000\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/><a:ln w=\"12700\"><a:solidFill><a:prstClr val=\"black\"/></a:solidFill></a:ln></p:spPr></p:sp>",
    "<p:sp><p:nvSpPr><p:cNvPr id=\"3\" name=\"Notes\"/><p:cNvSpPr><a:spLocks noGrp=\"1\"/></p:cNvSpPr><p:nvPr><p:ph type=\"body\" sz=\"quarter\" idx=\"3\"/></p:nvPr></p:nvSpPr>",
    "<p:spPr><a:xfrm><a:off x=\"685800\" y=\"4400550\"/><a:ext cx=\"5486400\" cy=\"3600450\"/></a:xfrm><a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom></p:spPr>",
    "<p:txBody><a:bodyPr vert=\"horz\" lIns=\"91440\" tIns=\"45720\" rIns=\"91440\" bIns=\"45720\" rtlCol=\"0\"/><a:lstStyle/><a:p><a:endParaRPr lang=\"ja-JP\"/></a:p></p:txBody></p:sp></p:spTree></p:cSld>",
    "<p:clrMap bg1=\"lt1\" tx1=\"dk1\" bg2=\"lt2\" tx2=\"dk2\" accent1=\"accent1\" accent2=\"accent2\" accent3=\"accent3\" accent4=\"accent4\" accent5=\"accent5\" accent6=\"accent6\" hlink=\"hlink\" folHlink=\"folHlink\"/>",
    "<p:notesStyle><a:lvl1pPr marL=\"0\" algn=\"l\" rtl=\"0\"><a:defRPr sz=\"1200\" kern=\"1200\"><a:solidFill><a:schemeClr val=\"tx1\"/></a:solidFill><a:latin typeface=\"+mn-lt\"/><a:ea typeface=\"+mn-ea\"/><a:cs typeface=\"+mn-cs\"/></a:defRPr></a:lvl1pPr></p:notesStyle></p:notesMaster>"
);

fn theme(sans: &str) -> String {
    let f = esc(sans);
    let fill = "<a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill>";
    let ln = |w: u32| format!("<a:ln w=\"{w}\" cap=\"flat\" cmpd=\"sng\" algn=\"ctr\"><a:solidFill><a:schemeClr val=\"phClr\"/></a:solidFill><a:prstDash val=\"solid\"/><a:miter lim=\"800000\"/></a:ln>");
    format!(
        "{XML}<a:theme xmlns:a=\"http://schemas.openxmlformats.org/drawingml/2006/main\" name=\"mekuru\"><a:themeElements>\
<a:clrScheme name=\"mekuru\"><a:dk1><a:srgbClr val=\"000000\"/></a:dk1><a:lt1><a:srgbClr val=\"FFFFFF\"/></a:lt1><a:dk2><a:srgbClr val=\"44546A\"/></a:dk2><a:lt2><a:srgbClr val=\"E7E6E6\"/></a:lt2>\
<a:accent1><a:srgbClr val=\"4472C4\"/></a:accent1><a:accent2><a:srgbClr val=\"ED7D31\"/></a:accent2><a:accent3><a:srgbClr val=\"A5A5A5\"/></a:accent3><a:accent4><a:srgbClr val=\"FFC000\"/></a:accent4><a:accent5><a:srgbClr val=\"5B9BD5\"/></a:accent5><a:accent6><a:srgbClr val=\"70AD47\"/></a:accent6>\
<a:hlink><a:srgbClr val=\"0563C1\"/></a:hlink><a:folHlink><a:srgbClr val=\"954F72\"/></a:folHlink></a:clrScheme>\
<a:fontScheme name=\"mekuru\"><a:majorFont><a:latin typeface=\"{f}\"/><a:ea typeface=\"{f}\"/><a:cs typeface=\"\"/></a:majorFont><a:minorFont><a:latin typeface=\"{f}\"/><a:ea typeface=\"{f}\"/><a:cs typeface=\"\"/></a:minorFont></a:fontScheme>\
<a:fmtScheme name=\"mekuru\"><a:fillStyleLst>{fill}{fill}{fill}</a:fillStyleLst><a:lnStyleLst>{}{}{}</a:lnStyleLst>\
<a:effectStyleLst><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle><a:effectStyle><a:effectLst/></a:effectStyle></a:effectStyleLst>\
<a:bgFillStyleLst>{fill}{fill}{fill}</a:bgFillStyleLst></a:fmtScheme></a:themeElements><a:objectDefaults/><a:extraClrSchemeLst/></a:theme>",
        ln(6350),
        ln(12700),
        ln(19050)
    )
}

/// A ZIP archive of `files`, deflated, with fixed dates so the same deck
/// gives the same bytes.
fn zip(files: &[(String, Vec<u8>)]) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, data) in files {
        let crc = crc32fast::hash(data);
        let mut enc = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(data)?;
        let packed = enc.finish()?;
        let (method, body): (u16, &[u8]) = if packed.len() < data.len() { (8, &packed) } else { (0, data) };
        let offset = out.len() as u32;
        let head = |sig: u32, central: bool| {
            let mut h = Vec::new();
            h.extend(sig.to_le_bytes());
            if central {
                h.extend(20u16.to_le_bytes());
            }
            h.extend(20u16.to_le_bytes()); // version needed
            h.extend(0x0800u16.to_le_bytes()); // names in UTF-8
            h.extend(method.to_le_bytes());
            h.extend(0u16.to_le_bytes()); // time
            h.extend(0x21u16.to_le_bytes()); // 1980-01-01
            h.extend(crc.to_le_bytes());
            h.extend((body.len() as u32).to_le_bytes());
            h.extend((data.len() as u32).to_le_bytes());
            h.extend((name.len() as u16).to_le_bytes());
            h.extend(0u16.to_le_bytes()); // extra
            if central {
                h.extend(0u16.to_le_bytes()); // comment
                h.extend(0u16.to_le_bytes()); // disk
                h.extend(0u16.to_le_bytes()); // internal attributes
                h.extend(0u32.to_le_bytes()); // external attributes
                h.extend(offset.to_le_bytes());
            }
            h.extend(name.as_bytes());
            h
        };
        out.extend(head(0x0403_4b50, false));
        out.extend(body);
        central.extend(head(0x0201_4b50, true));
    }
    let start = out.len() as u32;
    out.extend(&central);
    out.extend(0x0605_4b50u32.to_le_bytes());
    out.extend([0u8; 4]);
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((files.len() as u16).to_le_bytes());
    out.extend((central.len() as u32).to_le_bytes());
    out.extend(start.to_le_bytes());
    out.extend(0u16.to_le_bytes());
    Ok(out)
}

// ------------------------------------------------------------ native shapes

/// Room a paragraph's box gets beyond the width mekuru set it in: PowerPoint
/// sets the text again, a little wider at times (it does not tighten
/// Japanese punctuation as mekuru does), and a line it cannot fit would wrap
/// and push the next ones down.
fn slack(w: f32, size: f32) -> f32 {
    (w * 0.12).max(size * 2.0)
}

/// Hundredths of a point, from px.
fn pts(px: f32) -> i64 {
    (px * 75.0).round() as i64
}

fn algn(a: crate::text::TextAlign) -> &'static str {
    match a {
        crate::text::TextAlign::Left => "l",
        crate::text::TextAlign::Center => "ctr",
        crate::text::TextAlign::Right => "r",
    }
}

fn main_size(lp: &LPara) -> f32 {
    lp.lines.iter().flat_map(|l| &l.pieces).map(|p| p.style.size).fold(0.0, f32::max)
}

fn has_math(lp: &LPara) -> bool {
    lp.lines.iter().flat_map(|l| &l.pieces).any(|p| p.math.is_some())
}

/// Where in an exactly spaced line of height `h` PowerPoint puts the
/// baseline, from the line's top.
fn ppt_baseline(h: f32) -> f32 {
    h * 0.8
}

const MC: &str = "http://schemas.openxmlformats.org/markup-compatibility/2006";
const A14: &str = "http://schemas.microsoft.com/office/drawing/2010/main";

impl SlideWriter<'_> {
    /// Draw `n` as a PowerPoint element of its own kind, if it has one and
    /// nothing about it stands in the way: a text box, a list with bullets,
    /// a code block, a table, a box in a diagram, an arrow.
    fn native(&mut self, n: &LNode, eff: &Timeline, out: &mut String, bounds: &mut Bounds, alt: Option<&str>) -> bool {
        let quiet = !subtree_animated(n);
        let done = match n.role {
            Role::List => self.list(n, eff, out, bounds),
            Role::Code if quiet => self.code(n, out, bounds),
            Role::Table if quiet => self.table(n, out, bounds),
            Role::DiagramNode if quiet => self.diagram_node(n, out, bounds),
            Role::Connector if quiet => self.connector(n, out, bounds),
            _ if quiet && n.children.is_empty() && n.para.is_some() => self.text_node(n, out, bounds, alt),
            _ => None,
        };
        let Some(id) = done else { return false };
        if n.role != Role::List {
            effects_for(id, eff, &mut self.effects);
        }
        true
    }

    fn name(&self, n: &LNode, id: u32) -> String {
        match &n.key {
            Some(k) => format!("!!{k}"),
            None => format!("{} {id}", n.role.name()),
        }
    }

    /// The runs of one paragraph: mekuru's lines, with a soft break between
    /// them so PowerPoint keeps them.
    fn runs(&mut self, lp: &LPara) -> String {
        let mut s = String::new();
        for (i, line) in lp.lines.iter().enumerate() {
            if i > 0 {
                let size = line.pieces.first().map_or(16.0, |p| p.style.size);
                write!(s, "<a:br><a:rPr lang=\"ja-JP\" sz=\"{}\"/></a:br>", sz(size)).unwrap();
            }
            for p in &line.pieces {
                match p.math {
                    Some(display) => match crate::out_omml::omml(&p.text, p.style.size, p.style.color, display) {
                        Some(m) => write!(s, "<a14:m>{m}</a14:m>").unwrap(),
                        None => s.push_str(&self.run(&p.text, &p.style)),
                    },
                    None => {
                        let t: String = p.text.chars().filter(|c| !c.is_control() || *c == '\t').collect();
                        s.push_str(&self.run(&t, &p.style));
                    }
                }
            }
        }
        s
    }

    /// Note the characters of `text` set in `font`, each under the font
    /// that has it, as mekuru falls back.
    fn uses(&mut self, font: crate::text::FontId, text: &str) {
        for c in text.chars().filter(|c| !c.is_control()) {
            let chain = crate::text::fallbacks(font);
            let f = chain.iter().copied().find(|&f| self.fonts.get(f).face.glyph_index(c).is_some()).unwrap_or(font);
            self.used_fonts.entry(f as usize).or_default().insert(c);
        }
    }

    fn rpr(&mut self, st: &crate::text::Style) -> String {
        use crate::text::FontId;
        let fe = self.fonts.get(st.font);
        let mut a = format!(" sz=\"{}\"", sz(st.size));
        if fe.face.weight().to_number() >= 600 {
            a.push_str(" b=\"1\"");
        }
        if st.underline {
            a.push_str(" u=\"sng\"");
        }
        if st.strike {
            a.push_str(" strike=\"sngStrike\"");
        }
        if st.rise.abs() > 0.01 {
            write!(a, " baseline=\"{}\"", ((st.rise / st.size) * 100000.0).round() as i64).unwrap();
        }
        let hl = st.bg.map(|c| format!("<a:highlight><a:srgbClr val=\"{}\"/></a:highlight>", hex(c))).unwrap_or_default();
        let face = esc(&fe.name);
        // Japanese in code is set in the text face, as mekuru sets it.
        let ea = match st.font {
            FontId::Mono => esc(&self.fonts.get(FontId::Sans).name),
            FontId::MonoBold => esc(&self.fonts.get(FontId::SansBold).name),
            _ => face.clone(),
        };
        let link = st.link.as_deref().map(|u| self.hlink(u)).unwrap_or_default();
        format!("<a:rPr lang=\"ja-JP\" altLang=\"en-US\"{a} dirty=\"0\">{}{hl}<a:latin typeface=\"{face}\"/><a:ea typeface=\"{ea}\"/><a:cs typeface=\"{face}\"/>{link}</a:rPr>", solid(st.color))
    }

    fn run(&mut self, text: &str, st: &crate::text::Style) -> String {
        if text.is_empty() {
            return String::new();
        }
        self.uses(st.font, text);
        format!("<a:r>{}<a:t>{}</a:t></a:r>", self.rpr(st), esc(text))
    }

    /// `<a:pPr>` for an exactly spaced paragraph: mekuru's line height.
    fn ppr(lp: &LPara, extra: &str, inner: &str) -> String {
        let h = lp.lines.first().map_or(20.0, |l| l.height);
        format!("<a:pPr algn=\"{}\"{extra}><a:lnSpc><a:spcPts val=\"{}\"/></a:lnSpc>{inner}</a:pPr>", algn(lp.align), pts(h))
    }

    /// The end of an empty paragraph keeps its size, and so its height.
    fn end_rpr(&mut self, lp: &LPara) -> String {
        match lp.lines.iter().flat_map(|l| &l.pieces).next() {
            Some(p) => format!("<a:endParaRPr lang=\"ja-JP\" sz=\"{}\"/>", sz(p.style.size)),
            None => String::new(),
        }
    }

    /// How far below the top of its first line PowerPoint draws the first
    /// baseline, against mekuru's: what the box's top inset must make up.
    fn first_shift(&self, lp: &LPara) -> f32 {
        let Some(l) = lp.lines.first() else { return 0.0 };
        (l.baseline - l.top) - ppt_baseline(l.height)
    }

    /// A shape with text: `geom` its outline (with fill and line), the text
    /// box `r` inside insets `ins` (left, top, right, bottom).
    #[allow(clippy::too_many_arguments)]
    fn text_shape(&mut self, id: u32, name: &str, descr: &str, r: Rect, geom: &str, body_pr: &str, paras: &str, math: bool, fallback: Option<String>) -> String {
        let sp = format!(
            "<p:sp><p:nvSpPr><p:cNvPr id=\"{id}\" name=\"{}\"{descr}/><p:cNvSpPr txBox=\"1\"/><p:nvPr/></p:nvSpPr><p:spPr>{}{geom}</p:spPr><p:txBody>{body_pr}<a:lstStyle/>{paras}</p:txBody></p:sp>",
            esc(name),
            xfrm(r)
        );
        match (math, fallback) {
            (true, Some(fb)) => format!("<mc:AlternateContent xmlns:mc=\"{MC}\"><mc:Choice xmlns:a14=\"{A14}\" Requires=\"a14\">{sp}</mc:Choice><mc:Fallback>{fb}</mc:Fallback></mc:AlternateContent>"),
            _ => sp,
        }
    }

    /// What readers without PowerPoint's equations draw instead: the node as
    /// mekuru drew it, under the same id.
    fn fallback(&mut self, n: &LNode, id: u32, name: &str, alt: Option<&str>) -> String {
        let mut inner = String::new();
        let mut b = Bounds::NONE;
        self.prims(n, &mut inner, &mut b, alt);
        let r = if b.empty() { n.rect } else { b.rect() };
        let (x, y, w, h) = (emu(r.x), emu(r.y), emu(r.w).max(1), emu(r.h).max(1));
        format!("<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/><a:chOff x=\"{x}\" y=\"{y}\"/><a:chExt cx=\"{w}\" cy=\"{h}\"/></a:xfrm></p:grpSpPr>{inner}</p:grpSp>", esc(name))
    }

    /// The outline, fill and line of a node's own box (what is drawn before
    /// its text), or none.
    fn box_geom(&self, n: &LNode, upto: usize) -> Option<(String, Rect)> {
        match n.prims.get(..upto)? {
            [] => Some(("<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/>".into(), n.rect)),
            [Prim::Rect { r, fill, stroke, radius }] => Some((format!("{}{}{}", rect_geom(*r, *radius), fill.map(solid).unwrap_or_else(|| "<a:noFill/>".into()), line(*stroke)), *r)),
            [Prim::Ellipse { r, fill, stroke }] => Some((format!("<a:prstGeom prst=\"ellipse\"><a:avLst/></a:prstGeom>{}{}", fill.map(solid).unwrap_or_else(|| "<a:noFill/>".into()), line(*stroke)), *r)),
            _ => None,
        }
    }

    fn text_node(&mut self, n: &LNode, out: &mut String, b: &mut Bounds, alt: Option<&str>) -> Option<u32> {
        let lp = n.para.as_ref()?.clone();
        if lp.lines.iter().all(|l| l.pieces.iter().all(|p| p.text.trim().is_empty())) {
            return None;
        }
        let (geom, r0) = self.box_geom(n, lp.prims)?;
        let size = main_size(&lp);
        let left = lp.lines.iter().map(|l| l.x).fold(f32::MAX, f32::min);
        let right = lp.lines.iter().map(|l| l.x + l.width).fold(f32::MIN, f32::max);
        // Insets from the lines' own place in the box, so a box with padding
        // keeps it; room to spare on the side the text grows towards.
        let room = slack(r0.w, size);
        let (mut l_in, mut r_in) = (0.0, 0.0);
        let mut r = r0;
        let has_fill = lp.prims > 0;
        match lp.align {
            crate::text::TextAlign::Left => {
                l_in = (left - r0.x).max(0.0);
                if has_fill { r_in = l_in } else { r.w += room }
            }
            crate::text::TextAlign::Right => {
                r_in = (r0.right() - right).max(0.0);
                if has_fill { l_in = r_in } else { r.x -= room; r.w += room }
            }
            crate::text::TextAlign::Center => {
                if !has_fill {
                    r.x -= room / 2.0;
                    r.w += room;
                }
            }
        }
        let t_in = (lp.lines[0].top - r0.y + self.first_shift(&lp)).max(0.0);
        let wrap = if lp.wrap { "square" } else { "none" };
        let body_pr = format!("<a:bodyPr wrap=\"{wrap}\" lIns=\"{}\" tIns=\"{}\" rIns=\"{}\" bIns=\"0\" rtlCol=\"0\" anchor=\"t\"><a:noAutofit/></a:bodyPr>", emu(l_in), emu(t_in), emu(r_in));
        let math = has_math(&lp);
        let runs = self.runs(&lp);
        let end = self.end_rpr(&lp);
        let paras = format!("<a:p>{}{runs}{end}</a:p>", Self::ppr(&lp, "", ""));
        let id = self.id();
        let name = self.name(n, id);
        let descr = alt.filter(|a| !a.is_empty() && n.role == Role::Formula).map(|a| format!(" descr=\"{}\"", esc(a))).unwrap_or_default();
        let fb = math.then(|| self.fallback(n, id, &name, alt));
        out.push_str(&self.text_shape(id, &name, &descr, r, &geom, &body_pr, &paras, math, fb));
        b.add(r0);
        Some(id)
    }

    /// A list as one text box, an item a paragraph with its bullet; an item
    /// with a step is built on its click.
    fn list(&mut self, n: &LNode, eff: &Timeline, out: &mut String, b: &mut Bounds) -> Option<u32> {
        let mut items = Vec::new();
        if !collect_items(n, 0, eff, &mut items) || items.is_empty() {
            return None;
        }
        let r0 = n.rect;
        let size = items.iter().map(|it| main_size(it.para)).fold(0.0, f32::max);
        let first = items[0].para;
        let t_in = (first.lines[0].top - r0.y + self.first_shift(first)).max(0.0);
        let mut r = r0;
        r.w += slack(r0.w, size);
        let mut paras = String::new();
        let mut prev_bottom = first.lines[0].top;
        let mut math = false;
        for it in &items {
            let lp = it.para;
            let body_x = lp.lines.iter().map(|l| l.x).fold(f32::MAX, f32::min);
            let mk = it.marker.lines.first()?;
            let mp = mk.pieces.first()?;
            let top = lp.lines[0].top;
            let before = (top - prev_bottom).max(0.0);
            prev_bottom = lp.lines.last().map_or(top, |l| l.top + l.height);
            self.uses(mp.style.font, mp.text.trim());
            let fe = self.fonts.get(mp.style.font);
            let mark = mp.text.trim();
            let num = mark.strip_suffix(['.', ')']).and_then(|d| d.parse::<u32>().ok());
            let bullet = match num {
                Some(k) => format!("<a:buAutoNum type=\"{}\" startAt=\"{k}\"/>", if mark.ends_with(')') { "arabicParenR" } else { "arabicPeriod" }),
                None => format!("<a:buFont typeface=\"{}\"/><a:buChar char=\"{}\"/>", esc(&fe.name), esc(mark)),
            };
            let inner = format!(
                "<a:spcBef><a:spcPts val=\"{}\"/></a:spcBef><a:buClr><a:srgbClr val=\"{}\"/></a:buClr><a:buSzPct val=\"{}\"/>{bullet}",
                pts(before),
                hex(mp.style.color),
                ((mp.style.size / main_size(lp).max(1.0)) * 100000.0).round() as i64
            );
            let extra = format!(" marL=\"{}\" indent=\"{}\" lvl=\"{}\"", emu(body_x - r0.x), emu(mk.x - body_x), it.depth.min(8));
            math |= has_math(lp);
            let runs = self.runs(lp);
            let end = self.end_rpr(lp);
            write!(paras, "<a:p>{}{runs}{end}</a:p>", Self::ppr(lp, &extra, &inner)).unwrap();
        }
        let body_pr = format!("<a:bodyPr wrap=\"square\" lIns=\"0\" tIns=\"{}\" rIns=\"0\" bIns=\"0\" rtlCol=\"0\" anchor=\"t\"><a:noAutofit/></a:bodyPr>", emu(t_in));
        let id = self.id();
        let name = self.name(n, id);
        let fb = math.then(|| self.fallback_tree(n, id, &name));
        out.push_str(&self.text_shape(id, &name, "", r, "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom><a:noFill/>", &body_pr, &paras, math, fb));
        b.add(r0);
        for (k, it) in items.iter().enumerate() {
            effects_on(id, Some(k as u32), &it.tl, &mut self.effects);
        }
        Some(id)
    }

    /// A fallback for a whole subtree (a list with formulas in it).
    fn fallback_tree(&mut self, n: &LNode, id: u32, name: &str) -> String {
        let mut inner = String::new();
        let mut b = Bounds::NONE;
        fn all(w: &mut SlideWriter, n: &LNode, out: &mut String, b: &mut Bounds) {
            w.prims(n, out, b, None);
            for c in &n.children {
                all(w, c, out, b);
            }
        }
        all(self, n, &mut inner, &mut b);
        let r = if b.empty() { n.rect } else { b.rect() };
        let (x, y, w, h) = (emu(r.x), emu(r.y), emu(r.w).max(1), emu(r.h).max(1));
        format!("<p:grpSp><p:nvGrpSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvGrpSpPr/><p:nvPr/></p:nvGrpSpPr><p:grpSpPr><a:xfrm><a:off x=\"{x}\" y=\"{y}\"/><a:ext cx=\"{w}\" cy=\"{h}\"/><a:chOff x=\"{x}\" y=\"{y}\"/><a:chExt cx=\"{w}\" cy=\"{h}\"/></a:xfrm></p:grpSpPr>{inner}</p:grpSp>", esc(name))
    }

    /// A code block: its box, a paragraph a line.
    fn code(&mut self, n: &LNode, out: &mut String, b: &mut Bounds) -> Option<u32> {
        let paras: Vec<&LPara> = n.children.iter().map(|c| (c.role == Role::CodeLine && c.children.is_empty()).then_some(c.para.as_deref()).flatten()).collect::<Option<_>>()?;
        let first = paras.first()?;
        let (geom, r) = self.box_geom(n, n.prims.len())?;
        let l_in = first.lines.first().map_or(0.0, |l| l.x - r.x).max(0.0);
        let t_in = (n.children[0].rect.y - r.y + first.lines.first().map_or(0.0, |l| l.top - n.children[0].rect.y) + self.first_shift(first)).max(0.0);
        let mut body = String::new();
        for (c, lp) in n.children.iter().zip(&paras) {
            let runs = self.runs(lp);
            let end = self.end_rpr(lp);
            let h = c.rect.h;
            write!(body, "<a:p><a:pPr algn=\"l\"><a:lnSpc><a:spcPts val=\"{}\"/></a:lnSpc></a:pPr>{runs}{end}</a:p>", pts(h)).unwrap();
        }
        let body_pr = format!("<a:bodyPr wrap=\"none\" lIns=\"{}\" tIns=\"{}\" rIns=\"{}\" bIns=\"0\" rtlCol=\"0\" anchor=\"t\"><a:noAutofit/></a:bodyPr>", emu(l_in), emu(t_in), emu(l_in));
        let id = self.id();
        let name = self.name(n, id);
        out.push_str(&self.text_shape(id, &name, "", r, &geom, &body_pr, &body, false, None));
        b.add(r);
        Some(id)
    }

    /// A table as a PowerPoint table: its columns, rows, rules and fills.
    fn table(&mut self, n: &LNode, out: &mut String, b: &mut Bounds) -> Option<u32> {
        let rows: Vec<&LNode> = n.children.iter().collect();
        let first = rows.first()?;
        let cols: Vec<f32> = first.children.iter().map(|c| c.rect.w).collect();
        if cols.is_empty() || rows.iter().any(|r| r.children.len() != cols.len() || r.children.iter().any(|c| c.para.as_ref().is_none_or(|p| has_math(p)))) {
            return None;
        }
        // Room for PowerPoint's wider setting, from what is free beside the
        // table and never past its area.
        let size = rows.iter().flat_map(|r| &r.children).filter_map(|c| c.para.as_deref()).map(main_size).fold(0.0, f32::max);
        let used: f32 = cols.iter().sum();
        let free = (n.rect.right() - (first.rect.x + used)).max(0.0);
        let want: Vec<f32> = cols.iter().map(|w| w * 0.06 + size * 0.6).collect();
        let k = (free / want.iter().sum::<f32>().max(1.0)).min(1.0);
        let cols: Vec<f32> = cols.iter().zip(&want).map(|(w, e)| w + e * k).collect();
        let mut grid = String::new();
        for w in &cols {
            write!(grid, "<a:gridCol w=\"{}\"/>", emu(*w)).unwrap();
        }
        let mut trs = String::new();
        let mut total = Bounds::NONE;
        for (i, row) in rows.iter().enumerate() {
            // The row's fill and its rule below; the rule above is the row before's.
            let fill = row.prims.iter().find_map(|p| if let Prim::Rect { fill: Some(c), .. } = p { Some(*c) } else { None });
            let rule = |row: &LNode| row.prims.iter().find_map(|p| if let Prim::Line { color, width, .. } = p { Some((*color, *width)) } else { None });
            let below = rule(row);
            let above = if i > 0 { rule(rows[i - 1]) } else { None };
            let ln = |tag: &str, s: Option<(Color, f32)>| match s {
                Some((c, w)) => format!("<a:{tag} w=\"{}\">{}</a:{tag}>", emu(w), solid(c)),
                None => format!("<a:{tag} w=\"0\"><a:noFill/></a:{tag}>"),
            };
            write!(trs, "<a:tr h=\"{}\">", emu(row.rect.h)).unwrap();
            for c in &row.children {
                let lp = c.para.as_ref()?.clone();
                let first = lp.lines.first()?;
                // The cell's padding on the side its text starts from; the
                // other side is room for PowerPoint's wider setting.
                let (mar_l, mar_r) = match lp.align {
                    crate::text::TextAlign::Right => (0.0, (c.rect.right() - first.x - first.width).max(0.0)),
                    crate::text::TextAlign::Left => ((lp.lines.iter().map(|l| l.x).fold(f32::MAX, f32::min) - c.rect.x).max(0.0), 0.0),
                    crate::text::TextAlign::Center => (0.0, 0.0),
                };
                let t_in = (first.top - c.rect.y + self.first_shift(&lp)).max(0.0);
                let runs = self.runs(&lp);
                let end = self.end_rpr(&lp);
                write!(
                    trs,
                    "<a:tc><a:txBody><a:bodyPr/><a:lstStyle/><a:p>{}{runs}{end}</a:p></a:txBody><a:tcPr marL=\"{}\" marR=\"{}\" marT=\"{}\" marB=\"0\">{}{}{}{}{}</a:tcPr></a:tc>",
                    Self::ppr(&lp, "", ""),
                    emu(mar_l),
                    emu(mar_r),
                    emu(t_in),
                    ln("lnL", None),
                    ln("lnR", None),
                    ln("lnT", above),
                    ln("lnB", below),
                    fill.map(solid).unwrap_or_else(|| "<a:noFill/>".into())
                )
                .unwrap();
            }
            trs.push_str("</a:tr>");
            total.add(Rect::new(row.rect.x, row.rect.y, cols.iter().sum(), row.rect.h));
        }
        let r = total.rect();
        let id = self.id();
        let name = self.name(n, id);
        write!(
            out,
            "<p:graphicFrame><p:nvGraphicFramePr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvGraphicFramePr><a:graphicFrameLocks noGrp=\"1\"/></p:cNvGraphicFramePr><p:nvPr/></p:nvGraphicFramePr><p:xfrm><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></p:xfrm><a:graphic><a:graphicData uri=\"http://schemas.openxmlformats.org/drawingml/2006/table\"><a:tbl><a:tblPr/><a:tblGrid>{grid}</a:tblGrid>{trs}</a:tbl></a:graphicData></a:graphic></p:graphicFrame>",
            esc(&name),
            emu(r.x),
            emu(r.y),
            emu(r.w),
            emu(r.h)
        )
        .unwrap();
        b.add(r);
        Some(id)
    }

    /// A box of a diagram, its label inside it.
    fn diagram_node(&mut self, n: &LNode, out: &mut String, b: &mut Bounds) -> Option<u32> {
        let (geom, r) = self.box_geom(n, n.prims.len())?;
        if n.prims.is_empty() {
            return None;
        }
        let label = match n.children.as_slice() {
            [] => None,
            [l] if l.children.is_empty() && l.para.as_ref().is_some_and(|p| p.prims == 0 && !has_math(p)) => l.para.clone(),
            _ => return None,
        };
        let paras = match &label {
            Some(lp) => {
                let runs = self.runs(lp);
                let end = self.end_rpr(lp);
                format!("<a:p>{}{runs}{end}</a:p>", Self::ppr(lp, "", ""))
            }
            None => "<a:p><a:endParaRPr lang=\"ja-JP\"/></a:p>".into(),
        };
        let body_pr = "<a:bodyPr wrap=\"square\" lIns=\"0\" tIns=\"0\" rIns=\"0\" bIns=\"0\" rtlCol=\"0\" anchor=\"ctr\"><a:noAutofit/></a:bodyPr>";
        let id = self.id();
        let name = self.name(n, id);
        let sp = self.text_shape(id, &name, "", r, &geom, body_pr, &paras, false, None).replace("<p:cNvSpPr txBox=\"1\"/>", "<p:cNvSpPr/>");
        out.push_str(&sp);
        b.add(r);
        Some(id)
    }

    /// An arrow: one line, its heads PowerPoint's own.
    fn connector(&mut self, n: &LNode, out: &mut String, b: &mut Bounds) -> Option<u32> {
        let mut line = None;
        let mut heads = Vec::new();
        for p in &n.prims {
            match p {
                Prim::Line { a, b, color, width } if line.is_none() => line = Some((*a, *b, *color, *width)),
                Prim::Poly { pts, .. } if !pts.is_empty() => heads.push(pts.clone()),
                _ => return None,
            }
        }
        let (mut a, mut e, color, width) = line?;
        if heads.len() > 2 || !n.children.is_empty() {
            return None;
        }
        let d2 = |p: (f32, f32), q: (f32, f32)| (p.0 - q.0).powi(2) + (p.1 - q.1).powi(2);
        let (mut head, mut tail) = (false, false);
        for h in &heads {
            // The head's tip: its point farthest from the line's other end.
            let near_end = h.iter().map(|&p| d2(p, e)).fold(f32::MAX, f32::min) < h.iter().map(|&p| d2(p, a)).fold(f32::MAX, f32::min);
            let other = if near_end { a } else { e };
            let tip = h.iter().copied().max_by(|p, q| d2(*p, other).total_cmp(&d2(*q, other)))?;
            if near_end {
                e = tip;
                tail = true;
            } else {
                a = tip;
                head = true;
            }
        }
        let r = Rect::new(a.0.min(e.0), a.1.min(e.1), (a.0 - e.0).abs(), (a.1 - e.1).abs());
        let flip = format!("{}{}", if e.0 < a.0 { " flipH=\"1\"" } else { "" }, if e.1 < a.1 { " flipV=\"1\"" } else { "" });
        let end = |tag: &str, on: bool| if on { format!("<a:{tag} type=\"triangle\" w=\"med\" len=\"med\"/>") } else { String::new() };
        let id = self.id();
        let name = self.name(n, id);
        write!(
            out,
            "<p:cxnSp><p:nvCxnSpPr><p:cNvPr id=\"{id}\" name=\"{}\"/><p:cNvCxnSpPr/><p:nvPr/></p:nvCxnSpPr><p:spPr><a:xfrm{flip}><a:off x=\"{}\" y=\"{}\"/><a:ext cx=\"{}\" cy=\"{}\"/></a:xfrm><a:prstGeom prst=\"line\"><a:avLst/></a:prstGeom><a:ln w=\"{}\" cap=\"rnd\">{}{}{}</a:ln></p:spPr></p:cxnSp>",
            esc(&name),
            emu(r.x),
            emu(r.y),
            emu(r.w),
            emu(r.h),
            emu(width),
            solid(color),
            end("headEnd", head),
            end("tailEnd", tail)
        )
        .unwrap();
        b.add(r);
        Some(id)
    }
}

fn rect_geom(r: Rect, radius: f32) -> String {
    let rad = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
    if rad > 0.01 {
        format!("<a:prstGeom prst=\"roundRect\"><a:avLst><a:gd name=\"adj\" fmla=\"val {}\"/></a:avLst></a:prstGeom>", ((rad / r.w.min(r.h)) * 100000.0).round().min(50000.0) as i64)
    } else {
        "<a:prstGeom prst=\"rect\"><a:avLst/></a:prstGeom>".into()
    }
}

/// One item of a list: its bullet, its text, how deep, when it shows.
struct Item<'a> {
    marker: &'a LPara,
    para: &'a LPara,
    depth: usize,
    tl: Timeline,
}

/// The items of `list` and of the lists inside them, in order; false when
/// an item holds more than a paragraph and lists (a code block, a picture),
/// which a paragraph cannot.
fn collect_items<'a>(list: &'a LNode, depth: usize, inherited: &Timeline, out: &mut Vec<Item<'a>>) -> bool {
    let tl = compose(inherited, &list.op);
    if !list.prims.is_empty() {
        return false;
    }
    for item in &list.children {
        if item.role != Role::ListItem || !item.prims.is_empty() {
            return false;
        }
        let [marker, body] = item.children.as_slice() else { return false };
        let item_tl = compose(&compose(&tl, &item.op), &marker.op);
        let Some(mp) = marker.para.as_deref().filter(|p| p.prims == 0 && marker.prims.iter().all(|x| matches!(x, Prim::Glyphs(_)))) else { return false };
        let mark = mp.lines.first().and_then(|l| l.pieces.first()).map(|p| p.text.trim().to_string()).unwrap_or_default();
        let numbered = mark.strip_suffix(['.', ')']).is_some_and(|d| d.parse::<u32>().is_ok());
        if !numbered && mark.chars().count() != 1 {
            return false;
        }
        let body_tl = compose(&item_tl, &body.op);
        let (text, rest): (&LNode, &[LNode]) = match body.children.split_first() {
            _ if body.para.is_some() => (body, &[]),
            Some((t, rest)) if body.prims.is_empty() => (t, rest),
            _ => return false,
        };
        let Some(tp) = text.para.as_deref().filter(|p| p.prims == 0 && text.children.is_empty() && !p.lines.is_empty()) else { return false };
        let tl = if std::ptr::eq(text, body) { body_tl.clone() } else { compose(&body_tl, &text.op) };
        out.push(Item { marker: mp, para: tp, depth, tl });
        for sub in rest {
            if sub.role != Role::List || !collect_items(sub, depth + 1, &body_tl, out) {
                return false;
            }
        }
    }
    true
}

/// The fonts the text uses, cut down to its characters and embedded: the
/// parts, `<p:embeddedFontLst>`, their relationships from the presentation,
/// and what to tell about it.
#[allow(clippy::type_complexity)]
fn embed_fonts(fonts: &Fonts, used: &BTreeMap<usize, BTreeSet<char>>) -> (Vec<(String, Vec<u8>)>, String, String, Option<(String, Option<String>)>) {
    // One font file per face, however many roles share it.
    let mut faces: Vec<(String, bool, &crate::text::FontEntry, BTreeSet<char>)> = Vec::new();
    for (&i, chars) in used {
        let fe = &fonts.list[i];
        let bold = fe.face.weight().to_number() >= 600;
        match faces.iter_mut().find(|f| std::ptr::eq(f.2.data, fe.data) && f.2.index == fe.index) {
            Some(f) => f.3.extend(chars),
            None => faces.push((fe.name.clone(), bold, fe, chars.clone())),
        }
    }
    let mut parts = Vec::new();
    let mut rels = String::new();
    // Family → (regular, bold) relationship ids.
    let mut families: Vec<(String, Option<String>, Option<String>)> = Vec::new();
    let mut refused = Vec::new();
    let mut bytes = 0;
    for (k, (family, bold, fe, chars)) in faces.iter().enumerate() {
        let chars: Vec<char> = chars.iter().copied().collect();
        let Some(eot) = crate::ttf::subset(fe.data, fe.index, &chars, family).and_then(|t| crate::ttf::eot(&t, family, *bold)) else {
            refused.push(family.clone());
            continue;
        };
        let rid = format!("rIdF{}", k + 1);
        write!(rels, "<Relationship Id=\"{rid}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/font\" Target=\"fonts/font{}.fntdata\"/>", k + 1).unwrap();
        bytes += eot.len();
        parts.push((format!("ppt/fonts/font{}.fntdata", k + 1), eot));
        let i = match families.iter().position(|f| f.0 == *family) {
            Some(i) => i,
            None => {
                families.push((family.clone(), None, None));
                families.len() - 1
            }
        };
        let slot = if *bold { &mut families[i].2 } else { &mut families[i].1 };
        slot.get_or_insert(rid);
    }
    let mut list = String::new();
    for (family, regular, bold) in &families {
        write!(list, "<p:embeddedFont><p:font typeface=\"{}\"/>", esc(family)).unwrap();
        if let Some(r) = regular {
            write!(list, "<p:regular r:id=\"{r}\"/>").unwrap();
        }
        if let Some(b) = bold {
            write!(list, "<p:bold r:id=\"{b}\"/>").unwrap();
        }
        list.push_str("</p:embeddedFont>");
    }
    if !list.is_empty() {
        list = format!("<p:embeddedFontLst>{list}</p:embeddedFontLst>");
    }
    let names: Vec<&str> = families.iter().map(|f| f.0.as_str()).collect();
    let note = match (names.is_empty(), refused.is_empty()) {
        (true, true) => None,
        (_, true) => Some((format!("pptx: embedded {} ({} KB), only the characters the deck uses", names.join(", "), bytes.div_ceil(1024)), None)),
        _ => Some((
            format!("pptx: {} may not be embedded; PowerPoint uses it where it is installed", refused.join(", ")),
            Some("install the same font on the machine that shows the deck".to_string()),
        )),
    };
    (parts, list, rels, note)
}

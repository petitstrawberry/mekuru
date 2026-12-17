//! The standard theme: slide layouts and block components.
//!
//! Everything here goes through the same table that a user-supplied component
//! would: a name, the attributes it accepts, and a function from Semantic IR to
//! a view tree. There is no private path for built-ins.

use crate::base::{Color, Edges, Size};
use crate::sem::*;
use crate::source::{hint_for, Diags, Span};
use crate::text::{FontId, MathRun, Para, Run, Style, TextAlign};
use crate::view::*;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

#[derive(Clone)]
pub struct Tokens {
    pub canvas: Size,
    pub bg: Color,
    pub fg: Color,
    pub muted: Color,
    pub accent: Color,
    pub code_bg: Color,
    /// Behind code in a line of text; unset, `code_bg` with some of `rule`.
    pub inline_code_bg: Option<Color>,
    pub rule: Color,
    pub mark: Color,
    pub body: f32,
    pub h1: f32,
    pub h2: f32,
    pub h3: f32,
    pub code: f32,
    pub small: f32,
    pub pad: Edges,
    pub gap: f32,
    pub line_height: f32,
    pub paginate: bool,
    pub title: String,
    /// About the deck, for the PDF's and HTML's metadata.
    pub meta: crate::lir::Meta,
    /// Font files, resolved against the deck or the theme file that named them.
    pub font_regular: Option<PathBuf>,
    pub font_bold: Option<PathBuf>,
    pub font: Vec<String>,
    pub font_mono: Vec<String>,
    pub font_math: Vec<String>,
    pub font_serif: Vec<String>,
    /// Face of headings and titles.
    pub heading_font: FontId,
    /// A short accent bar above the title on the title slide.
    pub title_bar: bool,
    /// Section slides take the accent as their background.
    pub section_fill: bool,
    /// Marker of first-level bullet items, and whether it takes the accent.
    pub bullet: String,
    pub bullet_accent: bool,
    /// Light text on a dark background (code colours, callouts).
    pub dark: bool,
    /// A hairline under `#` and `##` headings.
    pub heading_rule: bool,
    /// Callouts get a tinted background (otherwise only the edge bar).
    pub callout_fill: bool,
    /// Code colours.
    pub code_colors: crate::highlight::CodeColors,
    /// Callout colours: note, tip, warn.
    /// note, tip, warn, danger.
    pub callout: [Color; 4],
    /// The end of a source line inside a paragraph breaks the line there.
    pub breaks: bool,
    /// Marker of nested bullet items.
    pub sub_bullet: String,
    /// Corner radius of code blocks.
    pub code_radius: f32,
    /// A slide's leading `#` or `##` heading becomes a band in the accent colour across its top.
    pub header_band: bool,
    /// Page numbers in bold, in the text colour.
    pub num_bold: bool,
    /// The title slide sets its paragraphs flush right, under a heading in the accent colour.
    pub title_right: bool,
}

impl Tokens {
    /// Text drawn on the accent colour: white or the text colour, whichever reads better.
    pub fn on_accent(&self) -> Color {
        let dark_text = if self.dark { self.bg } else { self.fg };
        if Color::WHITE.contrast(self.accent) >= dark_text.contrast(self.accent) { Color::WHITE } else { dark_text }
    }
}

pub const THEMES: &[&str] = &["default", "plain", "paper", "dark", "github", "lab"];

impl Default for Tokens {
    fn default() -> Tokens {
        Tokens {
            canvas: Size { w: 1280.0, h: 720.0 },
            bg: Color::hex("#ffffff").unwrap(),
            fg: Color::hex("#1c1e21").unwrap(),
            muted: Color::hex("#686d76").unwrap(),
            accent: Color::hex("#c8102e").unwrap(),
            code_bg: Color::hex("#f5f4f0").unwrap(),
            inline_code_bg: None,
            rule: Color::hex("#e3e1dc").unwrap(),
            mark: Color::hex("#ffe58a").unwrap(),
            body: 30.0,
            h1: 52.0,
            h2: 44.0,
            h3: 34.0,
            code: 23.0,
            small: 18.0,
            pad: Edges { top: 60.0, right: 80.0, bottom: 64.0, left: 80.0 },
            gap: 26.0,
            line_height: 1.45,
            paginate: true,
            title: String::new(),
            meta: Default::default(),
            breaks: true,
            font_regular: None,
            font_bold: None,
            font: Vec::new(),
            font_mono: Vec::new(),
            font_math: Vec::new(),
            font_serif: Vec::new(),
            heading_font: FontId::SansBold,
            title_bar: true,
            section_fill: true,
            bullet: "●".into(),
            bullet_accent: true,
            dark: false,
            heading_rule: false,
            callout_fill: true,
            code_colors: crate::highlight::Palette::Light.colors(),
            callout: [Color::hex("#2f6fde").unwrap(), Color::hex("#1f8a4c").unwrap(), Color::hex("#b86e00").unwrap(), Color::hex("#c8372d").unwrap()],
            sub_bullet: "–".into(),
            code_radius: 12.0,
            header_band: false,
            num_bold: false,
            title_right: false,
        }
    }
}

pub(crate) const CONFIG_KEYS: &[&str] = &["mekuru", "theme", "title", "author", "date", "description", "event", "draft", "breaks", "aspect", "accent", "bg", "fg", "font-size", "paginate", "font", "font-mono", "font-math", "font-serif", "font-regular", "font-bold"];

/// One deck setting: from the deck's front matter (with its place in the
/// source), or from the `mekuru.toml` it shares with other decks.
struct Setting<'a> {
    key: &'a str,
    value: &'a str,
    span: Option<Span>,
    from: Option<&'a std::path::Path>,
}

impl Setting<'_> {
    fn error<'d>(&self, diags: &'d mut Diags, msg: String) -> &'d mut crate::source::Diag {
        match self.from {
            Some(f) => diags.error(None, format!("{}: {msg}", f.display())),
            None => diags.error(self.span, msg),
        }
    }
}

/// The deck's tokens, and the files they were read from (theme files).
/// Settings in `mekuru.toml` apply unless the deck's front matter sets the same key.
pub fn tokens_from_config(deck: &Deck, base_dir: &std::path::Path, project: &crate::project::Project, diags: &mut Diags) -> (Tokens, Vec<PathBuf>) {
    let mut t = Tokens::default();
    let mut files = Vec::new();
    let mut settings: Vec<Setting> = project
        .deck
        .iter()
        .filter(|(k, _)| !deck.config.iter().any(|e| e.key == *k))
        .map(|(k, v)| Setting { key: k, value: v, span: None, from: project.file.as_deref() })
        .collect();
    settings.extend(deck.config.iter().map(|e| Setting { key: &e.key, value: &e.value, span: Some(e.span), from: None }));
    if let Some(f) = &project.file {
        diags.note(None, format!("settings: {}", f.display()));
    }
    // The theme sets defaults that the other keys then override, wherever they stand.
    for e in settings.iter().filter(|e| e.key == "theme") {
        match crate::theme_file::load(e.value, base_dir, &project.theme_dirs, &mut t, &mut files) {
            Ok(chain) => {
                diags.note(None, format!("theme: {}", chain.join(", based on ")));
            }
            Err(err) => {
                let d = e.error(diags, err.message);
                if let Some(h) = err.hint {
                    d.hint(h);
                }
            }
        }
    }
    for e in &settings {
        let bad = |diags: &mut Diags, expect: &str| {
            e.error(diags, format!("`{}` expects {expect}, got `{}`", e.key, e.value));
        };
        match e.key {
            "mekuru" => {
                if e.value != MEKURU_SYNTAX {
                    match e.value.parse::<u32>() {
                        Ok(v) if v > 1 => {
                            e.error(diags, format!("this deck is written for mekuru syntax {v}; this mekuru reads syntax {MEKURU_SYNTAX}")).hint("update mekuru");
                        }
                        _ => bad(diags, "the syntax version, `1`"),
                    }
                }
            }
            "theme" => {}
            "title" => t.title = e.value.to_string(),
            "author" => t.meta.author = e.value.to_string(),
            "description" => t.meta.description = e.value.to_string(),
            "event" => t.meta.event = e.value.to_string(),
            "date" => match crate::lir::Date::parse(e.value) {
                Some(d) => t.meta.date = Some(d),
                None => bad(diags, "a date like `2026-12-05`"),
            },
            "aspect" => match e.value {
                "16:9" => t.canvas = Size { w: 1280.0, h: 720.0 },
                "4:3" => t.canvas = Size { w: 960.0, h: 720.0 },
                _ => bad(diags, "`16:9` or `4:3`"),
            },
            "accent" | "bg" | "fg" => match Color::hex(e.value) {
                Some(c) => match e.key {
                    "accent" => t.accent = c,
                    "bg" => t.bg = c,
                    _ => t.fg = c,
                },
                None => bad(diags, "a colour like `#c8102e`"),
            },
            "font-size" => match e.value.parse::<f32>() {
                Ok(v) if v > 4.0 => {
                    let k = v / t.body;
                    for s in [&mut t.body, &mut t.h1, &mut t.h2, &mut t.h3, &mut t.code, &mut t.small] {
                        *s *= k;
                    }
                }
                _ => bad(diags, "a size in px"),
            },
            "breaks" => match e.value {
                "true" => t.breaks = true,
                "false" => t.breaks = false,
                _ => bad(diags, "`true` or `false`"),
            },
            "draft" => match e.value {
                "true" => t.meta.draft = true,
                "false" => t.meta.draft = false,
                _ => bad(diags, "`true` or `false`"),
            },
            "paginate" => match e.value {
                "true" => t.paginate = true,
                "false" => t.paginate = false,
                _ => bad(diags, "`true` or `false`"),
            },
            "font-regular" => t.font_regular = Some(base_dir.join(e.value)),
            "font-bold" => t.font_bold = Some(base_dir.join(e.value)),
            "font" | "font-mono" | "font-math" | "font-serif" => {
                let list: Vec<String> = e.value.split(',').map(|f| f.trim().trim_matches('"').to_string()).filter(|f| !f.is_empty()).collect();
                if list.is_empty() {
                    bad(diags, "font family names, e.g. `Noto Sans CJK JP, Hiragino Sans`");
                } else if e.key == "font" {
                    t.font = list;
                } else if e.key == "font-math" {
                    t.font_math = list;
                } else if e.key == "font-serif" {
                    t.font_serif = list;
                } else {
                    t.font_mono = list;
                }
            }
            k => {
                e.error(diags, format!("unknown deck setting `{k}`")).hint(hint_for(k, CONFIG_KEYS));
            }
        }
    }
    if !deck.config.iter().any(|e| e.key == "mekuru") {
        diags
            .warn(None, "the deck does not declare that it is written for mekuru")
            .hint(format!("add `mekuru: {MEKURU_SYNTAX}` to the front matter, the `---` block at the top of the file"));
    }
    (t, files)
}

/// The version of the deck language this build reads; decks declare it as `mekuru: 1`.
pub const MEKURU_SYNTAX: &str = "1";

// ---------------------------------------------------------------------------

struct LayoutDef {
    name: &'static str,
    accepts: &'static str,
    build: fn(&mut Builder, &Slide) -> Node,
}

const LAYOUTS: &[LayoutDef] = &[
    LayoutDef { name: "default", accepts: "anything; blocks are stacked top to bottom", build: |b, s| b.layout_default(s) },
    LayoutDef { name: "title", accepts: "a heading followed by paragraphs", build: |b, s| b.layout_title(s) },
    LayoutDef { name: "section", accepts: "a heading and at most one paragraph", build: |b, s| b.layout_section(s) },
    LayoutDef { name: "two-col", accepts: "an optional heading, then `::: left` and `::: right`", build: |b, s| b.layout_two_col(s) },
    LayoutDef { name: "center", accepts: "anything; blocks are centred", build: |b, s| b.layout_center(s) },
];

struct Component {
    name: &'static str,
    flags: &'static [&'static str],
    keys: &'static [&'static str],
    build: fn(&mut Builder, &Block, &[Block]) -> Node,
}

const COMPONENTS: &[Component] = &[
    Component { name: "columns", flags: &[], keys: &["gap"], build: |b, x, c| b.c_columns(x, c) },
    Component { name: "callout", flags: &[], keys: &["kind", "title"], build: |b, x, c| b.c_callout(x, c) },
    Component { name: "canvas", flags: &[], keys: &["h"], build: |b, x, c| b.c_canvas(x, c) },
    Component { name: "fit", flags: &[], keys: &[], build: |b, x, c| b.c_fit(x, c) },
    Component { name: "stack", flags: &["center"], keys: &["gap"], build: |b, x, c| b.c_stack(x, c) },
];

/// How close to the slide's bottom edge content may come, in px.
const EDGE: f32 = 24.0;

pub(crate) const COMMON_FLAGS: &[&str] = &["step"];
pub(crate) const COMMON_KEYS: &[&str] = &["step"];

/// The flags and keys an element takes besides the common ones: checked when
/// a deck is built, and offered when one is typed.
pub(crate) type Accepts = (&'static [&'static str], &'static [&'static str]);
pub(crate) const SLIDE_ATTRS: Accepts = (&["nonum"], &["bg", "ratio"]);
pub(crate) const HEADING_ATTRS: Accepts = (&[], &["align"]);
pub(crate) const PARAGRAPH_ATTRS: Accepts = (&["muted", "small"], &["align", "size"]);
pub(crate) const CODE_ATTRS: Accepts = (&[], &["hl", "size"]);
pub(crate) const IMAGE_ATTRS: Accepts = (&["caption", "left", "right", "border"], &["width", "height"]);
pub(crate) const FORMULA_ATTRS: Accepts = (&[], &["align", "size"]);
pub(crate) const TABLE_ATTRS: Accepts = (&["wide"], &["size"]);
pub(crate) const SPAN_ATTRS: Accepts = (&["mark", "accent", "muted", "bold"], &["color"]);
pub(crate) const COL_ATTRS: Accepts = (&[], &["w"]);
pub(crate) const BOX_ATTRS: Accepts = (&["accent", "muted", "ghost", "round"], &["x", "y", "w", "h", "origin", "size"]);
pub(crate) const TEXT_ATTRS: Accepts = (&["muted", "accent"], &["x", "y", "origin", "size", "w"]);
pub(crate) const LINE_ATTRS: Accepts = (&["accent", "muted"], &["from", "to", "width"]);
/// What a `canvas` holds, on `::` lines.
pub(crate) const CANVAS_ITEMS: &[(&str, Accepts)] = &[("box", BOX_ATTRS), ("text", TEXT_ATTRS), ("arrow", LINE_ATTRS), ("line", LINE_ATTRS)];
pub(crate) const CALLOUT_KINDS: &[&str] = &["note", "tip", "warn", "danger"];

/// The layouts by name, with what each accepts.
pub(crate) fn layouts() -> impl Iterator<Item = (&'static str, &'static str)> {
    LAYOUTS.iter().map(|l| (l.name, l.accepts))
}

/// The blocks that are part of something else: a column, a side of `two-col`, the notes.
pub(crate) const PARTS: &[&str] = &["col", "left", "right", "notes"];

/// The built-in components by name, with the flags and keys each takes.
pub(crate) fn components() -> impl Iterator<Item = (&'static str, Accepts)> {
    COMPONENTS.iter().map(|c| (c.name, (c.flags, c.keys)))
}

pub struct Builder<'a> {
    pub t: Tokens,
    pub diags: &'a mut Diags,
    pub base_dir: PathBuf,
    fontdb: Arc<usvg::fontdb::Database>,
    images: std::collections::HashMap<String, Option<Arc<ImageData>>>,
    fg: Color,
    scale: f32,
    collect_ids: bool,
    ids: HashSet<String>,
    slide_no: usize,
    /// The slide's background is the accent (filled section slides).
    on_accent: bool,
    /// Leading blocks of the slide already drawn outside its layout (the header band).
    skip: usize,
    /// Components written in WASM, and where to find them.
    pub plugins: crate::plugin::Plugins,
    /// Data files plugins were given (for `mekuru watch`).
    plugin_files: Vec<PathBuf>,
    /// The width each plugin's component was given, by its place in the
    /// source, learned from laying the slide out once with placeholders.
    /// `None` while that first pass is being built.
    pub plugin_widths: Option<HashMap<(usize, usize), f32>>,
    /// Placeholders the last build of a slide left for plugins.
    pub plugin_holes: usize,
    /// The width of the plugin whose blocks are being built (for a plugin
    /// inside it, which had no placeholder of its own).
    outer_width: Option<f32>,
    /// To measure text for plugins that ask.
    pub fonts: Option<&'a crate::text::Fonts>,
}

/// The key of the placeholder for the plugin component at `span`.
pub fn plugin_hole_key(span: Span) -> String {
    format!("\u{1}plugin:{}:{}", span.start, span.end)
}

/// The place in the source of a placeholder key.
pub fn plugin_hole_span(key: &str) -> Option<(usize, usize)> {
    let (a, b) = key.strip_prefix("\u{1}plugin:")?.split_once(':')?;
    Some((a.parse().ok()?, b.parse().ok()?))
}

pub struct BuiltSlide {
    pub root: Node,
    pub bg: Color,
    pub layout: String,
    pub title: Option<String>,
}

impl<'a> Builder<'a> {
    pub fn new(t: Tokens, diags: &'a mut Diags, base_dir: PathBuf, fontdb: Arc<usvg::fontdb::Database>) -> Builder<'a> {
        let fg = t.fg;
        Builder { t, diags, base_dir, fontdb, images: Default::default(), fg, scale: 1.0, collect_ids: true, ids: HashSet::new(), slide_no: 0, on_accent: false, skip: 0, plugins: crate::plugin::Plugins::new(Vec::new(), Vec::new()), plugin_files: Vec::new(), plugin_widths: None, plugin_holes: 0, outer_width: None, fonts: None }
    }

    pub fn build_slide(&mut self, s: &Slide, number: usize) -> BuiltSlide {
        self.ids.clear();
        self.plugin_holes = 0;
        self.slide_no = number;
        self.fg = self.t.fg;
        self.scale = 1.0;
        self.on_accent = false;
        self.skip = 0;
        let sp = s.attrs.span.unwrap_or(s.span);
        check_attrs(self.diags, &s.attrs, sp, "a slide", SLIDE_ATTRS.0, SLIDE_ATTRS.1);
        let name = s.layout.as_ref().map_or("default", |(n, _)| n.as_str());
        let def = match LAYOUTS.iter().find(|l| l.name == name) {
            Some(d) => d,
            None => {
                let names: Vec<&str> = LAYOUTS.iter().map(|l| l.name).collect();
                let span = s.layout.as_ref().map(|l| l.1);
                self.diags.error(span, format!("there is no slide layout `{name}`")).hint(hint_for(name, &names));
                &LAYOUTS[0]
            }
        };
        let mut bg = self.t.bg;
        if def.name == "section" && self.t.section_fill {
            bg = self.t.accent;
            self.fg = self.t.on_accent();
            self.on_accent = true;
        }
        if let Some(v) = s.attrs.get("bg") {
            match Color::hex(v) {
                Some(c) => bg = c,
                None => {
                    self.diags.error(sp, format!("`bg` expects a colour like `#203040`, got `{v}`"));
                }
            }
        }
        let band = if self.t.header_band && matches!(def.name, "default" | "two-col" | "center") { self.header_band(s) } else { None };
        let mut content = (def.build)(self, s).pad(self.t.pad);
        // The margin under the content is there for the eye, not a wall:
        // content may run into it, short of the slide's edge. What it then
        // meets (the page number, the references) is for the checks to say.
        content.frame.spill = (self.t.pad.bottom - EDGE).max(0.0);
        if band.is_some() {
            content.boxm.pad.top = 20.0;
        }
        if !s.refs.is_empty() {
            // The references take the bottom of the slide; the content gets the rest.
            content.boxm.pad.bottom = 14.0;
            // Content too tall pushes the references down, into the margin
            // under them: half of it may go.
            content.frame.spill = 0.0;
            content.frame.flex = true;
            content.frame.grow = true;
            let st = Style { color: if self.on_accent { self.fg } else { self.t.muted }, ..self.style(FontId::Sans, self.t.small) };
            let notes: Vec<Node> = s
                .refs
                .iter()
                .map(|(n, text)| {
                    let mut runs = vec![Run::new(format!("[{n}] "), st.clone())];
                    runs.extend(self.runs(text, &st));
                    Node::new(Role::Footnote, Kind::Text(para(runs, TextAlign::Left, 1.3)))
                })
                .collect();
            let foot = Node::vstack(Role::Group, 2.0, notes).pad(Edges { top: 0.0, right: 120.0, bottom: 24.0, left: self.t.pad.left });
            content = Node::vstack(Role::Group, 0.0, vec![content, foot]);
            content.frame.spill = 12.0;
        }
        if let Some(band) = band {
            content.frame.flex = true;
            content.frame.grow = true;
            let spill = content.frame.spill;
            content = Node::vstack(Role::Group, 0.0, vec![band, content]);
            content.frame.spill = spill;
        }
        let mut root = Node::new(Role::Slide, Kind::Layer { h: Align::Stretch, v: Align::Stretch }).span(s.span);
        root.boxm.fill = Some(bg);
        root.children.push(content);
        let show_num = self.t.paginate && !s.attrs.has("nonum") && def.name != "title";
        if show_num {
            let (font, color) = if self.t.num_bold { (FontId::SansBold, self.fg) } else { (FontId::Sans, if self.on_accent { self.fg } else { self.t.muted }) };
            let style = Style { font, size: self.t.small, color, bg: None, underline: false, strike: false, rise: 0.0, link: None };
            let num = Node::new(Role::PageNumber, Kind::Text(para(vec![Run::new(number.to_string(), style)], TextAlign::Right, 1.2)));
            let mut corner = Node::new(Role::Decoration, Kind::Layer { h: Align::End, v: Align::End }).pad(Edges { top: 0.0, right: 40.0, bottom: 26.0, left: 0.0 });
            corner.children.push(num);
            root.children.push(corner);
        }
        let title = s.blocks.iter().find_map(|b| match &b.kind {
            BlockKind::Heading { text, .. } => Some(plain_text(text)),
            _ => None,
        });
        BuiltSlide { root, bg, layout: def.name.to_string(), title }
    }

    /// The slide's leading `#` or `##` heading, drawn as a band across its top.
    fn header_band(&mut self, s: &Slide) -> Option<Node> {
        let b = s.blocks.first()?;
        let BlockKind::Heading { level, text } = &b.kind else { return None };
        if *level > 2 {
            return None;
        }
        check_attrs(self.diags, &b.attrs, b.span, "a heading", &[], &[]);
        self.skip = 1;
        let st = Style { color: self.t.on_accent(), ..self.style(self.t.heading_font, self.t.body) };
        // 70px high around one line, and higher by the lines after it.
        let pad = ((70.0 - st.size * 1.25) / 2.0).max(10.0);
        let mut n = self.text_node(Role::Heading(*level), text, st, TextAlign::Left, 1.25, b);
        let (key, op) = (n.key.take(), std::mem::replace(&mut n.op, Timeline::constant()));
        let mut band = Node::new(Role::Group, Kind::Layer { h: Align::Stretch, v: Align::Center })
            .fill(self.t.accent)
            .pad(Edges { top: pad, right: 28.0, bottom: pad, left: 28.0 })
            .span(b.span)
            .key(key)
            .op(op);
        band.children.push(n);
        Some(band)
    }

    /// The blocks a layout lays out: all but those drawn around it.
    fn body<'s>(&self, s: &'s Slide) -> &'s [Block] {
        &s.blocks[self.skip..]
    }

    // ---------------------------------------------------------------- layouts

    fn layout_default(&mut self, s: &Slide) -> Node {
        let kids = self.blocks(self.body(s));
        Node::vstack(Role::Group, self.t.gap, kids)
    }

    fn layout_center(&mut self, s: &Slide) -> Node {
        let kids = self.blocks(self.body(s));
        let mut n = Node::vstack(Role::Group, self.t.gap, kids);
        n.kind = Kind::Stack { axis: Axis::V, gap: self.t.gap, cross: Align::Center, main: Align::Center };
        n
    }

    fn layout_title(&mut self, s: &Slide) -> Node {
        let mut kids = Vec::new();
        let mut seen_heading = false;
        for b in &s.blocks {
            match &b.kind {
                BlockKind::Heading { text, .. } if !seen_heading => {
                    seen_heading = true;
                    check_attrs(self.diags, &b.attrs, b.span, "a heading", &[], &[]);
                    if self.t.title_bar {
                        let mut bar = Node::new(Role::Decoration, Kind::Shape { ellipse: false }).fill(self.t.accent).radius(3.0);
                        bar.frame = Frame { w: Some(96.0), h: Some(8.0), ..Frame::default() };
                        // The last child of a row takes the rest of the width; keep the bar short.
                        let rest = Node::new(Role::Decoration, Kind::Shape { ellipse: false });
                        let mut barwrap = Node::hstack(Role::Decoration, 0.0, Align::Start, vec![bar, rest]);
                        barwrap.boxm.pad.bottom = 12.0;
                        kids.push(barwrap);
                    }
                    if self.t.title_right {
                        let style = Style { color: self.t.accent, ..self.style(self.t.heading_font, 44.0) };
                        let mut n = balanced(self.text_node(Role::Title, text, style, TextAlign::Left, 1.25, b));
                        n.boxm.pad.bottom = 40.0;
                        kids.push(n);
                        continue;
                    }
                    let style = self.style(self.t.heading_font, 68.0);
                    kids.push(balanced(self.text_node(Role::Title, text, style, TextAlign::Left, 1.25, b)));
                }
                BlockKind::Paragraph(text) if seen_heading && self.t.title_right => {
                    let style = self.style(FontId::Sans, self.t.body);
                    kids.push(self.text_node(Role::Subtitle, text, style, TextAlign::Right, 1.4, b));
                }
                BlockKind::Paragraph(text) if seen_heading => {
                    let first_para = !kids.iter().any(|k: &Node| k.role == Role::Subtitle);
                    let (size, color) = if first_para { (self.t.h3 * 0.95, self.fg) } else { (self.t.body * 0.9, self.t.muted) };
                    let style = Style { color, ..self.style(FontId::Sans, size) };
                    let mut n = self.text_node(Role::Subtitle, text, style, TextAlign::Left, 1.4, b);
                    if first_para {
                        n.boxm.pad.bottom = 18.0;
                    }
                    kids.push(n);
                }
                _ => self.reject(b, "title", LAYOUTS[1].accepts),
            }
        }
        if !seen_heading {
            self.diags.error(s.layout.as_ref().map(|l| l.1), "the `title` layout needs a heading");
        }
        let gap = if self.t.title_right { 16.0 } else { 10.0 };
        let mut n = Node::vstack(Role::Group, gap, kids);
        n.kind = Kind::Stack { axis: Axis::V, gap, cross: Align::Stretch, main: Align::Center };
        n
    }

    fn layout_section(&mut self, s: &Slide) -> Node {
        let mut kids = Vec::new();
        let mut paras = 0;
        for b in &s.blocks {
            match &b.kind {
                BlockKind::Heading { text, .. } if kids.is_empty() => {
                    let st = Style { color: if self.on_accent { self.fg } else { self.t.accent }, ..self.style(self.t.heading_font, 64.0) };
                    kids.push(balanced(self.text_node(Role::Title, text, st, TextAlign::Left, 1.25, b)));
                }
                BlockKind::Paragraph(text) if !kids.is_empty() && paras == 0 => {
                    paras += 1;
                    let color = if self.on_accent { self.fg.mix(self.t.accent, 0.25) } else { self.t.muted };
                    let st = Style { color, ..self.style(FontId::Sans, self.t.h3) };
                    kids.push(self.text_node(Role::Subtitle, text, st, TextAlign::Left, 1.4, b));
                }
                _ => self.reject(b, "section", LAYOUTS[2].accepts),
            }
        }
        let mut n = Node::vstack(Role::Group, 16.0, kids);
        n.kind = Kind::Stack { axis: Axis::V, gap: 16.0, cross: Align::Stretch, main: Align::Center };
        n
    }

    fn layout_two_col(&mut self, s: &Slide) -> Node {
        let mut heading = None;
        let mut left = None;
        let mut right = None;
        for b in self.body(s) {
            match &b.kind {
                BlockKind::Heading { .. } if heading.is_none() && left.is_none() => heading = self.block(b),
                BlockKind::Container { name, children, .. } if name == "left" || name == "right" => {
                    check_attrs(self.diags, &b.attrs, b.span, "a slot", &[], &[]);
                    let col = Node::vstack(Role::Group, self.t.gap, self.blocks(children)).span(b.span);
                    let slot = if name == "left" { &mut left } else { &mut right };
                    if slot.is_some() {
                        self.diags.error(b.span, format!("`::: {name}` appears twice on this slide"));
                    }
                    *slot = Some(col);
                }
                _ => self.reject(b, "two-col", LAYOUTS[3].accepts),
            }
        }
        let sp = s.layout.as_ref().map(|l| l.1);
        for (slot, name) in [(&left, "left"), (&right, "right")] {
            if slot.is_none() {
                self.diags.error(sp, format!("the `two-col` layout needs a `::: {name}` block"));
            }
        }
        let cols = match s.attrs.get("ratio") {
            None => vec![1.0, 1.0],
            Some(r) => match r.split_once(':').and_then(|(a, b)| Some((a.trim().parse::<f32>().ok()?, b.trim().parse::<f32>().ok()?))) {
                Some((a, b)) if a > 0.0 && b > 0.0 => vec![a, b],
                _ => {
                    self.diags.error(s.attrs.span, format!("`ratio` expects two numbers like `3:2`, got `{r}`"));
                    vec![1.0, 1.0]
                }
            },
        };
        let mut grid = Node::new(Role::Columns, Kind::Grid { cols, gap: 48.0 });
        grid.children = vec![left.unwrap_or_else(empty), right.unwrap_or_else(empty)];
        let mut kids = Vec::new();
        kids.extend(heading);
        kids.push(grid);
        Node::vstack(Role::Group, self.t.gap, kids)
    }

    fn reject(&mut self, b: &Block, layout: &str, accepts: &str) {
        self.diags
            .error(b.span, format!("the `{layout}` layout cannot hold a {} here", b.kind.describe()))
            .hint(format!("`{layout}` takes {accepts}; use `---` for the default layout"));
    }

    // ----------------------------------------------------------------- blocks

    fn blocks(&mut self, bs: &[Block]) -> Vec<Node> {
        bs.iter().filter_map(|b| self.block(b)).collect()
    }

    fn register_id(&mut self, attrs: &Attrs, span: Span) -> Option<String> {
        let id = attrs.id.clone()?;
        if self.collect_ids && !self.ids.insert(id.clone()) {
            self.diags.error(attrs.span.unwrap_or(span), format!("`#{id}` is used twice on slide {}", self.slide_no)).hint("ids identify one element per slide; the same id on the next slide makes it morph");
        }
        Some(id)
    }

    fn style(&self, font: FontId, size: f32) -> Style {
        Style { font, size: size * self.scale, color: self.fg, bg: None, underline: false, strike: false, rise: 0.0, link: None }
    }

    fn text_node(&mut self, role: Role, text: &Inlines, style: Style, align: TextAlign, lh: f32, b: &Block) -> Node {
        let runs = self.runs(text, &style);
        let key = self.register_id(&b.attrs, b.span);
        Node::new(role, Kind::Text(para(runs, align, lh))).span(b.span).key(key).op(appear(b.step))
    }

    fn block(&mut self, b: &Block) -> Option<Node> {
        let t = self.t.clone();
        let node = match &b.kind {
            BlockKind::Heading { level, text } => {
                check_attrs(self.diags, &b.attrs, b.span, "a heading", HEADING_ATTRS.0, HEADING_ATTRS.1);
                let size = match level {
                    1 => t.h1,
                    2 => t.h2,
                    _ => t.h3,
                };
                let style = self.style(self.t.heading_font, size);
                let align = self.align_attr(&b.attrs, b.span);
                let mut n = balanced(self.text_node(Role::Heading(*level), text, style, align, 1.25, b));
                if *level <= 2 {
                    n.boxm.pad.bottom = 6.0;
                }
                if *level <= 2 && t.heading_rule {
                    // The rule belongs to the heading: it shares its id and step.
                    let mut rule = Node::new(Role::Decoration, Kind::Shape { ellipse: false }).fill(t.rule);
                    rule.frame.h = Some(1.5);
                    let (key, op) = (n.key.take(), std::mem::replace(&mut n.op, Timeline::constant()));
                    let mut w = Node::vstack(Role::Group, 4.0, vec![n, rule]).span(b.span).key(key).op(op);
                    w.boxm.pad.bottom = 4.0;
                    n = w;
                }
                n
            }
            BlockKind::Paragraph(text) => {
                check_attrs(self.diags, &b.attrs, b.span, "a paragraph", PARAGRAPH_ATTRS.0, PARAGRAPH_ATTRS.1);
                let mut size = if b.attrs.has("small") { t.body * 0.8 } else { t.body };
                if let Some(k) = b.attrs.num("size", b.span, self.diags) {
                    size *= k;
                }
                let mut style = self.style(FontId::Sans, size);
                if b.attrs.has("muted") {
                    style.color = t.muted;
                }
                let align = self.align_attr(&b.attrs, b.span);
                self.text_node(Role::Paragraph, text, style, align, t.line_height, b)
            }
            BlockKind::List { ordered, items } => self.list(*ordered, items, b, 0),
            BlockKind::Code { lang, lines, line_spans, highlights } => {
                check_attrs(self.diags, &b.attrs, b.span, "a code block", CODE_ATTRS.0, CODE_ATTRS.1);
                let size = t.code * b.attrs.num("size", b.span, self.diags).unwrap_or(1.0) * self.scale;
                let mut kids = Vec::new();
                let mut mekuru = crate::highlight::is_mekuru(lang.as_deref())
                    .then(|| crate::highlight::mekuru_lines(lines, size, self.fg, &self.t.code_colors).into_iter());
                for (i, line) in lines.iter().enumerate() {
                    let runs = match mekuru.as_mut().and_then(|k| k.next()) {
                        Some(runs) => runs,
                        None => crate::highlight::runs(lang.as_deref(), line, size, self.fg, &self.t.code_colors),
                    };
                    let mut op = Vec::new();
                    for h in highlights {
                        op.push((h.step, if h.lines.contains(&(i + 1)) { 1.0 } else { 0.3 }));
                    }
                    op.sort_by_key(|x| x.0);
                    let op = if op.is_empty() { Timeline::constant() } else { Timeline(op) };
                    let mut p = para(runs, TextAlign::Left, 1.5);
                    p.wrap = false;
                    let line_span = line_spans.get(i).copied().unwrap_or(b.span);
                    kids.push(Node::new(Role::CodeLine, Kind::Text(p)).op(op).span(line_span));
                }
                let key = self.register_id(&b.attrs, b.span);
                Node::vstack(Role::Code, 0.0, kids)
                    .pad(Edges::xy(28.0 * self.scale, 20.0 * self.scale))
                    .fill(t.code_bg)
                    .radius(t.code_radius)
                    .span(b.span)
                    .key(key)
                    .op(appear(b.step))
            }
            BlockKind::Figure { path, alt } => {
                check_attrs(self.diags, &b.attrs, b.span, "an image", IMAGE_ATTRS.0, IMAGE_ATTRS.1);
                let img = self.load_image(path, b.span)?;
                let mut n = Node::new(Role::Figure, Kind::Image(img)).span(b.span);
                if b.attrs.has("border") {
                    // Drawn over the image's edge, so a white screenshot keeps its outline on a white slide.
                    n.boxm.stroke = Some((t.rule, 2.0 * self.scale));
                }
                let side = match (b.attrs.has("left"), b.attrs.has("right")) {
                    (true, true) => {
                        self.diags.error(b.attrs.span.unwrap_or(b.span), "an image floats `.left` or `.right`, not both");
                        None
                    }
                    (true, false) => Some(Side::Left),
                    (false, true) => Some(Side::Right),
                    _ => None,
                };
                let width = b.attrs.num("width", b.span, self.diags);
                if let (Some(w), None) = (width, side) {
                    n.frame.w = Some(if w <= 1.0 { w * (t.canvas.w - t.pad.h()) } else { w });
                }
                if let Some(h) = b.attrs.num("height", b.span, self.diags) {
                    n.frame.h = Some(h);
                }
                n.frame.flex = n.frame.h.is_none();
                // A float is sized by its width, against the stack it stands in.
                let float = side.map(|side| Float { side, width: width.unwrap_or(0.4), margin: t.gap });
                let flex = n.frame.flex && float.is_none();
                let key = self.register_id(&b.attrs, b.span);
                if b.attrs.has("caption") && !alt.is_empty() {
                    let st = Style { color: t.muted, ..self.style(FontId::Sans, t.small * 1.1) };
                    let cap = Node::new(Role::Caption, Kind::Text(para(vec![Run::new(alt.clone(), st)], TextAlign::Center, 1.3)));
                    let mut s = Node::vstack(Role::Figure, 10.0, vec![n, cap]).span(b.span).key(key).op(appear(b.step));
                    s.kind = Kind::Stack { axis: Axis::V, gap: 10.0, cross: Align::Center, main: Align::Start };
                    s.frame.flex = flex;
                    s.frame.float = float;
                    s
                } else {
                    let mut wrap = Node::new(Role::Group, Kind::Layer { h: Align::Center, v: Align::Start }).key(key).op(appear(b.step)).span(b.span);
                    n.key = None;
                    wrap.frame.flex = flex;
                    wrap.frame.float = float;
                    wrap.children.push(n);
                    wrap
                }
            }
            BlockKind::Table { aligns, rows } => self.table(aligns, rows, b),
            BlockKind::Quote(children) => {
                check_attrs(self.diags, &b.attrs, b.span, "a quote", &[], &[]);
                let saved = self.fg;
                self.fg = t.muted;
                let inner = Node::vstack(Role::Group, t.gap * 0.6, self.blocks(children));
                self.fg = saved;
                let mut bar = Node::new(Role::Decoration, Kind::Shape { ellipse: false }).fill(t.accent).radius(2.0);
                bar.frame.w = Some(5.0);
                Node::hstack(Role::Quote, 24.0, Align::Stretch, vec![bar, inner]).span(b.span).op(appear(b.step))
            }
            BlockKind::Math { tex } => {
                check_attrs(self.diags, &b.attrs, b.span, "a formula", FORMULA_ATTRS.0, FORMULA_ATTRS.1);
                let mut size = t.body;
                if let Some(k) = b.attrs.num("size", b.span, self.diags) {
                    size *= k;
                }
                let style = self.style(FontId::Sans, size);
                let align = if b.attrs.get("align").is_some() { self.align_attr(&b.attrs, b.span) } else { TextAlign::Center };
                let inl = vec![Inline::Math { tex: tex.clone(), display: true }];
                self.text_node(Role::Formula, &inl, style, align, t.line_height, b)
            }
            BlockKind::Rule => {
                let mut n = Node::new(Role::Decoration, Kind::Shape { ellipse: false }).fill(t.rule).span(b.span);
                n.frame.h = Some(2.0);
                n
            }
            BlockKind::Container { name, name_span, children } => {
                match COMPONENTS.iter().find(|c| c.name == name) {
                    Some(c) => {
                        if let Some(p) = self.plugins.file(name) {
                            self.diags.error(*name_span, format!("{} has the name of the built-in component `{name}`", p.display())).hint("rename the plugin");
                        }
                        check_attrs(self.diags, &b.attrs, b.span, &format!("`{name}`"), c.flags, c.keys);
                        let n = (c.build)(self, b, children);
                        let key = self.register_id(&b.attrs, b.span);
                        n.span(b.span).key(key).op(appear(b.step))
                    }
                    None => {
                        let d = match name.as_str() {
                            "left" | "right" => self.diags.error(*name_span, format!("`::: {name}` is a slot of the `two-col` layout")).hint("start the slide with `--- two-col`"),
                            "col" => self.diags.error(*name_span, "`::: col` belongs inside `::: columns`"),
                            "notes" => self.diags.error(*name_span, "`::: notes` must be at the top level of a slide"),
                            _ => match self.plugins.lookup(name) {
                                crate::plugin::Lookup::Found(info) => {
                                    let Some(widths) = &self.plugin_widths else {
                                        // First pass: hold its place to learn its width.
                                        let flags: Vec<&str> = info.flags.iter().map(String::as_str).collect();
                                        let keys: Vec<&str> = info.keys.iter().map(String::as_str).collect();
                                        check_attrs(self.diags, &b.attrs, b.span, &format!("`{name}`"), &flags, &keys);
                                        self.plugin_holes += 1;
                                        let mut hole = Node::new(Role::Group, Kind::Shape { ellipse: false }).key(Some(plugin_hole_key(b.span)));
                                        hole.frame.wide = true;
                                        return Some(hole);
                                    };
                                    let content = self.t.canvas.w - self.t.pad.left - self.t.pad.right;
                                    let width = widths.get(&(b.span.start, b.span.end)).copied().or(self.outer_width).unwrap_or(content);
                                    let n = self.c_plugin(name, *name_span, &info, width, b, children)?;
                                    let key = self.register_id(&b.attrs, b.span);
                                    return Some(n.span(b.span).key(key).op(appear(b.step)));
                                }
                                crate::plugin::Lookup::Broken(msg) => self.diags.error(*name_span, msg),
                                crate::plugin::Lookup::Missing => {
                                    let found = self.plugins.available();
                                    let mut names: Vec<&str> = COMPONENTS.iter().map(|c| c.name).collect();
                                    for (n, _) in &found {
                                        if !names.contains(&n.as_str()) {
                                            names.push(n);
                                        }
                                    }
                                    let (plugin, _) = crate::plugin::Plugins::split(name);
                                    let dirs = self.plugins.dirs.iter().map(|d| d.display().to_string()).collect::<Vec<_>>().join(", ");
                                    let plain = !plugin.is_empty() && plugin.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_');
                                    let looked = if dirs.is_empty() || !plain { String::new() } else { format!("; looked for `{plugin}.wasm` in {dirs}") };
                                    self.diags.error(*name_span, format!("there is no component `{name}`")).hint(format!("{}{looked}", hint_for(plugin, &names)))
                                }
                            },
                        };
                        let _ = d;
                        return None;
                    }
                }
            }
            BlockKind::Leaf { name, name_span, .. } => {
                self.diags.error(*name_span, format!("`:: {name}` can only be used inside `::: canvas`"));
                return None;
            }
        };
        Some(node)
    }

    fn align_attr(&mut self, a: &Attrs, span: Span) -> TextAlign {
        match a.get("align") {
            None | Some("left") => TextAlign::Left,
            Some("center") => TextAlign::Center,
            Some("right") => TextAlign::Right,
            Some(v) => {
                self.diags.error(a.span.unwrap_or(span), format!("`align` expects left, center or right, got `{v}`"));
                TextAlign::Left
            }
        }
    }

    fn list(&mut self, ordered: bool, items: &[ListItem], b: &Block, depth: usize) -> Node {
        let t = self.t.clone();
        let size = if depth == 0 { t.body } else { t.body * 0.88 };
        let mut kids = Vec::new();
        for (i, it) in items.iter().enumerate() {
            check_attrs(self.diags, &it.attrs, it.span, "a list item", &[], &[]);
            let marker_text = if ordered { format!("{}.", i + 1) } else { if depth == 0 { t.bullet.clone() } else { t.sub_bullet.clone() } };
            let dot = !ordered && matches!(marker_text.as_str(), "●" | "○");
            let mcolor = if ordered || t.bullet_accent { t.accent } else { t.muted };
            let mstyle = Style { color: mcolor, ..self.style(if ordered { FontId::SansBold } else { FontId::Sans }, if ordered || !dot { size } else { size * 0.5 }) };
            let mut marker = Node::new(Role::Marker, Kind::Text(para(vec![Run::new(marker_text, mstyle)], TextAlign::Right, if dot { t.line_height * 2.0 } else { t.line_height })));
            marker.frame.w = Some(if ordered { size * 1.3 } else { size * 0.75 });
            let style = self.style(FontId::Sans, size);
            let runs = self.runs(&it.content, &style);
            let mut body = vec![Node::new(Role::Paragraph, Kind::Text(para(runs, TextAlign::Left, t.line_height))).span(it.span)];
            for c in &it.children {
                let n = match &c.kind {
                    BlockKind::List { ordered, items } => self.list(*ordered, items, c, depth + 1),
                    _ => match self.block(c) {
                        Some(n) => n,
                        None => continue,
                    },
                };
                body.push(n);
            }
            let content = Node::vstack(Role::Group, size * 0.25, body);
            let key = self.register_id(&it.attrs, it.span);
            kids.push(Node::hstack(Role::ListItem, size * 0.5, Align::Start, vec![marker, content]).span(it.span).key(key).op(appear(it.step)));
        }
        let key = self.register_id(&b.attrs, b.span);
        Node::vstack(Role::List, size * 0.32, kids).span(b.span).key(key).op(appear(b.step))
    }

    /// Each file is read once per deck, however often it is used.
    fn table(&mut self, aligns: &[ColAlign], rows: &[TableRow], b: &Block) -> Node {
        check_attrs(self.diags, &b.attrs, b.span, "a table", TABLE_ATTRS.0, TABLE_ATTRS.1);
        let t = self.t.clone();
        let size = t.body * 0.8 * b.attrs.num("size", b.span, self.diags).unwrap_or(1.0);
        let pad = Edges::xy(size * 0.6, size * 0.32);
        // A header whose cells are all empty is only there because the syntax needs one.
        let bare_head = rows.first().map_or(false, |r| r.cells.iter().all(|c| plain_text(c).trim().is_empty()));
        let mut kids = Vec::new();
        for (ri, row) in rows.iter().enumerate() {
            let head = ri == 0;
            if head && bare_head {
                continue;
            }
            if !head {
                check_attrs(self.diags, &row.attrs, row.span, "a table row", &[], &[]);
            }
            let mut cells = Vec::new();
            for (k, c) in row.cells.iter().enumerate() {
                let style = self.style(if head { FontId::SansBold } else { FontId::Sans }, size);
                let align = match aligns.get(k).copied().unwrap_or(ColAlign::Default) {
                    ColAlign::Center => TextAlign::Center,
                    ColAlign::Right => TextAlign::Right,
                    _ => TextAlign::Left,
                };
                let runs = self.runs(c, &style);
                let role = if head { Role::TableHeaderCell } else { Role::TableCell };
                cells.push(Node::new(role, Kind::Text(para(runs, align, 1.35))).pad(pad).span(row.span));
            }
            let mut r = Node::new(if head { Role::TableHead } else { Role::TableRow }, Kind::Grid { cols: vec![1.0; aligns.len()], gap: 0.0 }).span(row.span);
            r.children = cells;
            if head {
                r.boxm.fill = Some(if self.on_accent { t.accent.mix(self.fg, 0.2) } else { t.code_bg });
            }
            let key = self.register_id(&row.attrs, row.span);
            kids.push(r.key(key).op(appear(row.step)));
        }
        let key = self.register_id(&b.attrs, b.span);
        let mut n = Node::new(
            Role::Table,
            Kind::Table { cols: aligns.len(), stretch: b.attrs.has("wide"), rule: Some((t.rule, 1.5)), head_rule: Some((self.fg.mix(t.bg, 0.3), 2.0)) },
        );
        n.children = kids;
        n.span(b.span).key(key).op(appear(b.step))
    }

    /// Files the deck read while building (for `mekuru watch`): images, plugins
    /// and the data files they were given.
    pub fn image_paths(&self) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = self.images.keys().map(|p| self.base_dir.join(p)).collect();
        v.extend(self.plugins.read.iter().cloned());
        v.extend(self.plugin_files.iter().cloned());
        v
    }

    fn load_image(&mut self, path: &str, span: Span) -> Option<Arc<ImageData>> {
        if let Some(hit) = self.images.get(path) {
            return hit.clone();
        }
        let img = self.read_image(path, span);
        self.images.insert(path.to_string(), img.clone());
        img
    }

    fn read_image(&mut self, path: &str, span: Span) -> Option<Arc<ImageData>> {
        let full = self.base_dir.join(path);
        let bytes = match std::fs::read(&full) {
            Ok(b) => b,
            Err(e) => {
                self.diags.error(span, format!("cannot read image `{path}`: {e}"));
                return None;
            }
        };
        if looks_like_svg(path, &bytes) {
            return self.load_svg(path, bytes, span);
        }
        let format = match imagesize::image_type(&bytes) {
            Ok(imagesize::ImageType::Png) => ImageFormat::Png,
            Ok(imagesize::ImageType::Jpeg) => ImageFormat::Jpeg,
            Ok(imagesize::ImageType::Gif) => ImageFormat::Gif,
            Ok(imagesize::ImageType::Webp) => ImageFormat::Webp,
            _ => {
                self.diags.error(span, format!("`{path}` is not a PNG, JPEG, GIF, WebP or SVG image")).hint("convert the image to PNG");
                return None;
            }
        };
        let dim = imagesize::blob_size(&bytes).ok()?;
        Some(Arc::new(ImageData { bytes: Arc::new(bytes), format, px: (dim.width as u32, dim.height as u32), svg: None }))
    }

    fn load_svg(&mut self, path: &str, bytes: Vec<u8>, span: Span) -> Option<Arc<ImageData>> {
        let full = self.base_dir.join(path);
        let opt = usvg::Options {
            resources_dir: full.parent().map(|p| p.to_path_buf()),
            fontdb: self.fontdb.clone(),
            font_family: self.fontdb.family_name(&usvg::fontdb::Family::SansSerif).to_string(),
            languages: vec!["ja".into(), "en".into()],
            ..Default::default()
        };
        let fixed = std::str::from_utf8(&bytes).ok().and_then(prepare_drawio);
        let tree = match usvg::Tree::from_data(fixed.as_deref().map_or(&bytes[..], str::as_bytes), &opt) {
            Ok(t) => t,
            Err(e) => {
                self.diags.error(span, format!("cannot read SVG `{path}`: {e}"));
                return None;
            }
        };
        // Fonts the picture asks for that the deck does not have.
        let mut asked = Vec::new();
        svg_families(tree.root(), &mut asked);
        let missing: Vec<String> = asked
            .into_iter()
            .filter(|fam| !self.fontdb.faces().any(|f| f.families.iter().any(|(n, _)| n.eq_ignore_ascii_case(fam))))
            .collect();
        if !missing.is_empty() {
            let sans = self.fontdb.family_name(&usvg::fontdb::Family::SansSerif).to_string();
            self.diags
                .note(span, format!("`{path}` asks for {}; its text is drawn with {sans}", missing.iter().map(|m| format!("`{m}`")).collect::<Vec<_>>().join(", ")))
                .hint("fonts are pinned to the deck's; convert the SVG's text to paths to keep its own font");
        }
        let sz = tree.size();
        let px = (sz.width().round().max(1.0) as u32, sz.height().round().max(1.0) as u32);
        Some(Arc::new(ImageData { bytes: Arc::new(bytes), format: ImageFormat::Svg, px, svg: Some(Arc::new(tree)) }))
    }

    // -------------------------------------------------------------- inlines

    fn runs(&mut self, inl: &Inlines, base: &Style) -> Vec<Run> {
        let mut out = Vec::new();
        self.runs_into(inl, base, &mut out);
        out
    }

    fn runs_into(&mut self, inl: &Inlines, st: &Style, out: &mut Vec<Run>) {
        for i in inl {
            match i {
                Inline::Text(t) => out.push(Run::new(t.clone(), st.clone())),
                Inline::SoftBreak(joined) if !self.t.breaks => {
                    if !joined.is_empty() {
                        out.push(Run::new(joined.clone(), st.clone()));
                    }
                }
                Inline::SoftBreak(_) | Inline::HardBreak => out.push(Run::new("\n", Style { bg: None, underline: false, strike: false, ..st.clone() })),
                Inline::Math { tex, display } => out.push(Run { text: tex.clone(), style: Style { bg: None, underline: false, strike: false, ..st.clone() }, math: Some(MathRun { display: *display }) }),
                Inline::Strong(c) => {
                    let s = Style { font: bold(st.font), ..st.clone() };
                    self.runs_into(c, &s, out);
                }
                Inline::Emph(c) => {
                    // CJK fonts have no italics; emphasis is colour.
                    let s = Style { color: self.t.accent, ..st.clone() };
                    self.runs_into(c, &s, out);
                }
                Inline::Strike(c) => {
                    let s = Style { strike: true, ..st.clone() };
                    self.runs_into(c, &s, out);
                }
                Inline::Code(t) => {
                    let bg = if self.on_accent { None } else { Some(self.t.inline_code_bg.unwrap_or(self.t.code_bg.mix(self.t.rule, 0.6))) };
                    out.push(Run::new(t.clone(), Style { font: FontId::Mono, size: st.size * 0.88, bg, ..st.clone() }));
                }
                Inline::Ref(cites) => {
                    // Lowered `[n]`, joined to the word before it.
                    let t = format!("\u{2060}{}", crate::sem::cite_text(cites));
                    out.push(Run::new(t, Style { size: st.size * 0.62, rise: -st.size * 0.12, bg: None, underline: false, strike: false, ..st.clone() }));
                }
                Inline::Link(c, url) => {
                    let s = Style { color: self.t.accent, underline: true, link: Some(url.as_str().into()), ..st.clone() };
                    self.runs_into(c, &s, out);
                }
                Inline::Span(c, attrs) => {
                    check_attrs(self.diags, attrs, attrs.span.unwrap_or_default(), "a text span", SPAN_ATTRS.0, SPAN_ATTRS.1);
                    let mut s = st.clone();
                    if attrs.has("mark") {
                        s.bg = Some(self.t.mark);
                    }
                    if attrs.has("accent") {
                        s.color = self.t.accent;
                    }
                    if attrs.has("muted") {
                        s.color = self.t.muted;
                    }
                    if attrs.has("bold") {
                        s.font = bold(s.font);
                    }
                    if let Some(c) = attrs.get("color") {
                        match Color::hex(c) {
                            Some(c) => s.color = c,
                            None => {
                                self.diags.error(attrs.span, format!("`color` expects a colour like `#336699`, got `{c}`"));
                            }
                        }
                    }
                    self.runs_into(c, &s, out);
                }
            }
        }
    }

    // ----------------------------------------------------------- components

    fn c_columns(&mut self, b: &Block, children: &[Block]) -> Node {
        let mut weights = Vec::new();
        let mut cols = Vec::new();
        for c in children {
            match &c.kind {
                BlockKind::Container { name, children: inner, .. } if name == "col" => {
                    check_attrs(self.diags, &c.attrs, c.span, "`col`", COL_ATTRS.0, COL_ATTRS.1);
                    weights.push(c.attrs.num("w", c.span, self.diags).unwrap_or(1.0).max(0.01));
                    let kids = self.blocks(inner);
                    cols.push(Node::vstack(Role::Group, self.t.gap, kids).span(c.span).op(appear(c.step)));
                }
                _ => {
                    self.diags.error(c.span, format!("`::: columns` holds only `::: col` blocks, not a {}", c.kind.describe()));
                }
            }
        }
        if cols.is_empty() {
            self.diags.error(b.span, "`::: columns` needs at least one `::: col`");
            return empty();
        }
        let gap = b.attrs.num("gap", b.span, self.diags).unwrap_or(40.0);
        let mut g = Node::new(Role::Columns, Kind::Grid { cols: weights, gap });
        g.children = cols;
        g
    }

    fn c_stack(&mut self, b: &Block, children: &[Block]) -> Node {
        let gap = b.attrs.num("gap", b.span, self.diags).unwrap_or(self.t.gap);
        let mut n = Node::vstack(Role::Group, gap, self.blocks(children));
        if b.attrs.has("center") {
            n.kind = Kind::Stack { axis: Axis::V, gap, cross: Align::Center, main: Align::Start };
        }
        n
    }

    fn c_callout(&mut self, b: &Block, children: &[Block]) -> Node {
        let [note, tip, warn, danger] = self.t.callout;
        let (color, label) = match b.attrs.get("kind").unwrap_or("note") {
            "note" => (note, "Note"),
            "tip" => (tip, "Tip"),
            "warn" => (warn, "Warning"),
            "danger" => (danger, "Danger"),
            k => {
                self.diags.error(b.attrs.span, format!("`kind` expects note, tip, warn or danger, got `{k}`"));
                (self.t.accent, "Note")
            }
        };
        let title = b.attrs.get("title").unwrap_or(label).to_string();
        let st = Style { color, ..self.style(FontId::SansBold, self.t.body * 0.8) };
        let head = Node::new(Role::Label, Kind::Text(para(vec![Run::new(title, st)], TextAlign::Left, 1.3)));
        let saved = self.t.body;
        self.t.body *= 0.92;
        let mut kids = vec![head];
        kids.extend(self.blocks(children));
        self.t.body = saved;
        let inner = Node::vstack(Role::Group, 8.0, kids).pad(Edges { top: 18.0, right: 26.0, bottom: 20.0, left: 22.0 });
        // The bar is the box's left edge, running its full height.
        let mut bar = Node::new(Role::Decoration, Kind::Shape { ellipse: false }).fill(color);
        bar.frame.w = Some(5.0);
        Node::hstack(Role::Callout, 0.0, Align::Stretch, vec![bar, inner]).fill(if self.t.callout_fill { color.mix(self.t.bg, if self.t.dark { 0.86 } else { 0.92 }) } else { self.t.bg })
    }

    #[cfg(not(feature = "plugins"))]
    fn c_plugin(&mut self, _: &str, _: Span, _: &crate::plugin::Info, _: f32, _: &Block, _: &[Block]) -> Option<Node> {
        None
    }

    /// A component from a plugin: mekuru hands it the attributes, the blocks
    /// inside and the theme, and builds the tree it answers with.
    #[cfg(feature = "plugins")]
    fn c_plugin(&mut self, name: &str, span: Span, info: &crate::plugin::Info, width: f32, b: &Block, children: &[Block]) -> Option<Node> {
        use crate::plugin::host as h;
        let flags: Vec<&str> = info.flags.iter().map(String::as_str).collect();
        let keys: Vec<&str> = info.keys.iter().map(String::as_str).collect();
        check_attrs(self.diags, &b.attrs, b.span, &format!("`{name}`"), &flags, &keys);
        let mut files = Vec::new();
        for key in &info.files {
            let Some(v) = b.attrs.get(key) else { continue };
            let full = self.base_dir.join(v);
            if !self.plugin_files.contains(&full) {
                self.plugin_files.push(full.clone());
            }
            match std::fs::read(&full) {
                Ok(bytes) => files.push(h::File { key: key.clone(), path: v.to_string(), bytes }),
                Err(e) => {
                    self.diags.error(b.attrs.span.unwrap_or(span), format!("cannot read `{v}`: {e}"));
                    return None;
                }
            }
        }
        let c = |c: Color| h::Rgb { r: c.r, g: c.g, b: c.b };
        let t = &self.t;
        let s = self.scale;
        let theme = h::Theme {
            fg: c(self.fg),
            bg: c(if self.on_accent { t.accent } else { t.bg }),
            muted: c(t.muted),
            accent: c(t.accent),
            code_bg: c(t.code_bg),
            rule: c(t.rule),
            callout: (c(t.callout[0]), c(t.callout[1]), c(t.callout[2])),
            body: t.body * s,
            small: t.small * s,
            code: t.code * s,
            h1: t.h1 * s,
            h2: t.h2 * s,
            h3: t.h3 * s,
            gap: t.gap,
            dark: t.dark,
            slide_width: t.canvas.w,
            slide_height: t.canvas.h,
        };
        let input = h::Input {
            component: info.name.clone(),
            width,
            flags: b.attrs.flags.iter().filter(|f| *f != "step").cloned().collect(),
            attrs: b.attrs.kv.iter().filter(|(k, _)| k != "step").map(|(k, v)| h::Attr { key: k.clone(), value: v.clone() }).collect(),
            files,
            blocks: children.iter().map(block_info).collect(),
            theme,
        };
        // The plugin may ask the builder to measure text while it runs.
        let mut plugins = std::mem::replace(&mut self.plugins, crate::plugin::Plugins::new(Vec::new(), Vec::new()));
        let out = plugins.render(name, &input, &mut |t, w| self.plugin_measure(t, w));
        self.plugins = plugins;
        if !out.output.is_empty() {
            self.diags.note(span, format!("`{name}` printed:\n{}", out.output));
        }
        let tree = match out.result {
            Ok(t) => t,
            Err(e) => {
                self.diags.error(span, format!("`{name}`: {e}"));
                return None;
            }
        };
        for w in &tree.warnings {
            self.diags.warn(span, format!("`{name}`: {w}"));
        }
        if let Err(e) = crate::plugin::check_tree(&tree) {
            self.diags.error(span, format!("`{name}`: {e}"));
            return None;
        }
        let mut placed = vec![false; children.len()];
        let saved = self.outer_width.replace(width);
        let built = self.plugin_node(&tree, tree.root as usize, children, &mut placed);
        self.outer_width = saved;
        match built {
            Ok(n) => Some(n),
            Err(e) => {
                self.diags.error(span, format!("`{name}`: {e}"));
                None
            }
        }
    }

    #[cfg(feature = "plugins")]
    fn plugin_node(&mut self, tree: &crate::plugin::host::Tree, i: usize, children: &[Block], placed: &mut [bool]) -> Result<Node, String> {
        use crate::plugin::host as h;
        let n = &tree.nodes[i];
        let size = |v: f32, what: &str| if v.is_finite() && v >= 0.0 { Ok(v) } else { Err(format!("node {i}: `{what}` is {v}; sizes are numbers from 0 up")) };
        let rgb = |c: h::Rgb| Color { r: c.r, g: c.g, b: c.b };
        let align = |a: h::Align| match a {
            h::Align::Start => Align::Start,
            h::Align::Center => Align::Center,
            h::Align::End => Align::End,
            h::Align::Stretch => Align::Stretch,
        };
        let mut node = match &n.content {
            h::Content::Column(st) | h::Content::Row(st) => {
                let axis = if matches!(n.content, h::Content::Column(_)) { Axis::V } else { Axis::H };
                let mut kids = Vec::new();
                for &k in &n.children {
                    kids.push(self.plugin_node(tree, k as usize, children, placed)?);
                }
                let mut s = Node::new(Role::Group, Kind::Stack { axis, gap: size(st.gap, "gap")?, cross: align(st.align), main: Align::Start });
                s.children = kids;
                s
            }
            h::Content::Text(x) => Node::new(Role::Paragraph, Kind::Text(self.plugin_para(x).map_err(|e| format!("node {i}: {e}"))?)),
            h::Content::Rect => Node::new(Role::Decoration, Kind::Shape { ellipse: false }),
            h::Content::Ellipse => Node::new(Role::Decoration, Kind::Shape { ellipse: true }),
            h::Content::Svg(svg) => match self.plugin_svg(svg) {
                Ok(img) => Node::new(Role::Figure, Kind::Image(img)),
                Err(e) => return Err(format!("node {i}: {e}")),
            },
            h::Content::Blocks(ix) => {
                let mut kids = Vec::new();
                for &k in ix {
                    let k = k as usize;
                    if k >= children.len() {
                        return Err(format!("node {i} places block {k}, but {} were written inside", children.len()));
                    }
                    if std::mem::replace(&mut placed[k], true) {
                        return Err(format!("block {k} is placed twice"));
                    }
                    kids.extend(self.blocks(&children[k..k + 1]));
                }
                Node::vstack(Role::Group, self.t.gap, kids)
            }
        };
        if let Some(w) = n.width {
            node.frame.w = Some(size(w, "width")?);
        }
        if let Some(hh) = n.height {
            node.frame.h = Some(size(hh, "height")?);
        }
        node.frame.grow = n.grow;
        node.boxm.fill = n.fill.map(rgb);
        if let Some(st) = n.stroke {
            node.boxm.stroke = Some((rgb(st.color), size(st.width, "stroke width")?));
        }
        node.boxm.radius = size(n.radius, "radius")?;
        let p = n.padding;
        node.boxm.pad = Edges { top: size(p.top, "padding")?, right: size(p.right, "padding")?, bottom: size(p.bottom, "padding")?, left: size(p.left, "padding")? };
        if matches!(n.content, h::Content::Svg(_)) {
            // A stack stretches what it holds; a picture keeps its aspect, as a deck's own figures do.
            let mut wrap = Node::new(Role::Group, Kind::Layer { h: Align::Start, v: Align::Start });
            wrap.children = vec![node];
            return Ok(wrap);
        }
        Ok(node)
    }

    /// A plugin's text, set as mekuru sets it.
    #[cfg(feature = "plugins")]
    fn plugin_para(&mut self, x: &crate::plugin::host::Text) -> Result<crate::text::Para, String> {
        use crate::plugin::host as h;
        let base = match x.size {
            h::TextSize::Body => self.t.body,
            h::TextSize::Small => self.t.small,
            h::TextSize::Code => self.t.code,
            h::TextSize::H1 => self.t.h1,
            h::TextSize::H2 => self.t.h2,
            h::TextSize::H3 => self.t.h3,
        };
        if !(x.scale.is_finite() && x.scale >= 0.0) {
            return Err(format!("`scale` is {}; it is a number from 0 up", x.scale));
        }
        let mut style = self.style(if x.bold { FontId::SansBold } else { FontId::Sans }, base * x.scale);
        if let Some(c) = x.color {
            style.color = Color { r: c.r, g: c.g, b: c.b };
        }
        // The text is not in the deck's source; its own errors have no place there.
        let mut local = Diags::default();
        let inl = crate::parse::parse_inlines(&x.markdown, 0, &mut local);
        if let Some(d) = local.list.iter().find(|d| d.severity == crate::source::Severity::Error) {
            return Err(d.message.clone());
        }
        let al = match x.align {
            h::TextAlign::Left => TextAlign::Left,
            h::TextAlign::Center => TextAlign::Center,
            h::TextAlign::Right => TextAlign::Right,
        };
        let runs = self.runs(&inl, &style);
        Ok(para(runs, al, self.t.line_height))
    }

    /// `measure` for plugins: the size of a text, wrapped to `width` if given.
    #[cfg(feature = "plugins")]
    fn plugin_measure(&mut self, x: &crate::plugin::host::Text, width: Option<f32>) -> Result<crate::plugin::host::Extent, String> {
        let p = self.plugin_para(x)?;
        let fonts = self.fonts.ok_or("text cannot be measured here")?;
        let w = match width {
            Some(w) if w.is_finite() && w >= 0.0 => w,
            Some(w) => return Err(format!("`width` is {w}; it is a number from 0 up")),
            None => 1e6,
        };
        let (width, height) = crate::text::measure(fonts, &p, w);
        Ok(crate::plugin::host::Extent { width, height })
    }

    /// An SVG from a plugin. Unlike a deck's own pictures it may not name
    /// files: an `<image>` that refers to anything but inline data is dropped.
    #[cfg(feature = "plugins")]
    fn plugin_svg(&mut self, svg: &str) -> Result<Arc<ImageData>, String> {
        let named = std::sync::Arc::new(std::sync::Mutex::new(None::<String>));
        let seen = named.clone();
        let opt = usvg::Options {
            resources_dir: None,
            fontdb: self.fontdb.clone(),
            font_family: self.fontdb.family_name(&usvg::fontdb::Family::SansSerif).to_string(),
            languages: vec!["ja".into(), "en".into()],
            image_href_resolver: usvg::ImageHrefResolver {
                resolve_data: usvg::ImageHrefResolver::default_data_resolver(),
                resolve_string: Box::new(move |href, _| {
                    seen.lock().unwrap().get_or_insert_with(|| href.to_string());
                    None
                }),
            },
            ..Default::default()
        };
        let tree = usvg::Tree::from_data(svg.as_bytes(), &opt).map_err(|e| format!("the SVG cannot be read: {e}"))?;
        if let Some(href) = named.lock().unwrap().take() {
            return Err(format!("the SVG refers to `{href}`; a plugin's pictures may hold only inline data (`data:` URLs)"));
        }
        let sz = tree.size();
        let px = (sz.width().round().max(1.0) as u32, sz.height().round().max(1.0) as u32);
        Ok(Arc::new(ImageData { bytes: Arc::new(svg.as_bytes().to_vec()), format: ImageFormat::Svg, px, svg: Some(Arc::new(tree)) }))
    }

    fn c_fit(&mut self, _b: &Block, children: &[Block]) -> Node {
        let scales = [1.0, 0.9, 0.8, 0.7, 0.6];
        let saved = (self.scale, self.collect_ids);
        let mut cands = Vec::new();
        for (i, s) in scales.iter().enumerate() {
            self.scale = saved.0 * s;
            self.collect_ids = saved.1 && i == 0;
            let saved_t = self.t.clone();
            for v in [&mut self.t.body, &mut self.t.h1, &mut self.t.h2, &mut self.t.h3, &mut self.t.gap] {
                *v *= s;
            }
            let kids = self.blocks(children);
            self.t = saved_t;
            cands.push(Node::vstack(Role::Group, self.t.gap * s, kids));
        }
        (self.scale, self.collect_ids) = saved;
        let mut n = Node::new(Role::Group, Kind::Fit { labels: scales.iter().map(|s| format!("{:.0}% size", s * 100.0)).collect() });
        n.children = cands;
        n
    }

    fn c_canvas(&mut self, b: &Block, children: &[Block]) -> Node {
        let h = b.attrs.num("h", b.span, self.diags).unwrap_or(320.0);
        let mut n = Node::new(Role::Diagram, Kind::Canvas { h });
        for c in children {
            let BlockKind::Leaf { name, name_span, text } = &c.kind else {
                self.diags.error(c.span, format!("`::: canvas` holds `:: box`, `:: arrow` and `:: text`, not a {}", c.kind.describe()));
                continue;
            };
            let key = self.register_id(&c.attrs, c.span);
            let node = match name.as_str() {
                "box" => {
                    check_attrs(self.diags, &c.attrs, c.span, "`box`", BOX_ATTRS.0, BOX_ATTRS.1);
                    let (fill, stroke, fg) = if c.attrs.has("accent") {
                        (Some(self.t.accent), None, self.t.on_accent())
                    } else if c.attrs.has("muted") {
                        (Some(self.t.code_bg), Some((self.t.rule, 2.0)), self.t.muted)
                    } else if c.attrs.has("ghost") {
                        (None, Some((self.t.muted, 2.0)), self.t.muted)
                    } else {
                        (Some(self.t.bg), Some((self.fg, 2.0)), self.fg)
                    };
                    let k = c.attrs.num("size", c.span, self.diags).unwrap_or(1.0);
                    let st = Style { color: fg, ..self.style(FontId::SansBold, self.t.body * 0.8 * k) };
                    let runs = self.runs(text, &st);
                    let label = Node::new(Role::Label, Kind::Text(para(runs, TextAlign::Center, 1.3)));
                    let mut bx = Node::new(Role::DiagramNode, Kind::Layer { h: Align::Center, v: Align::Center }).pad(Edges::xy(24.0, 14.0));
                    bx.boxm.fill = fill;
                    bx.boxm.stroke = stroke;
                    bx.boxm.radius = if c.attrs.has("round") { 999.0 } else { 10.0 };
                    bx.children.push(label);
                    bx.frame.w = c.attrs.num("w", c.span, self.diags);
                    bx.frame.h = c.attrs.num("h", c.span, self.diags);
                    bx.place = Some(self.place_attr(&c.attrs, c.span));
                    bx
                }
                "text" => {
                    check_attrs(self.diags, &c.attrs, c.span, "`text`", TEXT_ATTRS.0, TEXT_ATTRS.1);
                    let k = c.attrs.num("size", c.span, self.diags).unwrap_or(0.8);
                    let mut st = self.style(FontId::Sans, self.t.body * k);
                    if c.attrs.has("muted") {
                        st.color = self.t.muted;
                    }
                    if c.attrs.has("accent") {
                        st.color = self.t.accent;
                    }
                    let runs = self.runs(text, &st);
                    let mut tn = Node::new(Role::Label, Kind::Text(para(runs, TextAlign::Left, 1.3)));
                    tn.frame.w = c.attrs.num("w", c.span, self.diags);
                    tn.place = Some(self.place_attr(&c.attrs, c.span));
                    tn
                }
                "arrow" | "line" => {
                    check_attrs(self.diags, &c.attrs, c.span, &format!("`{name}`"), LINE_ATTRS.0, LINE_ATTRS.1);
                    let from = self.point_attr(&c.attrs, "from", c.span);
                    let to = self.point_attr(&c.attrs, "to", c.span);
                    let (Some(from), Some(to)) = (from, to) else { continue };
                    let color = if c.attrs.has("accent") { self.t.accent } else if c.attrs.has("muted") { self.t.muted } else { self.fg };
                    let width = c.attrs.num("width", c.span, self.diags).unwrap_or(2.5);
                    Node::new(Role::Connector, Kind::Connector { from, to, color, width, head: name == "arrow" })
                }
                _ => {
                    self.diags.error(*name_span, format!("there is no canvas element `{name}`")).hint(hint_for(name, &["box", "text", "arrow", "line"]));
                    continue;
                }
            };
            n.children.push(node.span(c.span).key(key).op(appear(c.step)));
        }
        n
    }

    fn place_attr(&mut self, a: &Attrs, span: Span) -> Place {
        let sp = a.span.unwrap_or(span);
        let x = a.get("x").map(|v| self.expr(v, sp, true)).unwrap_or(Expr::num(0.0));
        let y = a.get("y").map(|v| self.expr(v, sp, false)).unwrap_or(Expr::num(0.0));
        let origin = match a.get("origin") {
            None | Some("top-left") => (Edge::Left, Edge::Top),
            Some("center") => (Edge::Cx, Edge::Cy),
            Some("top") => (Edge::Cx, Edge::Top),
            Some("left") => (Edge::Left, Edge::Cy),
            Some(v) => {
                self.diags.error(sp, format!("`origin` expects top-left, top, left or center, got `{v}`"));
                (Edge::Left, Edge::Top)
            }
        };
        Place { x, y, origin }
    }

    fn point_attr(&mut self, a: &Attrs, key: &str, span: Span) -> Option<PointRef> {
        let sp = a.span.unwrap_or(span);
        let Some(v) = a.get(key) else {
            self.diags.error(sp, format!("`{key}=` is required, e.g. `{key}=#box.right`"));
            return None;
        };
        let parsed = v.strip_prefix('#').and_then(|r| r.split_once('.')).and_then(|(id, e)| Some((id.to_string(), Edge::parse(e)?)));
        match parsed {
            Some((id, edge)) => Some(PointRef { key: id, edge, span: Some(sp) }),
            None => {
                self.diags.error(sp, format!("`{key}` expects `#id.edge`, got `{v}`")).hint("edges are left, right, top, bottom, center");
                None
            }
        }
    }

    /// `120`, `#vmm.right + 40`, `#a.cy - #b.top + 8`
    fn expr(&mut self, s: &str, span: Span, horizontal: bool) -> Expr {
        let mut terms = Vec::new();
        let mut sign = 1.0;
        let toks = s.replace('+', " + ").replace('-', " - ");
        let mut expect_term = true;
        for tok in toks.split_whitespace() {
            match tok {
                "+" if !expect_term => {
                    sign = 1.0;
                    expect_term = true;
                }
                "-" => {
                    sign = if expect_term { -sign } else { -1.0 };
                    expect_term = true;
                }
                t if expect_term => {
                    if let Ok(n) = t.parse::<f32>() {
                        terms.push((sign, Term::Num(n)));
                    } else if let Some((id, e)) = t.strip_prefix('#').and_then(|r| r.split_once('.')) {
                        match Edge::parse(e) {
                            Some(edge) if edge.horizontal() == horizontal || matches!(edge, Edge::Cx | Edge::Cy) => {
                                let edge = match (edge, horizontal) {
                                    (Edge::Cx | Edge::Cy, true) => Edge::Cx,
                                    (Edge::Cx | Edge::Cy, false) => Edge::Cy,
                                    (e, _) => e,
                                };
                                terms.push((sign, Term::Anchor(id.to_string(), edge)));
                            }
                            Some(_) => {
                                let axis = if horizontal { "x" } else { "y" };
                                self.diags.error(span, format!("`#{id}.{e}` is not a position on the {axis} axis")).hint(if horizontal { "use left, right or center for x" } else { "use top, bottom or center for y" });
                            }
                            None => {
                                self.diags.error(span, format!("unknown edge `{e}`")).hint(hint_for(e, &["left", "right", "top", "bottom", "center"]));
                            }
                        }
                    } else {
                        self.diags.error(span, format!("`{t}` is neither a number nor `#id.edge`"));
                    }
                    sign = 1.0;
                    expect_term = false;
                }
                _ => {
                    self.diags.error(span, format!("cannot read the position `{s}`")).hint("positions are sums like `#a.right + 40`");
                    break;
                }
            }
        }
        if terms.is_empty() {
            terms.push((1.0, Term::Num(0.0)));
        }
        Expr { terms, span: Some(span) }
    }
}

fn looks_like_svg(path: &str, bytes: &[u8]) -> bool {
    if path.to_ascii_lowercase().ends_with(".svg") {
        return true;
    }
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(512)]);
    let head = head.trim_start_matches('\u{feff}').trim_start();
    head.starts_with("<svg") || (head.starts_with("<?xml") && head.contains("<svg"))
}

/// draw.io exports lean on browser features that SVG renderers lack. Returns
/// the rewritten source, or `None` when nothing needed changing.
fn prepare_drawio(s: &str) -> Option<String> {
    const WARNING: &str = "Text is not SVG - cannot display";
    const BROKEN: &str = ">[Object]</text>";
    if !s.contains("light-dark(") && !s.contains(WARNING) && !s.contains(BROKEN) {
        return None;
    }
    let mut s = resolve_light_dark(s);
    // Some exports write `[Object]` as the plain-text fallback of an HTML
    // label; take the words from the HTML instead.
    let mut from = 0;
    while let Some(k) = s[from..].find(BROKEN).map(|k| k + from) {
        from = k + 1;
        let Some(fo) = s[..k].rfind("<foreignObject") else { continue };
        let Some(fo_end) = s[fo..k].find("</foreignObject>").map(|e| e + fo) else { continue };
        let words = html_text(&s[fo..fo_end]);
        if words.is_empty() {
            continue;
        }
        s.replace_range(k + 1..k + BROKEN.len() - "</text>".len(), &words);
    }
    // The footer that only renderers without HTML-in-SVG show; browsers hide it.
    while let Some(w) = s.find(WARNING) {
        let (Some(a), Some(b)) = (s[..w].rfind("<switch"), s[w..].find("</switch>")) else { break };
        s.replace_range(a..w + b + "</switch>".len(), "");
    }
    Some(s)
}

/// The text of an HTML fragment, tags dropped and line breaks made spaces.
/// Entities are kept as written: the result goes back into XML.
fn html_text(h: &str) -> String {
    let h = h.replace("<br>", " ").replace("<br/>", " ").replace("<br />", " ");
    let mut out = String::new();
    let mut in_tag = false;
    for c in h.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// CSS `light-dark(a, b)` (draw.io exports use it) is not SVG; slides are a
/// light scheme, so keep `a`.
fn resolve_light_dark(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("light-dark(") {
        out.push_str(&rest[..i]);
        let args = &rest[i + "light-dark(".len()..];
        let (mut depth, mut comma, mut end) = (0, None, None);
        for (k, c) in args.char_indices() {
            match c {
                '(' => depth += 1,
                ')' if depth == 0 => {
                    end = Some(k);
                    break;
                }
                ')' => depth -= 1,
                ',' if depth == 0 && comma.is_none() => comma = Some(k),
                _ => {}
            }
        }
        match (comma, end) {
            (Some(c), Some(e)) => {
                out.push_str(args[..c].trim());
                rest = &args[e + 1..];
            }
            _ => {
                out.push_str("light-dark(");
                rest = args;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Named font families used by text in an SVG (generic families excluded).
fn svg_families(g: &usvg::Group, out: &mut Vec<String>) {
    for n in g.children() {
        match n {
            usvg::Node::Group(c) => svg_families(c, out),
            usvg::Node::Text(t) => {
                for ch in t.chunks() {
                    for sp in ch.spans() {
                        for fam in sp.font().families() {
                            if let usvg::FontFamily::Named(name) = fam {
                                if !out.contains(name) {
                                    out.push(name.clone());
                                }
                            }
                        }
                    }
                }
            }
            _ => {}
        }
        n.subroots(|sub| svg_families(sub, out));
    }
}

fn bold(f: FontId) -> FontId {
    match f {
        FontId::Sans | FontId::SansBold => FontId::SansBold,
        FontId::Mono | FontId::MonoBold => FontId::MonoBold,
        FontId::Math => FontId::Math,
        FontId::Serif | FontId::SerifBold => FontId::SerifBold,
    }
}

/// Headings break at phrase boundaries and into lines of similar length.
fn balanced(mut n: Node) -> Node {
    if let Kind::Text(p) = &mut n.kind {
        p.balance = true;
    }
    n
}

fn empty() -> Node {
    Node::vstack(Role::Group, 0.0, vec![])
}

/// A block written inside a plugin's component, as the plugin reads it.
#[cfg(feature = "plugins")]
fn block_info(b: &Block) -> crate::plugin::host::Block {
    use crate::sem::plain_text;
    let join = |v: Vec<String>| v.join("\n");
    let (kind, name, text) = match &b.kind {
        BlockKind::Heading { text, .. } => ("heading", None, plain_text(text)),
        BlockKind::Paragraph(t) => ("paragraph", None, plain_text(t)),
        BlockKind::List { items, .. } => ("list", None, join(items.iter().map(|i| plain_text(&i.content)).collect())),
        BlockKind::Code { lang, lines, .. } => ("code", lang.clone(), lines.join("\n")),
        BlockKind::Figure { path, .. } => ("figure", None, path.clone()),
        BlockKind::Table { rows, .. } => ("table", None, join(rows.iter().map(|r| r.cells.iter().map(plain_text).collect::<Vec<_>>().join("\t")).collect())),
        BlockKind::Quote(c) => ("quote", None, join(c.iter().map(|b| block_info(b).text).collect())),
        BlockKind::Rule => ("rule", None, String::new()),
        BlockKind::Math { tex } => ("formula", None, tex.clone()),
        BlockKind::Container { name, children, .. } => ("component", Some(name.clone()), join(children.iter().map(|b| block_info(b).text).collect())),
        BlockKind::Leaf { name, text, .. } => ("element", Some(name.clone()), plain_text(text)),
    };
    crate::plugin::host::Block { kind: kind.to_string(), name, text }
}

pub fn para(runs: Vec<Run>, align: TextAlign, line_height: f32) -> Para {
    Para { runs, align, line_height, wrap: true, balance: false }
}

fn appear(step: Option<u32>) -> Timeline {
    Timeline::appear_at(step.unwrap_or(0))
}

pub fn check_attrs(diags: &mut Diags, a: &Attrs, span: Span, what: &str, flags: &[&str], keys: &[&str]) {
    let sp = a.span.unwrap_or(span);
    let all_flags: Vec<&str> = COMMON_FLAGS.iter().chain(flags).copied().collect();
    let all_keys: Vec<&str> = COMMON_KEYS.iter().chain(keys).copied().collect();
    for f in &a.flags {
        if !all_flags.contains(&f.as_str()) {
            diags.error(sp, format!("{what} has no flag `.{f}`")).hint(hint_for(f, &all_flags));
        }
    }
    for (k, _) in &a.kv {
        if !all_keys.contains(&k.as_str()) {
            diags.error(sp, format!("{what} has no attribute `{k}`")).hint(hint_for(k, &all_keys));
        }
    }
}

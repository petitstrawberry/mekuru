//! Semantic IR: what the author wrote, as typed data.
//!
//! Nothing here knows about positions on the canvas. The deck language does no
//! computation, so this tree is a direct, inspectable image of the source.

use crate::source::{Diags, Span};

#[derive(Debug, Default)]
pub struct Deck {
    pub config: Vec<ConfigEntry>,
    pub slides: Vec<Slide>,
}

#[derive(Debug)]
pub struct ConfigEntry {
    pub key: String,
    pub value: String,
    pub span: Span,
}

#[derive(Debug)]
pub struct Slide {
    pub layout: Option<(String, Span)>,
    pub attrs: Attrs,
    pub blocks: Vec<Block>,
    pub notes: String,
    pub span: Span,
    /// Number of steps after the initial state; the slide has `steps + 1` frames.
    pub steps: u32,
    /// References cited on this slide, by number: shown at its foot.
    pub refs: Vec<(usize, Inlines)>,
}

#[derive(Debug, Default, Clone)]
pub struct Attrs {
    pub id: Option<String>,
    pub flags: Vec<String>,
    pub kv: Vec<(String, String)>,
    pub span: Option<Span>,
}

impl Attrs {
    pub fn has(&self, flag: &str) -> bool {
        self.flags.iter().any(|f| f == flag)
    }
    pub fn get(&self, key: &str) -> Option<&str> {
        self.kv.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }
    pub fn num(&self, key: &str, span: Span, diags: &mut Diags) -> Option<f32> {
        let v = self.get(key)?;
        match v.parse::<f32>() {
            Ok(n) if n.is_finite() => Some(n),
            _ => {
                diags.error(self.span.unwrap_or(span), format!("`{key}` expects a number, got `{v}`"));
                None
            }
        }
    }
}

#[derive(Debug)]
pub struct Block {
    pub kind: BlockKind,
    pub attrs: Attrs,
    pub span: Span,
    /// Step at which this block appears (`None` = from the start).
    pub step: Option<u32>,
}

#[derive(Debug)]
pub enum BlockKind {
    Heading { level: u8, text: Inlines },
    Paragraph(Inlines),
    List { ordered: bool, items: Vec<ListItem> },
    Code { lang: Option<String>, lines: Vec<String>, line_spans: Vec<Span>, highlights: Vec<Highlight> },
    Figure { path: String, alt: String },
    /// A pipe table. `rows[0]` is the header row.
    Table { aligns: Vec<ColAlign>, rows: Vec<TableRow> },
    Quote(Vec<Block>),
    Rule,
    /// `::: name {attrs}` ... `:::`
    Container { name: String, name_span: Span, children: Vec<Block> },
    /// `$$ ... $$` on lines of its own.
    Math { tex: String },
    /// `:: name {attrs} text`
    Leaf { name: String, name_span: Span, text: Inlines },
}

impl BlockKind {
    pub fn describe(&self) -> &'static str {
        match self {
            BlockKind::Heading { .. } => "heading",
            BlockKind::Paragraph(_) => "paragraph",
            BlockKind::List { .. } => "list",
            BlockKind::Code { .. } => "code block",
            BlockKind::Figure { .. } => "figure",
            BlockKind::Table { .. } => "table",
            BlockKind::Quote(_) => "quote",
            BlockKind::Rule => "rule",
            BlockKind::Math { .. } => "formula",
            BlockKind::Container { .. } => "block",
            BlockKind::Leaf { .. } => "element",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ColAlign {
    Default,
    Left,
    Center,
    Right,
}

#[derive(Debug)]
pub struct TableRow {
    pub cells: Vec<Inlines>,
    pub attrs: Attrs,
    pub span: Span,
    pub step: Option<u32>,
}

/// From `step` onward, only `lines` (1-based) are emphasised.
#[derive(Debug, Clone)]
pub struct Highlight {
    pub step: u32,
    pub lines: Vec<usize>,
}

#[derive(Debug)]
pub struct ListItem {
    pub content: Inlines,
    pub children: Vec<Block>,
    pub attrs: Attrs,
    pub span: Span,
    pub step: Option<u32>,
}

pub type Inlines = Vec<Inline>;

#[derive(Debug, Clone)]
pub enum Inline {
    Text(String),
    Strong(Inlines),
    Emph(Inlines),
    /// `~~...~~`: struck through.
    Strike(Inlines),
    Code(String),
    Span(Inlines, Attrs),
    Link(Inlines, String),
    /// `$...$`, or `$$...$$` for display style.
    Math { tex: String, display: bool },
    /// `[^label]`, or several at once: `[^a,b]`.
    Ref(Vec<Cite>),
    /// The end of a source line inside a paragraph. It breaks the line
    /// there unless the deck says `breaks: false`; then it is this text
    /// instead (a space, or nothing between Japanese).
    SoftBreak(String),
    /// A line that ends in two spaces, or `<br>`: always a break.
    HardBreak,
}

/// One label of a citation; `num` is its deck-wide number (0 if undefined).
#[derive(Debug, Clone)]
pub struct Cite {
    pub label: String,
    pub span: Span,
    pub num: usize,
}

/// A citation as it is shown: its numbers in order, three or more in a row
/// as a range, as in `[1-3,5]`; `?` for those not defined.
pub fn cite_text(cites: &[Cite]) -> String {
    let mut nums: Vec<usize> = cites.iter().map(|c| c.num).filter(|&n| n > 0).collect();
    nums.sort();
    nums.dedup();
    let mut parts = Vec::new();
    let mut i = 0;
    while i < nums.len() {
        let mut j = i;
        while j + 1 < nums.len() && nums[j + 1] == nums[j] + 1 {
            j += 1;
        }
        if j >= i + 2 {
            parts.push(format!("{}-{}", nums[i], nums[j]));
        } else {
            parts.extend(nums[i..=j].iter().map(|n| n.to_string()));
        }
        i = j + 1;
    }
    parts.extend(cites.iter().filter(|c| c.num == 0).map(|_| "?".to_string()));
    format!("[{}]", parts.join(","))
}

pub fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3000..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF)
}

pub fn plain_text(inl: &Inlines) -> String {
    let mut s = String::new();
    fn go(inl: &[Inline], s: &mut String) {
        for (k, i) in inl.iter().enumerate() {
            match i {
                Inline::Text(t) | Inline::Code(t) => s.push_str(t),
                Inline::Math { tex, .. } => s.push_str(tex),
                Inline::Ref(cites) => s.push_str(&cite_text(cites)),
                Inline::SoftBreak(joined) => s.push_str(joined),
                Inline::HardBreak => {
                    // On one line it is a space, and in Japanese nothing.
                    let mut next = String::new();
                    go(&inl[k + 1..], &mut next);
                    let cjk = |c: Option<char>| c.is_some_and(is_cjk);
                    if !cjk(s.chars().last()) && !cjk(next.chars().next()) && !s.ends_with(' ') {
                        s.push(' ');
                    }
                }
                Inline::Strong(c) | Inline::Emph(c) | Inline::Strike(c) | Inline::Span(c, _) | Inline::Link(c, _) => go(c, s),
            }
        }
    }
    go(inl, &mut s);
    s
}

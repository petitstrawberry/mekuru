//! Surface syntax → Semantic IR.
//!
//! The syntax is Markdown plus exactly three extension forms that are
//! meaningless in plain Markdown:
//!
//!   {#id .flag key=value}      attributes, written after a block or a `[span]`
//!   ::: name {attrs} ... :::   a block component (`:: name {attrs} text` is its one-line form)
//!   --- name {attrs}           a slide break that names the slide's layout
//!
//! Four Markdown features are deliberately rejected because they make the
//! source ambiguous: setext headings, `---` as a thematic break, indented code
//! blocks and raw HTML. Each produces a diagnostic instead of a guess.

use crate::sem::*;
use crate::source::{Diags, SourceFile, Span};

#[derive(Clone, Copy)]
struct Line<'a> {
    text: &'a str,
    off: usize,
}

impl<'a> Line<'a> {
    fn trimmed(&self) -> &'a str {
        self.text.trim()
    }
    fn indent(&self) -> usize {
        self.text.len() - self.text.trim_start_matches(' ').len()
    }
    fn is_blank(&self) -> bool {
        self.text.trim().is_empty()
    }
    fn span(&self) -> Span {
        Span::new(self.off, self.off + self.text.len())
    }
    /// Drop `n` leading spaces (fewer if the line has fewer).
    fn dedent(&self, n: usize) -> Line<'a> {
        let k = self.indent().min(n);
        Line { text: &self.text[k..], off: self.off + k }
    }
}

/// The lines without those of `<!-- ... -->` comments, from line `from` on
/// and outside code. A comment may run over many lines, slide breaks
/// included: whatever is in it is not part of the deck. One with text after
/// it on its line is left for the inline parser.
fn without_comments<'a>(lines: Vec<Line<'a>>, from: usize, diags: &mut Diags) -> Vec<Line<'a>> {
    let mut out = Vec::with_capacity(lines.len());
    let mut fence: Option<(char, usize)> = None;
    let mut i = 0;
    while i < lines.len() {
        let l = lines[i];
        let t = l.trimmed();
        if i < from {
            out.push(l);
        } else if let Some(f) = fence_open(t) {
            match fence {
                None => fence = Some(f),
                Some((c, n)) if f.0 == c && f.1 >= n && t.trim_start_matches(c).trim().is_empty() => fence = None,
                _ => {}
            }
            out.push(l);
        } else if fence.is_none() && t.starts_with("<!--") {
            match t[4..].find("-->") {
                Some(end) if !t[4 + end + 3..].trim().is_empty() => out.push(l),
                Some(_) => {}
                None => match lines[i + 1..].iter().position(|l| l.text.contains("-->")) {
                    Some(k) => i += k + 1,
                    None => {
                        diags.error(l.span(), "this comment is never closed").hint("close it with `-->`");
                        i = lines.len();
                    }
                },
            }
        } else {
            out.push(l);
        }
        i += 1;
    }
    out
}

pub fn parse(src: &SourceFile, diags: &mut Diags) -> Deck {
    let mut lines = Vec::new();
    let mut off = 0;
    for raw in src.text.split_inclusive('\n') {
        let text = raw.trim_end_matches(['\n', '\r']);
        lines.push(Line { text, off });
        off += raw.len();
    }

    let mut deck = Deck::default();
    let mut i = 0;

    // Front matter: only when the very first line is `---`.
    if lines.first().map_or(false, |l| l.text.trim_end() == "---") {
        match lines[1..].iter().position(|l| l.text.trim_end() == "---") {
            Some(end) => {
                for l in &lines[1..end + 1] {
                    if l.is_blank() || l.trimmed().starts_with("//") || l.trimmed().starts_with('#') {
                        continue;
                    }
                    match l.text.split_once(':') {
                        Some((k, v)) => deck.config.push(ConfigEntry {
                            key: k.trim().to_string(),
                            value: unquote(v.trim()).to_string(),
                            span: l.span(),
                        }),
                        None => {
                            diags.error(l.span(), "expected `key: value` in the deck settings");
                        }
                    }
                }
                i = end + 2;
            }
            None => {
                diags
                    .error(lines[0].span(), "deck settings are opened with `---` but never closed")
                    .hint("close the settings with a second `---` line");
                return deck;
            }
        }
    }

    let lines = without_comments(lines, i, diags);

    // Split into slides at `--- name {attrs}` lines that sit outside code fences.
    let mut start = i;
    let mut head: Option<(Option<(String, Span)>, Attrs, Span)> = None;
    let mut fence: Option<(char, usize)> = None;
    let mut pending: Vec<(usize, usize, Option<(String, Span)>, Attrs, Span)> = Vec::new();
    let mut first = true;
    while i <= lines.len() {
        let at_end = i == lines.len();
        let mut brk = None;
        if !at_end {
            let l = lines[i];
            if let Some(f) = fence_open(l.trimmed()) {
                match fence {
                    None => fence = Some(f),
                    Some((c, n)) if f.0 == c && f.1 >= n && l.trimmed().trim_start_matches(c).trim().is_empty() => fence = None,
                    _ => {}
                }
            } else if fence.is_none() {
                brk = slide_break(l, diags);
                if brk.is_some() && i > start && !lines[i - 1].is_blank() && is_text_line(lines[i - 1].trimmed()) {
                    diags
                        .warn(l.span(), "`---` is always a slide break here, not a heading underline")
                        .hint("mekuru does not support setext headings; write `## Title` instead, and leave a blank line before `---` to silence this");
                }
            }
        }
        if at_end || brk.is_some() {
            if !(first && i == start && head.is_none()) || at_end {
                let (layout, attrs, sp) = head.take().unwrap_or((None, Attrs::default(), Span::new(lines.get(start).map_or(0, |l| l.off), lines.get(start).map_or(0, |l| l.off))));
                pending.push((start, i, layout, attrs, sp));
            }
            first = false;
            if let Some(b) = brk {
                head = Some(b);
                start = i + 1;
            }
        }
        i += 1;
    }
    if fence.is_some() {
        diags.error(None, "a code fence is never closed").hint("add a closing ``` line");
    }

    let mut defs: Vec<RefDef> = Vec::new();
    for (s, e, layout, attrs, sp) in pending {
        let body = take_ref_defs(&lines[s..e.min(lines.len())], &mut defs, src, diags);
        let body = &body[..];
        // A slide made only of blank lines at the very start (e.g. the deck begins
        // with `--- title`) is not a slide.
        if body.iter().all(|l| l.is_blank()) && layout.is_none() && attrs.span.is_none() {
            continue;
        }
        let mut blocks = parse_blocks(body, diags, Ctx::Slide);
        let mut notes = String::new();
        blocks.retain(|b| match &b.kind {
            BlockKind::Container { name, children, .. } if name == "notes" => {
                for c in children {
                    if !notes.is_empty() {
                        notes.push('\n');
                    }
                    notes.push_str(&block_plain(c));
                }
                false
            }
            _ => true,
        });
        let end = body.last().map_or(sp.end, |l| l.off + l.text.len());
        let mut slide = Slide { layout, attrs, blocks, notes, span: Span::new(sp.start, end.max(sp.end)), steps: 0, refs: Vec::new() };
        assign_steps(&mut slide, diags);
        deck.slides.push(slide);
    }
    number_refs(&mut deck, defs, diags);
    deck
}

// ---------------------------------------------------------------------------
// References
//
// `[^label]` cites, `[^a,b]` several at once; `[^label]: text` on a line of its
// own defines, anywhere in the deck. Numbers follow the order of first citation across the deck, and
// every slide that cites a reference lists it at its foot.

struct RefDef {
    label: String,
    text: Inlines,
    span: Span,
    used: bool,
}

/// `[^label]: text` → (label, offset of text, text)
pub(crate) fn ref_def_line(t: &str) -> Option<(&str, usize, &str)> {
    let rest = t.strip_prefix("[^")?;
    let close = rest.find("]:")?;
    let label = &rest[..close];
    if label.is_empty() || label.contains(char::is_whitespace) || label.contains(']') {
        return None;
    }
    let after = &rest[close + 2..];
    let lead = after.len() - after.trim_start().len();
    Some((label, 2 + close + 2 + lead, after.trim()))
}

/// Takes definition lines out of a slide's lines (outside code fences),
/// leaving blank lines in their place.
fn take_ref_defs<'a>(lines: &[Line<'a>], defs: &mut Vec<RefDef>, src: &SourceFile, diags: &mut Diags) -> Vec<Line<'a>> {
    let mut out = Vec::with_capacity(lines.len());
    let mut fence: Option<(char, usize)> = None;
    for &l in lines {
        let t = l.trimmed();
        if let Some((c, n)) = fence {
            if t.starts_with(c) && t.chars().take_while(|&x| x == c).count() >= n && t.trim_start_matches(c).trim().is_empty() {
                fence = None;
            }
        } else if let Some(f) = fence_open(t) {
            fence = Some(f);
        } else if let Some((label, at, text)) = ref_def_line(t) {
            let toff = l.off + (l.text.len() - t.len()) + at;
            let text = parse_inlines(text, toff, diags);
            if label.contains(',') {
                diags.error(l.span(), format!("the label `{label}` has a comma")).hint("`[^a,b]` cites `a` and `b`; give each a definition of its own");
            } else if let Some(prev) = defs.iter().find(|d| d.label == label) {
                let first = src.line_of(prev.span.start);
                diags.error(l.span(), format!("reference `{label}` is defined twice")).hint(format!("the first definition is on line {}", first + 1));
            } else {
                defs.push(RefDef { label: label.to_string(), text, span: l.span(), used: false });
            }
            out.push(Line { text: "", off: l.off });
            continue;
        }
        out.push(l);
    }
    out
}

fn number_refs(deck: &mut Deck, mut defs: Vec<RefDef>, diags: &mut Diags) {
    let mut order: Vec<usize> = Vec::new(); // number - 1 → index into defs
    for slide in &mut deck.slides {
        let mut here: Vec<usize> = Vec::new();
        let mut visit = |i: &mut Inline| {
            let Inline::Ref(cites) = i else { return };
            for Cite { label, span, num } in cites {
                match defs.iter().position(|d| d.label == *label) {
                    Some(k) => {
                        defs[k].used = true;
                        let n = match order.iter().position(|&x| x == k) {
                            Some(p) => p + 1,
                            None => {
                                order.push(k);
                                order.len()
                            }
                        };
                        *num = n;
                        if !here.contains(&n) {
                            here.push(n);
                        }
                    }
                    None => {
                        let names: Vec<&str> = defs.iter().map(|d| d.label.as_str()).collect();
                        let d = diags.error(*span, format!("reference `{label}` is not defined"));
                        match crate::source::closest(label, &names) {
                            Some(c) => d.hint(format!("did you mean `{c}`?")),
                            None => d.hint(format!("add a line `[^{label}]: text` anywhere in the deck")),
                        };
                    }
                }
            }
        };
        for b in &mut slide.blocks {
            walk_block(b, &mut visit);
        }
        here.sort();
        slide.refs = here.into_iter().map(|n| (n, defs[order[n - 1]].text.clone())).collect();
    }
    for d in defs.iter().filter(|d| !d.used) {
        diags.warn(d.span, format!("reference `{}` is never cited", d.label)).hint(format!("cite it with `[^{}]`", d.label));
    }
}

fn walk_block(b: &mut Block, f: &mut impl FnMut(&mut Inline)) {
    match &mut b.kind {
        BlockKind::Heading { text, .. } | BlockKind::Paragraph(text) | BlockKind::Leaf { text, .. } => walk_inlines(text, f),
        BlockKind::List { items, .. } => {
            for it in items {
                walk_inlines(&mut it.content, f);
                for c in &mut it.children {
                    walk_block(c, f);
                }
            }
        }
        BlockKind::Table { rows, .. } => {
            for r in rows {
                for c in &mut r.cells {
                    walk_inlines(c, f);
                }
            }
        }
        BlockKind::Quote(c) | BlockKind::Container { children: c, .. } => {
            for b in c {
                walk_block(b, f);
            }
        }
        BlockKind::Code { .. } | BlockKind::Figure { .. } | BlockKind::Rule | BlockKind::Math { .. } => {}
    }
}

fn walk_inlines(inl: &mut Inlines, f: &mut impl FnMut(&mut Inline)) {
    for i in inl {
        match i {
            Inline::Strong(c) | Inline::Emph(c) | Inline::Strike(c) | Inline::Span(c, _) | Inline::Link(c, _) => walk_inlines(c, f),
            _ => f(i),
        }
    }
}

fn unquote(s: &str) -> &str {
    s.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(s)
}

fn is_text_line(t: &str) -> bool {
    !(t.starts_with('#') || t.starts_with(":::") || t.starts_with("```") || t.starts_with('-') || t.starts_with('>') || t.starts_with("![") || t.starts_with("::"))
}

/// `--- name {attrs}`
fn slide_break(l: Line, diags: &mut Diags) -> Option<(Option<(String, Span)>, Attrs, Span)> {
    let t = l.text.trim_end();
    let rest = t.strip_prefix("---")?;
    if !(rest.is_empty() || rest.starts_with(' ')) {
        return None;
    }
    let rest_off = l.off + 3;
    let (body, attrs) = split_trailing_attrs(rest, rest_off, diags);
    let name = body.trim();
    let layout = if name.is_empty() {
        None
    } else {
        if !name.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
            return None; // `--- some prose` is not a break; leave it as text.
        }
        let s = rest_off + body.find(name).unwrap_or(0);
        Some((name.to_string(), Span::new(s, s + name.len())))
    };
    Some((layout, attrs.unwrap_or_default(), l.span()))
}

pub(crate) fn fence_open(t: &str) -> Option<(char, usize)> {
    let c = t.chars().next()?;
    if c != '`' && c != '~' {
        return None;
    }
    let n = t.chars().take_while(|&x| x == c).count();
    (n >= 3).then_some((c, n))
}

#[derive(Clone, Copy, PartialEq)]
enum Ctx {
    Slide,
    Nested,
}

fn parse_blocks(lines: &[Line], diags: &mut Diags, ctx: Ctx) -> Vec<Block> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut after_blank = true;
    while i < lines.len() {
        let l = lines[i];
        if l.is_blank() {
            i += 1;
            after_blank = true;
            continue;
        }
        let t = l.trimmed();
        let lt = l.dedent(usize::MAX);

        if ctx == Ctx::Slide && after_blank && l.indent() >= 4 && !matches!(out.last(), Some(Block { kind: BlockKind::List { .. }, .. })) {
            diags
                .warn(l.span(), "indentation never makes a code block in mekuru; this is read as a paragraph")
                .hint("use a ``` fence for code");
        }
        after_blank = false;

        // Raw HTML
        if br_tag(t).is_none() && t.starts_with('<') && t[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/') {
            diags.error(l.span(), "raw HTML is not accepted").hint("HTML would only work in the HTML output; use a component or `::: ` block instead");
            i = skip_html(lines, i);
            continue;
        }

        // Heading
        if let Some(level) = heading_level(t) {
            let raw = &lt.text[level as usize..];
            let content_off = lt.off + level as usize;
            let (body, attrs) = split_trailing_attrs(raw, content_off, diags);
            let lead = body.len() - body.trim_start().len();
            let text = parse_inlines(body.trim(), content_off + lead, diags);
            out.push(Block { kind: BlockKind::Heading { level, text }, attrs: attrs.unwrap_or_default(), span: l.span(), step: None });
            i += 1;
            continue;
        }

        // Fenced code
        if let Some((c, n)) = fence_open(t) {
            let info_raw = &lt.text[n..];
            let (info, attrs) = split_trailing_attrs(info_raw, lt.off + n, diags);
            let lang = info.trim();
            let mut body = Vec::new();
            let mut line_spans = Vec::new();
            let mut j = i + 1;
            let mut closed = false;
            while j < lines.len() {
                let lj = lines[j].trimmed();
                if lj.starts_with(c) && lj.chars().take_while(|&x| x == c).count() >= n && lj.trim_start_matches(c).trim().is_empty() {
                    closed = true;
                    break;
                }
                let d = lines[j].dedent(l.indent());
                body.push(d.text.to_string());
                line_spans.push(d.span());
                j += 1;
            }
            if !closed {
                diags.error(l.span(), "this code fence is never closed");
            }
            let span = Span::new(l.off, lines[j.min(lines.len() - 1)].span().end);
            out.push(Block {
                kind: BlockKind::Code { lang: (!lang.is_empty()).then(|| lang.to_string()), lines: body, line_spans, highlights: vec![] },
                attrs: attrs.unwrap_or_default(),
                span,
                step: None,
            });
            i = j + 1;
            continue;
        }

        // Container `::: name {attrs}`
        if t.starts_with(":::") {
            let colons = t.chars().take_while(|&c| c == ':').count();
            let rest = &lt.text[colons..];
            if rest.trim().is_empty() {
                diags.error(l.span(), "this `:::` closes nothing").hint("a block is opened with `::: name`");
                i += 1;
                continue;
            }
            let (body, attrs) = split_trailing_attrs(rest, lt.off + colons, diags);
            let name = body.trim().to_string();
            let name_start = lt.off + colons + body.find(name.as_str()).unwrap_or(0);
            // find the matching close, counting nested openers
            let mut depth = 1;
            let mut j = i + 1;
            let mut in_fence: Option<(char, usize)> = None;
            while j < lines.len() {
                let tj = lines[j].trimmed();
                if let Some(f) = fence_open(tj) {
                    match in_fence {
                        None => in_fence = Some(f),
                        Some((c, n)) if f.0 == c && f.1 >= n && tj.trim_start_matches(c).trim().is_empty() => in_fence = None,
                        _ => {}
                    }
                } else if in_fence.is_none() && tj.starts_with(":::") {
                    if tj.trim_start_matches(':').trim().is_empty() {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        depth += 1;
                    }
                }
                j += 1;
            }
            if depth != 0 {
                diags.error(Span::new(name_start, name_start + name.len()), format!("`::: {name}` is never closed")).hint("close it with a `:::` line");
            }
            let children = parse_blocks(&lines[i + 1..j.min(lines.len())], diags, Ctx::Nested);
            let span = Span::new(l.off, lines[j.min(lines.len() - 1)].span().end);
            out.push(Block {
                kind: BlockKind::Container { name: name.clone(), name_span: Span::new(name_start, name_start + name.len()), children },
                attrs: attrs.unwrap_or_default(),
                span,
                step: None,
            });
            i = j + 1;
            continue;
        }

        // Leaf `:: name {attrs} text`
        if let Some(rest) = t.strip_prefix(":: ") {
            let rest_off = lt.off + 3;
            let name_len = rest.find(|c: char| c == ' ' || c == '{').unwrap_or(rest.len());
            let name = rest[..name_len].to_string();
            let after = &rest[name_len..];
            let (attrs, text_part, text_off) = leading_attrs(after, rest_off + name_len, diags);
            let lead = text_part.len() - text_part.trim_start().len();
            let text = parse_inlines(text_part.trim(), text_off + lead, diags);
            out.push(Block {
                kind: BlockKind::Leaf { name, name_span: Span::new(rest_off, rest_off + name_len), text },
                attrs,
                span: l.span(),
                step: None,
            });
            i += 1;
            continue;
        }

        // Table: a row of cells over a `|---|:--:|` delimiter row
        if t.contains('|') && i + 1 < lines.len() && delimiter_row(lines[i + 1].trimmed()).is_some() {
            let (block, next) = parse_table(lines, i, diags);
            out.push(block);
            i = next;
            continue;
        }

        // Quote
        if t.starts_with('>') {
            let mut inner = Vec::new();
            let mut j = i;
            while j < lines.len() && lines[j].trimmed().starts_with('>') {
                let lj = lines[j].dedent(usize::MAX);
                let k = if lj.text.starts_with("> ") { 2 } else { 1 };
                inner.push(Line { text: &lj.text[k..], off: lj.off + k });
                j += 1;
            }
            let children = parse_blocks(&inner, diags, Ctx::Nested);
            out.push(Block { kind: BlockKind::Quote(children), attrs: Attrs::default(), span: Span::new(l.off, lines[j - 1].span().end), step: None });
            i = j;
            continue;
        }

        // List
        if list_marker(t).is_some() {
            let (block, next) = parse_list(lines, i, diags);
            out.push(block);
            i = next;
            continue;
        }

        // Thematic break (`---` is never one; it is always a slide break)
        if (t.starts_with("***") && t.chars().all(|c| c == '*' || c == ' ')) || (t.starts_with("___") && t.chars().all(|c| c == '_' || c == ' ')) {
            out.push(Block { kind: BlockKind::Rule, attrs: Attrs::default(), span: l.span(), step: None });
            i += 1;
            continue;
        }

        // Figure: a line holding only an image
        if t.starts_with("![") {
            if let Some((alt, path, rest_at)) = image_syntax(t) {
                let after = &t[rest_at..];
                let base = lt.off + rest_at;
                let (body, attrs) = if after.trim().is_empty() {
                    ("", None)
                } else if after.starts_with('{') {
                    let (a, rest, _) = leading_attrs(after, base, diags);
                    (rest, Some(a))
                } else {
                    (after, None)
                };
                if body.trim().is_empty() {
                    out.push(Block {
                        kind: BlockKind::Figure { path: path.to_string(), alt: alt.to_string() },
                        attrs: attrs.unwrap_or_default(),
                        span: l.span(),
                        step: None,
                    });
                    i += 1;
                    continue;
                }
            }
        }

        // Display math: `$$` ... `$$`, possibly over several lines.
        if t.starts_with("$$") {
            let mut tex = String::new();
            // (offset in `tex`, offset in the source) for each line, to point errors into the deck.
            let mut segs: Vec<(usize, usize)> = Vec::new();
            let mut j = i;
            let (mut seg, mut seg_off) = (&lt.text[2..], lt.off + 2);
            let mut closed = None;
            loop {
                segs.push((tex.len(), seg_off));
                if let Some(e) = seg.find("$$") {
                    tex.push_str(&seg[..e]);
                    closed = Some((&seg[e + 2..], seg_off + e + 2));
                    break;
                }
                tex.push_str(seg);
                tex.push('\n');
                j += 1;
                if j >= lines.len() || lines[j].is_blank() {
                    break;
                }
                (seg, seg_off) = (lines[j].text, lines[j].off);
            }
            let Some((after, after_off)) = closed else {
                diags.error(l.span(), "`$$` is never closed").hint("end the formula with `$$`; a blank line before it ends the formula");
                i = j;
                continue;
            };
            let (rest, attrs) = split_trailing_attrs(after, after_off, diags);
            if !rest.trim().is_empty() {
                diags.error(Span::new(after_off, after_off + after.len()), "text after the closing `$$`").hint("put a display formula on lines of its own, or use `$...$` inside the text");
            }
            let at = |p: usize| segs.iter().rev().find(|s| s.0 <= p).map_or(lt.off, |s| s.1 + (p - s.0));
            if let Err(e) = crate::math::check(&tex) {
                diags.error(Span::new(at(e.at.start), at(e.at.end.max(e.at.start))), format!("math: {}", e.msg));
            }
            out.push(Block {
                kind: BlockKind::Math { tex: tex.trim().to_string() },
                attrs: attrs.unwrap_or_default(),
                span: Span::new(l.off, lines[j].span().end),
                step: None,
            });
            i = j + 1;
            continue;
        }

        // Paragraph
        let mut j = i;
        let mut parts: Vec<Line> = Vec::new();
        while j < lines.len() {
            let lj = lines[j];
            if lj.is_blank() {
                break;
            }
            let tj = lj.trimmed();
            if j > i && starts_block(tj) {
                break;
            }
            if j > i && tj.chars().all(|c| c == '=') && tj.len() >= 2 {
                diags
                    .error(lj.span(), "setext headings (text underlined with `===`) are not supported")
                    .hint("write `# Title` instead");
                j += 1;
                break;
            }
            parts.push(lj.dedent(usize::MAX));
            j += 1;
        }
        let last = parts.len() - 1;
        let (tail, attrs) = split_trailing_attrs(parts[last].text, parts[last].off, diags);
        let mut text = Inlines::new();
        for (k, p) in parts.iter().enumerate() {
            let s = if k == last { tail.trim_end() } else { p.text.trim_end() };
            let (s, hard) = if k == last { (s, false) } else { hard_break(p.text) };
            let inl = parse_inlines(s, p.off, diags);
            if k > 0 {
                join_soft_break(&mut text, &inl);
            }
            text.extend(inl);
            if hard {
                text.push(Inline::HardBreak);
            }
        }
        out.push(Block { kind: BlockKind::Paragraph(text), attrs: attrs.unwrap_or_default(), span: Span::new(l.off, lines[j - 1].span().end), step: None });
        i = j;
    }
    out
}

/// `|---|:--|:-:|--:|` → column alignments.
fn delimiter_row(t: &str) -> Option<Vec<ColAlign>> {
    if !t.contains('-') || !t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' ' | '\t')) {
        return None;
    }
    let inner = t.trim().trim_start_matches('|').trim_end_matches('|');
    let mut out = Vec::new();
    for c in inner.split('|') {
        let c = c.trim();
        let body = c.trim_start_matches(':').trim_end_matches(':');
        if body.is_empty() || !body.chars().all(|x| x == '-') {
            return None;
        }
        out.push(match (c.starts_with(':'), c.ends_with(':')) {
            (true, true) => ColAlign::Center,
            (true, false) => ColAlign::Left,
            (false, true) => ColAlign::Right,
            _ => ColAlign::Default,
        });
    }
    Some(out)
}

/// Split a table row into (cell text, offset) pairs. `\|` and pipes inside
/// code spans do not split.
fn split_cells(l: Line<'_>) -> Vec<(&str, usize)> {
    let t = l.text;
    let b = t.as_bytes();
    let mut s = t.len() - t.trim_start().len();
    let mut end = t.trim_end().len();
    if b.get(s) == Some(&b'|') {
        s += 1;
    }
    if end > s && b[end - 1] == b'|' && (end < 2 || b[end - 2] != b'\\') {
        end -= 1;
    }
    let mut out = Vec::new();
    let mut start = s;
    let mut i = s;
    let mut code = 0usize;
    while i < end {
        match b[i] {
            b'\\' => i += 1,
            b'`' => {
                let n = t[i..end].bytes().take_while(|&x| x == b'`').count();
                if code == 0 {
                    code = n;
                } else if code == n {
                    code = 0;
                }
                i += n - 1;
            }
            b'|' if code == 0 => {
                out.push((&t[start..i], l.off + start));
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    out.push((&t[start..end], l.off + start));
    out
}

fn parse_table(lines: &[Line], start: usize, diags: &mut Diags) -> (Block, usize) {
    let aligns = delimiter_row(lines[start + 1].trimmed()).unwrap();
    let mut rows = Vec::new();
    let mut i = start;
    let mut attrs = Attrs::default();
    while i < lines.len() {
        let l = lines[i].dedent(usize::MAX);
        if i == start + 1 {
            i += 1;
            continue;
        }
        let t = l.trimmed();
        if l.is_blank() {
            break;
        }
        // `{attrs}` alone on the line after the table belongs to the table.
        if i > start + 1 && t.starts_with('{') && t.ends_with('}') && looks_like_attrs(&t[1..t.len() - 1]) {
            let (_, a) = split_trailing_attrs(l.text, l.off, diags);
            attrs = a.unwrap_or_default();
            i += 1;
            break;
        }
        if i > start + 1 && (!t.contains('|') || starts_block(t)) {
            break;
        }
        let (body, row_attrs) = split_trailing_attrs(l.text, l.off, diags);
        let body_line = Line { text: body.trim_end(), off: l.off };
        let raw = split_cells(body_line);
        if raw.len() != aligns.len() {
            diags
                .warn(l.span(), format!("this row has {} cell(s) but the table has {} column(s)", raw.len(), aligns.len()))
                .hint(if raw.len() > aligns.len() { "extra cells are dropped; write `\\|` for a literal pipe" } else { "missing cells are left empty" });
        }
        let mut cells = Vec::new();
        for k in 0..aligns.len() {
            cells.push(match raw.get(k) {
                Some((c, off)) => {
                    let lead = c.len() - c.trim_start().len();
                    parse_inlines(c.trim(), off + lead, diags)
                }
                None => Inlines::new(),
            });
        }
        if i == start && row_attrs.is_some() {
            diags.error(row_attrs.as_ref().unwrap().span, "the header row cannot take attributes").hint("put table attributes on a line of their own after the table, e.g. `{.step}`");
        }
        rows.push(TableRow { cells, attrs: if i == start { Attrs::default() } else { row_attrs.unwrap_or_default() }, span: l.span(), step: None });
        i += 1;
    }
    let span = Span::new(lines[start].off, lines[i - 1].span().end);
    (Block { kind: BlockKind::Table { aligns, rows }, attrs, span, step: None }, i)
}

fn skip_html(lines: &[Line], i: usize) -> usize {
    let mut j = i + 1;
    while j < lines.len() && !lines[j].is_blank() {
        j += 1;
    }
    j
}

fn starts_block(t: &str) -> bool {
    heading_level(t).is_some()
        || fence_open(t).is_some()
        || t.starts_with(":::")
        || t.starts_with(":: ")
        || t.starts_with('>')
        || list_marker(t).is_some()
        || t.starts_with("$$")
        || ref_def_line(t).is_some()
}

/// A line of a paragraph that is not its last, without what ends it, and
/// whether it asks for a break whatever the deck's setting: two spaces at
/// its end.
fn hard_break(line: &str) -> (&str, bool) {
    (line.trim_end(), line.ends_with("  "))
}

/// The end of a source line inside a paragraph. Where a deck does not break
/// there, it is a space, and in Japanese nothing.
fn join_soft_break(acc: &mut Inlines, next: &Inlines) {
    if matches!(acc.last(), Some(Inline::HardBreak)) {
        return;
    }
    let prev_c = last_char(acc);
    let next_c = first_char(next);
    let cjk = |c: Option<char>| c.map_or(false, is_cjk);
    acc.push(Inline::SoftBreak(if cjk(prev_c) || cjk(next_c) { String::new() } else { " ".into() }));
}

fn last_char(inl: &Inlines) -> Option<char> {
    match inl.last()? {
        Inline::Text(t) | Inline::Code(t) => t.chars().last(),
        Inline::Math { .. } | Inline::Ref(_) => Some('x'),
        Inline::SoftBreak(_) | Inline::HardBreak => None,
        Inline::Strong(c) | Inline::Emph(c) | Inline::Strike(c) | Inline::Span(c, _) | Inline::Link(c, _) => last_char(c),
    }
}

fn first_char(inl: &Inlines) -> Option<char> {
    match inl.first()? {
        Inline::Text(t) | Inline::Code(t) => t.chars().next(),
        Inline::Math { .. } | Inline::Ref(_) => Some('x'),
        Inline::SoftBreak(_) | Inline::HardBreak => None,
        Inline::Strong(c) | Inline::Emph(c) | Inline::Strike(c) | Inline::Span(c, _) | Inline::Link(c, _) => first_char(c),
    }
}

pub(crate) fn heading_level(t: &str) -> Option<u8> {
    let n = t.chars().take_while(|&c| c == '#').count();
    ((1..=6).contains(&n) && (t.len() == n || t[n..].starts_with(' '))).then_some(n as u8)
}

/// Returns (ordered, marker width including the following space).
pub(crate) fn list_marker(t: &str) -> Option<(bool, usize)> {
    if t.starts_with("- ") || t.starts_with("* ") || t.starts_with("+ ") || t == "-" {
        if t.starts_with("* ") && t.chars().all(|c| c == '*' || c == ' ') {
            return None; // `* * *` is a rule
        }
        return Some((false, 2.min(t.len())));
    }
    let digits = t.chars().take_while(|c| c.is_ascii_digit()).count();
    if digits > 0 && digits < 10 {
        let r = &t[digits..];
        if r.starts_with(". ") || r.starts_with(") ") {
            return Some((true, digits + 2));
        }
    }
    None
}

fn parse_list(lines: &[Line], start: usize, diags: &mut Diags) -> (Block, usize) {
    let base = lines[start].indent();
    let (ordered, _) = list_marker(lines[start].trimmed()).unwrap();
    let mut items = Vec::new();
    let mut i = start;
    while i < lines.len() {
        let l = lines[i];
        if l.is_blank() {
            // A blank line ends the list unless the next line continues it.
            let next = lines[i + 1..].iter().position(|x| !x.is_blank()).map(|k| i + 1 + k);
            match next {
                Some(n) if lines[n].indent() > base || (lines[n].indent() == base && list_marker(lines[n].trimmed()).map(|m| m.0) == Some(ordered)) => {
                    i = n;
                    continue;
                }
                _ => break,
            }
        }
        if l.indent() != base {
            break;
        }
        let Some((o, w)) = list_marker(l.trimmed()) else { break };
        if o != ordered {
            break;
        }
        let content_col = base + w;
        let after = &l.text[base + w..];
        let lead = after.len() - after.trim_start().len();
        let first = Line { text: &after[lead..], off: l.off + base + w + lead };
        let mut text_lines = vec![first];
        let mut j = i + 1;
        // lazy continuation lines of the item's own text
        while j < lines.len() {
            let lj = lines[j];
            if lj.is_blank() || lj.indent() >= content_col && starts_block(lj.trimmed()) || (lj.indent() <= base && starts_block(lj.trimmed())) {
                break;
            }
            if lj.indent() < content_col && list_marker(lj.trimmed()).is_some() {
                break;
            }
            text_lines.push(lj.dedent(usize::MAX));
            j += 1;
        }
        // nested blocks: lines indented to the content column
        let mut nested = Vec::new();
        while j < lines.len() {
            let lj = lines[j];
            if lj.is_blank() {
                let next = lines[j + 1..].iter().position(|x| !x.is_blank()).map(|k| j + 1 + k);
                match next {
                    Some(n) if lines[n].indent() >= content_col => {
                        nested.push(lj);
                        j += 1;
                        continue;
                    }
                    _ => break,
                }
            }
            if lj.indent() < content_col {
                break;
            }
            nested.push(lj.dedent(content_col));
            j += 1;
        }
        let last = text_lines.len() - 1;
        let (tail, attrs) = split_trailing_attrs(text_lines[last].text, text_lines[last].off, diags);
        let mut content = Inlines::new();
        for (k, p) in text_lines.iter().enumerate() {
            let s = if k == last { tail.trim_end() } else { p.text.trim_end() };
            let (s, hard) = if k == last { (s, false) } else { hard_break(p.text) };
            let inl = parse_inlines(s.trim_start(), p.off + (s.len() - s.trim_start().len()), diags);
            if k > 0 {
                join_soft_break(&mut content, &inl);
            }
            content.extend(inl);
            if hard {
                content.push(Inline::HardBreak);
            }
        }
        let children = parse_blocks(&nested, diags, Ctx::Nested);
        let end = if j > i { lines[j - 1].span().end } else { l.span().end };
        items.push(ListItem { content, children, attrs: attrs.unwrap_or_default(), span: Span::new(l.off + base, end), step: None });
        i = j;
    }
    let span = Span::new(lines[start].off, items.last().map_or(lines[start].span().end, |it| it.span.end));
    (Block { kind: BlockKind::List { ordered, items }, attrs: Attrs::default(), span, step: None }, i)
}

/// `![alt](path)` → (alt, path, index after the closing paren)
fn image_syntax(t: &str) -> Option<(&str, &str, usize)> {
    let close = t.find("](")?;
    let alt = &t[2..close];
    let rest = &t[close + 2..];
    let end = rest.find(')')?;
    Some((alt, rest[..end].trim(), close + 2 + end + 1))
}

/// Where the `{` of ` {attrs}` ending a line is, if it ends with one.
pub(crate) fn trailing_attrs_open(s: &str) -> Option<usize> {
    let t = s.trim_end();
    if !t.ends_with('}') {
        return None;
    }
    let open = find_attr_open(t)?;
    if open > 0 && !t[..open].ends_with(char::is_whitespace) {
        return None;
    }
    looks_like_attrs(&t[open + 1..t.len() - 1]).then_some(open)
}

/// Split ` {attrs}` off the end of a line. The `{` must follow whitespace, so
/// that `[span]{.x}` at the end of a line stays an inline span.
fn split_trailing_attrs<'a>(s: &'a str, off: usize, diags: &mut Diags) -> (&'a str, Option<Attrs>) {
    let t = s.trim_end();
    let Some(open) = trailing_attrs_open(s) else { return (s, None) };
    let inner = &t[open + 1..t.len() - 1];
    let attrs = parse_attrs(inner, off + open + 1, diags);
    (&t[..open], Some(Attrs { span: Some(Span::new(off + open, off + t.len())), ..attrs }))
}

/// For `:: name {attrs} text`: attributes directly after the name.
fn leading_attrs<'a>(s: &'a str, off: usize, diags: &mut Diags) -> (Attrs, &'a str, usize) {
    let lead = s.len() - s.trim_start().len();
    let t = &s[lead..];
    if t.starts_with('{') {
        if let Some(close) = matching_brace(t) {
            let inner = &t[1..close];
            let a = parse_attrs(inner, off + lead + 1, diags);
            let a = Attrs { span: Some(Span::new(off + lead, off + lead + close + 1)), ..a };
            return (a, &t[close + 1..], off + lead + close + 1);
        }
        diags.error(Span::new(off + lead, off + s.len()), "unclosed `{` in attributes");
    }
    (Attrs::default(), s, off)
}

pub(crate) fn matching_brace(t: &str) -> Option<usize> {
    let mut q = false;
    for (i, c) in t.char_indices() {
        match c {
            '"' => q = !q,
            '}' if !q => return Some(i),
            _ => {}
        }
    }
    None
}

fn find_attr_open(t: &str) -> Option<usize> {
    // scan backwards from the final `}` to its `{`, skipping quoted strings
    let b = t.as_bytes();
    let mut q = false;
    let mut i = b.len() - 1;
    while i > 0 {
        i -= 1;
        match b[i] {
            b'"' => q = !q,
            b'{' if !q => return Some(i),
            b'}' if !q => return None,
            _ => {}
        }
    }
    None
}

pub(crate) fn looks_like_attrs(inner: &str) -> bool {
    let first = inner.trim_start();
    !first.is_empty()
        && (first.starts_with('#') || first.starts_with('.') || {
            let k: String = first.chars().take_while(|c| c.is_alphanumeric() || *c == '-' || *c == '_').collect();
            !k.is_empty() && first[k.len()..].starts_with('=')
        })
}

fn parse_attrs(inner: &str, off: usize, diags: &mut Diags) -> Attrs {
    let mut a = Attrs::default();
    let b = inner.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let s = i;
        // read one token, honouring quotes
        let mut q = false;
        while i < b.len() && (q || !b[i].is_ascii_whitespace()) {
            if b[i] == b'"' {
                q = !q;
            }
            i += 1;
        }
        let tok = &inner[s..i];
        let sp = Span::new(off + s, off + i);
        if let Some(id) = tok.strip_prefix('#') {
            if id.is_empty() {
                diags.error(sp, "empty id");
            } else if a.id.is_some() {
                diags.error(sp, "an element can have only one id");
            } else {
                a.id = Some(id.to_string());
            }
        } else if let Some(f) = tok.strip_prefix('.') {
            a.flags.push(f.to_string());
        } else if let Some((k, v)) = tok.split_once('=') {
            if k.is_empty() {
                diags.error(sp, "missing attribute name before `=`");
            } else {
                a.kv.push((k.to_string(), unquote(v).to_string()));
            }
        } else {
            diags.error(sp, format!("`{tok}` is not an attribute")).hint("attributes are `#id`, `.flag` or `key=value`");
        }
    }
    a
}

/// Inline syntax: `code`, **strong**, *emph*, [link](url), [span]{attrs}, \escapes.
pub fn parse_inlines(s: &str, off: usize, diags: &mut Diags) -> Inlines {
    let mut out = Inlines::new();
    let mut buf = String::new();
    let b = s.as_bytes();
    let mut i = 0;
    let flush = |buf: &mut String, out: &mut Inlines| {
        if !buf.is_empty() {
            out.push(Inline::Text(std::mem::take(buf)));
        }
    };
    while i < b.len() {
        let c = b[i];
        if c == b'\\' && i + 1 < b.len() && b[i + 1].is_ascii_punctuation() {
            buf.push(b[i + 1] as char);
            i += 2;
            continue;
        }
        if c == b'`' {
            let n = s[i..].bytes().take_while(|&x| x == b'`').count();
            let fence = &s[i..i + n];
            if let Some(end) = s[i + n..].find(fence) {
                flush(&mut buf, &mut out);
                let code = &s[i + n..i + n + end];
                let code = if code.starts_with(' ') && code.ends_with(' ') && code.len() > 1 { &code[1..code.len() - 1] } else { code };
                out.push(Inline::Code(code.to_string()));
                i += n + end + n;
                continue;
            }
        }
        // A comment: not part of the deck.
        if c == b'<' && s[i..].starts_with("<!--") {
            if let Some(end) = s[i + 4..].find("-->") {
                // One space stays between what is before and after it.
                if buf.ends_with(' ') || i == 0 {
                    let rest = &s[i + 4 + end + 3..];
                    i = s.len() - rest.trim_start().len();
                } else {
                    i += 4 + end + 3;
                }
                continue;
            }
        }
        if let Some(n) = br_tag(&s[i..]) {
            // The spaces around it are the source's, not the line's.
            buf.truncate(buf.trim_end().len());
            flush(&mut buf, &mut out);
            out.push(Inline::HardBreak);
            let rest = &s[i + n..];
            i = s.len() - rest.trim_start().len();
            continue;
        }
        if c == b'$' {
            if let Some((a, z, next)) = find_math(s, i) {
                flush(&mut buf, &mut out);
                let tex = &s[a..z];
                if let Err(e) = crate::math::check(tex) {
                    diags.error(Span::new(off + a + e.at.start, off + a + e.at.end.max(e.at.start)), format!("math: {}", e.msg));
                }
                out.push(Inline::Math { tex: tex.to_string(), display: s[i..].starts_with("$$") });
                i = next;
                continue;
            }
        }
        if c == b'~' && s[i..].starts_with("~~") {
            if let Some(end) = s[i + 2..].find("~~") {
                if end > 0 {
                    flush(&mut buf, &mut out);
                    let inner = parse_inlines(&s[i + 2..i + 2 + end], off + i + 2, diags);
                    out.push(Inline::Strike(inner));
                    i += 2 + end + 2;
                    continue;
                }
            }
        }
        if c == b'*' && s[i..].starts_with("**") {
            if let Some(end) = s[i + 2..].find("**") {
                if end > 0 {
                    flush(&mut buf, &mut out);
                    let inner = parse_inlines(&s[i + 2..i + 2 + end], off + i + 2, diags);
                    out.push(Inline::Strong(inner));
                    i += 2 + end + 2;
                    continue;
                }
            }
        }
        if c == b'*' || (c == b'_' && (i == 0 || !b[i - 1].is_ascii_alphanumeric())) {
            let d = c as char;
            if let Some(end) = s[i + 1..].find(d) {
                let after_ok = d == '*' || s[i + 1 + end + 1..].chars().next().map_or(true, |x| !x.is_alphanumeric());
                if end > 0 && after_ok && !s[i + 1..].starts_with(' ') {
                    flush(&mut buf, &mut out);
                    let inner = parse_inlines(&s[i + 1..i + 1 + end], off + i + 1, diags);
                    out.push(Inline::Emph(inner));
                    i += 1 + end + 1;
                    continue;
                }
            }
        }
        if c == b'[' && s[i..].starts_with("[^") {
            if let Some(len) = s[i + 2..].find(']') {
                let label = &s[i + 2..i + 2 + len];
                if let Some(labels) = cite_labels(label) {
                    flush(&mut buf, &mut out);
                    let whole = Span::new(off + i, off + i + 2 + len + 1);
                    let one = labels.len() == 1;
                    let cites = labels.into_iter().map(|(at, l)| {
                        let s = off + i + 2 + at;
                        Cite { label: l.to_string(), span: if one { whole } else { Span::new(s, s + l.len()) }, num: 0 }
                    });
                    out.push(Inline::Ref(cites.collect()));
                    i += 2 + len + 1;
                    continue;
                }
            }
        }
        if c == b'[' {
            if let Some(close) = find_close_bracket(&s[i..]) {
                let label = &s[i + 1..i + close];
                let after = &s[i + close + 1..];
                if after.starts_with('(') {
                    if let Some(p) = after.find(')') {
                        flush(&mut buf, &mut out);
                        let inner = parse_inlines(label, off + i + 1, diags);
                        out.push(Inline::Link(inner, after[1..p].to_string()));
                        i += close + 1 + p + 1;
                        continue;
                    }
                }
                if after.starts_with('{') {
                    if let Some(p) = matching_brace(after) {
                        flush(&mut buf, &mut out);
                        let inner = parse_inlines(label, off + i + 1, diags);
                        let a_off = off + i + close + 1;
                        let mut attrs = parse_attrs(&after[1..p], a_off + 1, diags);
                        attrs.span = Some(Span::new(a_off, a_off + p + 1));
                        out.push(Inline::Span(inner, attrs));
                        i += close + 1 + p + 1;
                        continue;
                    }
                }
            }
        }
        let ch = s[i..].chars().next().unwrap();
        buf.push(ch);
        i += ch.len_utf8();
    }
    flush(&mut buf, &mut out);
    out
}

/// The length of the `<br>` (or `<br/>`, `<br />`) that `s` starts with: a
/// line break, the one HTML tag there is.
pub(crate) fn br_tag(s: &str) -> Option<usize> {
    let rest = s.strip_prefix('<')?;
    if !rest.get(..2)?.eq_ignore_ascii_case("br") {
        return None;
    }
    let tail = rest[2..].trim_start_matches(' ');
    let tail = tail.strip_prefix('/').unwrap_or(tail).strip_prefix('>')?;
    Some(s.len() - tail.len())
}

/// The labels in `[^...]`, each with its place: one, or several with commas
/// between them. None when it is not a citation.
pub(crate) fn cite_labels(s: &str) -> Option<Vec<(usize, &str)>> {
    let mut at = 0;
    let mut out = Vec::new();
    for part in s.split(',') {
        let label = part.trim();
        if label.is_empty() || label.contains(char::is_whitespace) {
            return None;
        }
        out.push((at + part.len() - part.trim_start().len(), label));
        at += part.len() + 1;
    }
    Some(out)
}

/// `$...$` (pandoc's rules: no space inside the dollars, no digit right
/// after the closing one, so "$5 and $10" stays text) or `$$...$$`.
/// Returns the formula's byte range and where the text resumes.
fn find_math(s: &str, i: usize) -> Option<(usize, usize, usize)> {
    let b = s.as_bytes();
    let display = s[i..].starts_with("$$");
    let start = i + if display { 2 } else { 1 };
    let first = s[start..].chars().next()?;
    if !display && (first.is_whitespace() || first == '$') {
        return None;
    }
    let mut j = start;
    while j < b.len() {
        match b[j] {
            b'\\' => j += 2,
            b'$' if display => {
                if s[j..].starts_with("$$") && j > start {
                    return Some((start, j, j + 2));
                }
                return None;
            }
            b'$' => {
                let before = s[..j].chars().next_back().unwrap_or(' ');
                let after = s[j + 1..].chars().next();
                if !before.is_whitespace() && !after.map_or(false, |c| c.is_ascii_digit()) {
                    return Some((start, j, j + 1));
                }
                j += 1;
            }
            _ => j += 1,
        }
    }
    None
}

fn find_close_bracket(s: &str) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in s.char_indices() {
        match c {
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

fn block_plain(b: &Block) -> String {
    match &b.kind {
        BlockKind::Heading { text, .. } | BlockKind::Paragraph(text) | BlockKind::Leaf { text, .. } => plain_text(text),
        BlockKind::List { items, .. } => items.iter().map(|it| format!("- {}", plain_text(&it.content))).collect::<Vec<_>>().join("\n"),
        BlockKind::Code { lines, .. } => lines.join("\n"),
        BlockKind::Quote(c) | BlockKind::Container { children: c, .. } => c.iter().map(block_plain).collect::<Vec<_>>().join("\n"),
        BlockKind::Figure { alt, .. } => alt.clone(),
        BlockKind::Table { rows, .. } => rows.iter().map(|r| r.cells.iter().map(plain_text).collect::<Vec<_>>().join(" | ")).collect::<Vec<_>>().join("\n"),
        BlockKind::Rule => String::new(),
        BlockKind::Math { tex, .. } => tex.clone(),
    }
}

// ---------------------------------------------------------------------------
// Steps
//
// `.step` gives an element the next step number in reading order; `step=N`
// pins it. A code block's `hl="2|4-5|*"` spends one step per extra stage.

fn assign_steps(slide: &mut Slide, diags: &mut Diags) {
    let mut counter = 0u32;
    for b in &mut slide.blocks {
        visit(b, &mut counter, None, diags);
    }
    slide.steps = counter;

    fn own_step(attrs: &Attrs, span: Span, counter: &mut u32, diags: &mut Diags) -> Option<u32> {
        if let Some(v) = attrs.get("step") {
            match v.parse::<u32>() {
                Ok(n) => {
                    *counter = (*counter).max(n);
                    return Some(n);
                }
                Err(_) => {
                    diags.error(attrs.span.unwrap_or(span), format!("`step` expects a whole number, got `{v}`"));
                }
            }
        }
        if attrs.has("step") {
            *counter += 1;
            return Some(*counter);
        }
        None
    }

    fn visit(b: &mut Block, counter: &mut u32, inherited: Option<u32>, diags: &mut Diags) {
        let own = own_step(&b.attrs, b.span, counter, diags);
        b.step = own.or(inherited);
        let here = b.step;
        match &mut b.kind {
            BlockKind::List { items, .. } => {
                for it in items {
                    let s = own_step(&it.attrs, it.span, counter, diags);
                    it.step = s.or(here);
                    for c in &mut it.children {
                        visit(c, counter, it.step, diags);
                    }
                }
            }
            BlockKind::Quote(children) | BlockKind::Container { children, .. } => {
                for c in children {
                    visit(c, counter, here, diags);
                }
            }
            BlockKind::Table { rows, .. } => {
                for r in rows {
                    let s = own_step(&r.attrs, r.span, counter, diags);
                    r.step = s.or(here);
                }
            }
            BlockKind::Code { lines, highlights, .. } => {
                if let Some(spec) = b.attrs.get("hl") {
                    let spec = spec.to_string();
                    for (k, seg) in spec.split('|').enumerate() {
                        let step = if k == 0 {
                            here.unwrap_or(0)
                        } else {
                            *counter += 1;
                            *counter
                        };
                        match parse_line_set(seg, lines.len()) {
                            Ok(set) => highlights.push(Highlight { step, lines: set }),
                            Err(e) => {
                                diags.error(b.attrs.span.unwrap_or(b.span), format!("bad `hl` segment `{seg}`: {e}")).hint("use e.g. hl=\"2|4-5|*\"");
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn parse_line_set(seg: &str, n: usize) -> Result<Vec<usize>, String> {
    let seg = seg.trim();
    if seg == "*" || seg == "all" {
        return Ok((1..=n).collect());
    }
    let mut out = Vec::new();
    for part in seg.split(',') {
        let part = part.trim();
        let (a, b) = match part.split_once('-') {
            Some((a, b)) => (a.trim(), b.trim()),
            None => (part, part),
        };
        let a: usize = a.parse().map_err(|_| format!("`{part}` is not a line number"))?;
        let b: usize = b.parse().map_err(|_| format!("`{part}` is not a line range"))?;
        if a == 0 || b < a || b > n {
            return Err(format!("lines {a}-{b} are outside 1-{n}"));
        }
        out.extend(a..=b);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(b: &Block) -> String {
        match &b.kind {
            BlockKind::Paragraph(t) => plain_text(t),
            _ => unreachable!(),
        }
    }

    #[test]
    fn refs_are_numbered_across_the_deck() {
        let src = SourceFile::new("t.md", "a[^x] b[^y]\n\n[^y]: Y\n\n---\n\nc[^z] d[^x]\n\n```\n[^q]: in code\n```\n\n[^x]: X\n[^z]: Z\n");
        let mut d = Diags::default();
        let deck = parse(&src, &mut d);
        assert!(!d.has_errors());
        assert_eq!(text(&deck.slides[0].blocks[0]), "a[1] b[2]");
        assert_eq!(text(&deck.slides[1].blocks[0]), "c[3] d[1]");
        let listed: Vec<usize> = deck.slides[1].refs.iter().map(|r| r.0).collect();
        assert_eq!(listed, vec![1, 3]);
        assert_eq!(plain_text(&deck.slides[1].refs[1].1), "Z");
    }

    /// `[^a,b]` cites several at once: in order, three or more in a row as a range.
    #[test]
    fn refs_cited_together() {
        let defs = "[^a]: A\n[^b]: B\n[^c]: C\n[^d]: D\n[^e]: E\n[^f]: F\n";
        let src = SourceFile::new("t.md", format!("x[^a,b,c,d]\n\ny[^f, b,e]\n\nz[^c,a,b,f,a]\n\n{defs}"));
        let mut d = Diags::default();
        let deck = parse(&src, &mut d);
        assert!(!d.has_errors());
        let shown: Vec<String> = deck.slides[0].blocks.iter().map(text).collect();
        assert_eq!(shown, ["x[1-4]", "y[2,5,6]", "z[1-3,5]"]);
        assert_eq!(deck.slides[0].refs.len(), 6);
        // No line breaks inside the brackets.
        assert!(shown.iter().all(|t| unicode_linebreak::linebreaks(t).all(|(at, _)| at == t.len())));

        // Each undefined label is an error of its own; a label has no comma.
        for (body, errors) in [("x[^a,q,r]\n\n[^a]: A\n", 2), ("x[^a]\n\n[^a]: A\n[^a,b]: B\n", 1)] {
            let mut d = Diags::default();
            parse(&SourceFile::new("t.md", body), &mut d);
            assert_eq!(d.list.iter().filter(|d| d.severity == crate::source::Severity::Error).count(), errors, "{body}");
        }
    }

    /// `<br>` breaks a line anywhere in text, a heading's too; as one line
    /// of text it is a space, or nothing in Japanese. Other HTML is an error.
    #[test]
    fn br_breaks_a_line() {
        let mut d = Diags::default();
        let inl = parse_inlines("長い題を <br> ここで", 0, &mut d);
        assert!(matches!(&inl[..], [Inline::Text(a), Inline::HardBreak, Inline::Text(b)] if a == "長い題を" && b == "ここで"), "{inl:?}");
        assert_eq!(plain_text(&inl), "長い題をここで");
        assert_eq!(plain_text(&parse_inlines("**one**<BR />two", 0, &mut d)), "one two");
        assert_eq!(plain_text(&parse_inlines("`<br>` \\<br>", 0, &mut d)), "<br> <br>");
        for (body, ok) in [("# a<br>b\n", true), ("<br>a\n", true), ("<b>a</b>\n", false)] {
            let mut d = Diags::default();
            parse(&SourceFile::new("t.md", body), &mut d);
            assert_eq!(!d.has_errors(), ok, "{body}");
        }
    }

    /// `~~...~~` strikes through what is in it, which is itself parsed;
    /// a lone `~` is text.
    #[test]
    fn strikethrough() {
        let mut d = Diags::default();
        let inl = parse_inlines("~~**Node.js**~~ と ~ と ~~~~", 0, &mut d);
        assert!(matches!(&inl[0], Inline::Strike(c) if matches!(&c[0], Inline::Strong(_))), "{inl:?}");
        assert_eq!(plain_text(&inl), "Node.js と ~ と ~~~~");
    }
}

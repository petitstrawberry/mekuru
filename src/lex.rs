//! What each part of a deck's text is, for an editor to colour: the one place
//! that decides it, for every editor. `mekuru lsp` answers with these as
//! semantic tokens, and an app that embeds mekuru asks for them directly.
//!
//! It goes by the same rules as the parser (what opens a code block, what a
//! slide break is, where attributes may stand), and it is forgiving: it runs
//! on every keystroke, on text that is half typed.

use crate::parse::{cite_labels, fence_open, heading_level, list_marker, looks_like_attrs, matching_brace, trailing_attrs_open};
use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The `---` of a slide break.
    Rule,
    /// The `---` around the front matter.
    MatterRule,
    /// A front matter key.
    Key,
    /// A front matter value.
    Value,
    /// The layout named on a slide break.
    Layout,
    /// A heading's `#`s.
    HeadingMark,
    /// A heading's text.
    Heading,
    /// The `:::` of a block and the `::` of a canvas item.
    Fence,
    /// The name of a built-in component or canvas item.
    Component,
    /// The name of any other component: a plugin's.
    Plugin,
    /// The `{` and `}` of attributes.
    Brace,
    /// `#id` in attributes.
    AttrId,
    /// `.flag` in attributes.
    AttrFlag,
    /// The key of `key=value`.
    AttrKey,
    /// The `=` of `key=value`.
    AttrEquals,
    /// A value that is a word or a quoted string.
    AttrValue,
    /// A value that is a number.
    AttrNumber,
    /// A value that is a colour, `#2f6fde`.
    AttrColor,
    /// A list marker or a quote's `>`.
    Marker,
    /// Code, inline or fenced.
    Code,
    /// Math, inline or display.
    Math,
    Strong,
    Emphasis,
    /// `~~...~~`.
    Strike,
    /// The target of a link or an image.
    Link,
    /// `[^label]`.
    Reference,
    /// `<!-- ... -->`, and a `#` line of the front matter.
    Comment,
}

/// What a kind of token is to a colour theme. Every editor colours by
/// these, so a deck reads alike in all of them: the theme decides the
/// colour, mekuru decides which parts share one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// Text like any other.
    Plain,
    Comment,
    /// A word that decides what follows: a layout, `:::`.
    Keyword,
    /// `=`.
    Operator,
    /// The name of a kind of thing: a component.
    Type,
    /// The name of an attribute: a key, a flag.
    AttributeName,
    /// An id, as a tag's.
    Tag,
    /// Brackets that set something apart from the text.
    Bracket,
    String,
    Number,
    /// A constant that is not a number: a colour, a reference.
    Constant,
    /// A front matter key.
    Key,
    Heading,
    /// A mark of Markdown's: a heading's `#`, a list's `-`.
    Mark,
    Code,
    Math,
    Strong,
    Emphasis,
    Strike,
    Link,
}

impl Role {
    /// The TextMate scope themes know this role by.
    pub fn scope(self) -> &'static str {
        match self {
            Role::Plain => "meta.separator",
            Role::Comment => "comment",
            Role::Keyword => "keyword.control",
            Role::Operator => "keyword.operator",
            Role::Type => "entity.name.type",
            Role::AttributeName => "entity.other.attribute-name",
            Role::Tag => "entity.name.tag",
            Role::Bracket => "punctuation.section.embedded",
            Role::String => "string",
            Role::Number => "constant.numeric",
            Role::Constant => "constant.other",
            Role::Key => "entity.name.tag",
            Role::Heading => "markup.heading",
            Role::Mark => "punctuation.definition",
            Role::Code => "markup.inline.raw",
            Role::Math => "markup.math",
            Role::Strong => "markup.bold",
            Role::Emphasis => "markup.italic",
            Role::Strike => "markup.strikethrough",
            Role::Link => "markup.underline.link",
        }
    }
}

impl Kind {
    pub fn role(self) -> Role {
        match self {
            Kind::Rule => Role::Plain,
            Kind::MatterRule | Kind::Comment => Role::Comment,
            Kind::Key => Role::Key,
            Kind::Value | Kind::AttrValue => Role::String,
            Kind::Layout | Kind::Fence => Role::Keyword,
            Kind::HeadingMark | Kind::Marker => Role::Mark,
            Kind::Heading => Role::Heading,
            Kind::Component | Kind::Plugin => Role::Type,
            Kind::Brace => Role::Bracket,
            Kind::AttrId => Role::Tag,
            Kind::AttrFlag | Kind::AttrKey => Role::AttributeName,
            Kind::AttrEquals => Role::Operator,
            Kind::AttrNumber => Role::Number,
            Kind::AttrColor | Kind::Reference => Role::Constant,
            Kind::Code => Role::Code,
            Kind::Math => Role::Math,
            Kind::Strong => Role::Strong,
            Kind::Emphasis => Role::Emphasis,
            Kind::Strike => Role::Strike,
            Kind::Link => Role::Link,
        }
    }

    /// Whether this is mekuru's own notation, not Markdown's: what an editor
    /// that already colours Markdown still needs from mekuru.
    pub fn is_mekuru(self) -> bool {
        use Kind::*;
        matches!(self, Layout | Fence | Component | Plugin | Brace | AttrId | AttrFlag | AttrKey | AttrEquals | AttrValue | AttrNumber | AttrColor | Reference)
    }
}

/// `start..end` in bytes. A token lies within one line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Token {
    pub start: usize,
    pub end: usize,
    pub kind: Kind,
}

/// The tokens of a deck, in order of their start. A later token may lie
/// inside an earlier one (code in a heading, attributes in strong text).
/// The deck in a ```mekuru block is lexed as a deck, as it is coloured on
/// the slide.
pub fn tokens(text: &str) -> Vec<Token> {
    lex(text, true)
}

/// The tokens of a deck, a ```mekuru block in it left as code: for an editor
/// whose grammar colours that block, as it colours a ```rust block.
pub fn deck_tokens(text: &str) -> Vec<Token> {
    lex(text, false)
}

fn lex(text: &str, mekuru_blocks: bool) -> Vec<Token> {
    let mut out = Vec::new();
    let mut state = State::Start;
    // In a ```mekuru block: its fence, and where the deck in it has got to.
    let mut mekuru: Option<(char, usize, State)> = None;
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let out = &mut Out { at, tokens: &mut out };
        match mekuru {
            Some((mark, n, _)) if closes(body, mark, n) => {
                out.push(0, body.len(), Kind::Code);
                mekuru = None;
                state = State::Body;
            }
            Some((mark, n, inner)) => mekuru = Some((mark, n, lex_line(body, inner, out))),
            None => {
                let before = state;
                state = lex_line(body, state, out);
                if let (false, State::CodeBlock(mark, n)) = (matches!(before, State::CodeBlock(..)), state) {
                    let lang = body.trim_start().trim_start_matches(mark).split(|c: char| c.is_whitespace() || c == '{').next();
                    if mekuru_blocks && lang == Some("mekuru") {
                        mekuru = Some((mark, n, State::Start));
                    }
                }
            }
        }
        at += line.len();
    }
    out.retain(|t| t.end > t.start);
    out.sort_by_key(|t| (t.start, std::cmp::Reverse(t.end)));
    out
}

struct Out<'a> {
    /// Where the line starts in the text.
    at: usize,
    tokens: &'a mut Vec<Token>,
}

impl Out<'_> {
    fn push(&mut self, start: usize, end: usize, kind: Kind) {
        self.tokens.push(Token { start: self.at + start, end: self.at + end, kind });
    }
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    /// Before the first line.
    Start,
    FrontMatter,
    Body,
    /// In a code block opened by a fence of this mark and length.
    CodeBlock(char, usize),
    MathBlock,
    Comment,
}

fn lex_line(l: &str, state: State, out: &mut Out) -> State {
    let trimmed = l.trim_start();
    let lead = l.len() - trimmed.len();
    match state {
        State::Start if l.trim_end() == "---" => {
            out.push(0, 3, Kind::MatterRule);
            return State::FrontMatter;
        }
        State::FrontMatter => {
            if l.trim_end() == "---" {
                out.push(0, 3, Kind::MatterRule);
                return State::Body;
            }
            match l.find(':') {
                _ if trimmed.starts_with('#') || trimmed.starts_with("//") => out.push(lead, l.len(), Kind::Comment),
                Some(c) if lead == 0 => {
                    out.push(0, c, Kind::Key);
                    out.push(c + 1, l.len(), Kind::Value);
                }
                _ => out.push(lead, l.len(), Kind::Value),
            }
            return State::FrontMatter;
        }
        State::CodeBlock(mark, n) => {
            out.push(0, l.len(), Kind::Code);
            return if closes(l, mark, n) { State::Body } else { state };
        }
        State::MathBlock => {
            out.push(0, l.len(), Kind::Math);
            return if l.contains("$$") { State::Body } else { state };
        }
        State::Comment => {
            return match l.find("-->") {
                Some(e) => {
                    out.push(0, e + 3, Kind::Comment);
                    if inline(l, e + 3, None, out) { State::Comment } else { State::Body }
                }
                None => {
                    out.push(0, l.len(), Kind::Comment);
                    state
                }
            };
        }
        State::Start | State::Body => {}
    }

    if slide_break(l, out) {
        return State::Body;
    }

    // A block: `::: name {attributes}`, or `:::` closing one.
    let colons = trimmed.bytes().take_while(|&b| b == b':').count();
    if colons >= 3 {
        out.push(lead, lead + colons, Kind::Fence);
        let name_at = l.len() - trimmed[colons..].trim_start().len();
        let after = name_at + name(&l[name_at..], out, name_at, theme::components().map(|(n, _)| n).chain(theme::PARTS.iter().copied()));
        let rest = l[after..].trim();
        if rest.starts_with('{') && matching_brace(rest) == Some(rest.len() - 1) {
            let open = after + (l[after..].len() - l[after..].trim_start().len());
            attrs(l, open, open + rest.len() - 1, out);
        }
        return State::Body;
    }
    // A canvas item: `:: box {attributes} text`. Its text is coloured as
    // any text is, below.
    let mut from = lead;
    if colons == 2 && trimmed[2..].starts_with([' ', '\t']) {
        let name_at = l.len() - trimmed[2..].trim_start().len();
        let n = name(&l[name_at..], out, name_at, theme::CANVAS_ITEMS.iter().map(|(n, _)| *n));
        if n > 0 {
            out.push(lead, lead + 2, Kind::Fence);
            from = name_at + n;
            let rest = l[from..].trim_start();
            if rest.starts_with('{') {
                if let Some(close) = matching_brace(rest) {
                    let open = l.len() - rest.len();
                    attrs(l, open, open + close, out);
                    from = open + close + 1;
                }
            }
            return if inline(l, from, None, out) { State::Comment } else { State::Body };
        }
    }

    if let Some((mark, n)) = fence_open(trimmed) {
        out.push(0, l.len(), Kind::Code);
        return State::CodeBlock(mark, n);
    }
    if trimmed.starts_with("$$") {
        out.push(0, l.len(), Kind::Math);
        // `$$ … $$` on one line opens and closes.
        return if trimmed[2..].contains("$$") { State::Body } else { State::MathBlock };
    }

    if let Some(level) = heading_level(trimmed) {
        let hashes = level as usize;
        out.push(lead, lead + hashes, Kind::HeadingMark);
        out.push(lead + hashes, l.len(), Kind::Heading);
        from = lead + hashes;
    } else if let Some((_, width)) = list_marker(trimmed) {
        out.push(lead, lead + trimmed[..width].trim_end().len(), Kind::Marker);
        from = lead + width;
    } else if trimmed.starts_with('>') {
        out.push(lead, lead + 1, Kind::Marker);
        from = lead + 1;
    }
    if inline(l, from, trailing_attrs_open(l), out) { State::Comment } else { State::Body }
}

/// Whether a line closes a code block opened by `n` of `mark`: as the
/// parser, a fence of its own mark, at least as long, alone.
fn closes(l: &str, mark: char, n: usize) -> bool {
    let t = l.trim();
    fence_open(t).is_some_and(|(c, m)| c == mark && m >= n) && t.trim_start_matches(mark).trim().is_empty()
}

/// A slide break, `---`, alone or with a layout and attributes: as the
/// parser reads one.
fn slide_break(l: &str, out: &mut Out) -> bool {
    let t = l.trim_end();
    let Some(rest) = t.strip_prefix("---") else { return false };
    if !(rest.is_empty() || rest.starts_with(' ')) {
        return false;
    }
    let open = trailing_attrs_open(rest);
    let word = rest[..open.unwrap_or(rest.len())].trim();
    if !word.chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_') {
        return false; // `--- some prose` is text.
    }
    out.push(0, 3, Kind::Rule);
    if !word.is_empty() {
        let s = 3 + rest.find(word).unwrap_or(0);
        out.push(s, s + word.len(), Kind::Layout);
    }
    if let Some(open) = open {
        attrs(l, 3 + open, t.len() - 1, out);
    }
    true
}

/// The component name `s` starts with, at `at` in its line: its length.
fn name<'a>(s: &str, out: &mut Out, at: usize, mut built_in: impl Iterator<Item = &'a str>) -> usize {
    let len = s.find(|c: char| !(c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))).unwrap_or(s.len());
    if len > 0 {
        let kind = if built_in.any(|n| n == &s[..len]) { Kind::Component } else { Kind::Plugin };
        out.push(at, at + len, kind);
    }
    len
}

/// Attributes, from the `{` at `open` to the `}` at `close`: `#id`, `.flag`
/// and `key=value`, split as the parser splits them.
fn attrs(l: &str, open: usize, close: usize, out: &mut Out) {
    out.push(open, open + 1, Kind::Brace);
    out.push(close, close + 1, Kind::Brace);
    let b = l.as_bytes();
    let mut i = open + 1;
    while i < close {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        let s = i;
        let mut quoted = false;
        while i < close && (quoted || !b[i].is_ascii_whitespace()) {
            quoted ^= b[i] == b'"';
            i += 1;
        }
        let word = &l[s..i];
        if word.starts_with('#') {
            out.push(s, i, Kind::AttrId);
        } else if word.starts_with('.') {
            out.push(s, i, Kind::AttrFlag);
        } else if let Some(eq) = word.find('=') {
            out.push(s, s + eq, Kind::AttrKey);
            out.push(s + eq, s + eq + 1, Kind::AttrEquals);
            let v = &word[eq + 1..];
            let hex = v.strip_prefix('#').is_some_and(|h| matches!(h.len(), 3 | 4 | 6 | 8) && h.bytes().all(|c| c.is_ascii_hexdigit()));
            let kind = if hex {
                Kind::AttrColor
            } else if !v.is_empty() && v.parse::<f64>().is_ok() {
                Kind::AttrNumber
            } else {
                Kind::AttrValue
            };
            out.push(s + eq + 1, i, kind);
        }
    }
}

/// Tokens inside a line from byte `from`; true when it ends inside a
/// comment. `trailing` is where the attributes ending the line open.
fn inline(l: &str, from: usize, trailing: Option<usize>, out: &mut Out) -> bool {
    let b = l.as_bytes();
    let find = |from: usize, pat: &str| l.get(from..).and_then(|r| r.find(pat)).map(|i| from + i);
    let mut i = from;
    while i < b.len() {
        match b[i] {
            b'\\' => {
                // An escaped character is itself.
                i += 1 + l[i + 1..].chars().next().map_or(0, char::len_utf8);
                continue;
            }
            b'`' => {
                let run = b[i..].iter().take_while(|&&c| c == b'`').count();
                if let Some(e) = find(i + run, &"`".repeat(run)) {
                    out.push(i, e + run, Kind::Code);
                    i = e + run;
                    continue;
                }
                i += run;
                continue;
            }
            b'$' => {
                let open = if b.get(i + 1) == Some(&b'$') { 2 } else { 1 };
                // `$ ` is a dollar sign, not math.
                if b.get(i + open).is_some_and(|c| !c.is_ascii_whitespace()) {
                    if let Some(e) = find(i + open, &"$".repeat(open)) {
                        out.push(i, e + open, Kind::Math);
                        i = e + open;
                        continue;
                    }
                }
            }
            b'<' if l[i..].starts_with("<!--") => match find(i + 4, "-->") {
                Some(e) => {
                    out.push(i, e + 3, Kind::Comment);
                    i = e + 3;
                    continue;
                }
                None => {
                    out.push(i, l.len(), Kind::Comment);
                    return true;
                }
            },
            b'~' if l[i..].starts_with("~~") => {
                if let Some(e) = find(i + 2, "~~").filter(|&e| e > i + 2) {
                    out.push(i, e + 2, Kind::Strike);
                    // What is inside is coloured too.
                }
                i += 2;
                continue;
            }
            b'*' | b'_' => {
                let c = b[i];
                let run = b[i..].iter().take_while(|&&x| x == c).count().min(2);
                let opens = b.get(i + run).is_some_and(|x| !x.is_ascii_whitespace());
                // `_` inside a word is a letter.
                let in_word = c == b'_' && i > 0 && b[i - 1].is_ascii_alphanumeric();
                if opens && !in_word {
                    let pat = if c == b'*' { "*".repeat(run) } else { "_".repeat(run) };
                    if let Some(e) = find(i + run, &pat) {
                        if e > i + run && !b[e - 1].is_ascii_whitespace() {
                            out.push(i, e + run, if run == 2 { Kind::Strong } else { Kind::Emphasis });
                            // What is inside is coloured too.
                            i += run;
                            continue;
                        }
                    }
                }
                i += run;
                continue;
            }
            b'[' if b.get(i + 1) == Some(&b'^') => {
                if let Some(e) = find(i + 2, "]") {
                    if cite_labels(&l[i + 2..e]).is_some() {
                        out.push(i, e + 1, Kind::Reference);
                        i = e + 1;
                        continue;
                    }
                }
            }
            b']' if b.get(i + 1) == Some(&b'(') => {
                if let Some(e) = find(i + 2, ")") {
                    out.push(i + 1, e + 1, Kind::Link);
                    // An image's attributes follow it directly.
                    i = e + 1;
                    if let Some(close) = braces(l, i) {
                        attrs(l, i, close, out);
                        i = close + 1;
                    }
                    continue;
                }
            }
            // A span's attributes: `[text]{.mark}`.
            b']' if b.get(i + 1) == Some(&b'{') => {
                if let Some(close) = braces(l, i + 1) {
                    attrs(l, i + 1, close, out);
                    i = close + 1;
                    continue;
                }
            }
            b'{' if trailing == Some(i) => {
                attrs(l, i, l.trim_end().len() - 1, out);
                return false;
            }
            _ => {}
        }
        i += l[i..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// Where the attributes opening at `open` close, if they are attributes.
fn braces(l: &str, open: usize) -> Option<usize> {
    let rest = l.get(open..).filter(|r| r.starts_with('{'))?;
    let close = matching_brace(rest)?;
    looks_like_attrs(&rest[1..close]).then_some(open + close)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Kind::*;

    fn lexed(text: &str) -> Vec<(&str, Kind)> {
        tokens(text).into_iter().map(|t| (&text[t.start..t.end], t.kind)).collect()
    }

    fn has(tokens: &[(&str, Kind)], text: &str, kind: Kind) {
        assert!(tokens.iter().any(|(t, k)| *t == text && *k == kind), "no {kind:?} `{text}` in {tokens:?}");
    }

    /// A ```mekuru block holds a deck: it is coloured as one, up to the fence
    /// that closes it. Other code is code.
    #[test]
    fn a_mekuru_block_is_coloured_as_a_deck() {
        let t = lexed("## 例\n\n```mekuru {size=0.9}\n::: canvas {h=200}\n:: box {#me x=0} 僕\n:::\n```\n\n```md\n::: canvas\n```\n\n::: callout\n:::\n");
        has(&t, "```mekuru {size=0.9}", Code);
        has(&t, "canvas", Component);
        has(&t, "h", AttrKey);
        has(&t, "box", Component);
        has(&t, "#me", AttrId);
        has(&t, "```", Code);
        has(&t, "::: canvas", Code);
        // After the block, the deck goes on.
        has(&t, "callout", Component);
        assert_eq!(t.iter().filter(|(x, k)| *x == "canvas" && *k == Component).count(), 1, "the md block is code: {t:?}");
    }

    /// For an editor, whose grammar colours a ```mekuru block, it is code.
    #[test]
    fn a_mekuru_block_may_be_left_as_code() {
        let text = "## 例\n\n```mekuru\n::: canvas {h=200}\n:::\n```\n\n::: callout\n:::\n";
        let t: Vec<(&str, Kind)> = deck_tokens(text).iter().map(|t| (&text[t.start..t.end], t.kind)).collect();
        assert!(t.contains(&("::: canvas {h=200}", Code)), "{t:?}");
        assert!(!t.contains(&("canvas", Component)), "{t:?}");
        assert!(t.contains(&("callout", Component)), "{t:?}");
    }

    #[test]
    fn a_deck_is_told_apart() {
        let t = lexed(concat!(
            "---\nmekuru: 1\ntitle: こんにちは😀\n# 覚え書き\n---\n\n",
            "--- title {.dark}\n\n# 題😀 `code`\n\n---\n\n",
            "## 本文 {#top}\n\n- **太字**と`コード`と[印]{.mark}と[^a] {.step}\n1. 数式 $e^{i\\pi}$ と *強調* と ~~消し~~\n> 引用\n\n",
            "![図](figs/a.svg){width=0.5}\n\n::: chart.bar {max=10 color=#2f6fde title=\"a b\"}\n| a | b |\n:::\n\n",
            "::: canvas {h=360}\n:: box {#a x=0} **入力**\n:::\n\n",
            "````md\n```rust\nlet x = \"**no**\";\n```\n--- title\n````\n\n$$\nx^2\n$$\n\n<!-- メモ\n--- title\n続き --> 後 `c`\n\n[^a]: 出典\n",
        ));
        has(&t, "mekuru", Key);
        has(&t, " こんにちは😀", Value);
        has(&t, "# 覚え書き", Comment);
        has(&t, "title", Layout);
        has(&t, ".dark", AttrFlag);
        has(&t, "#", HeadingMark);
        has(&t, " 題😀 `code`", Heading);
        has(&t, "`code`", Code);
        has(&t, "#top", AttrId);
        has(&t, "-", Marker);
        has(&t, "1.", Marker);
        has(&t, ">", Marker);
        has(&t, "**太字**", Strong);
        has(&t, "`コード`", Code);
        has(&t, ".mark", AttrFlag);
        has(&t, ".step", AttrFlag);
        has(&t, "[^a]", Reference);
        has(&lexed("本文[^a, b] と\n"), "[^a, b]", Reference);
        has(&t, "$e^{i\\pi}$", Math);
        has(&t, "*強調*", Emphasis);
        has(&t, "~~消し~~", Strike);
        has(&t, "(figs/a.svg)", Link);
        has(&t, "width", AttrKey);
        has(&t, "=", AttrEquals);
        has(&t, "0.5", AttrNumber);
        has(&t, ":::", Fence);
        has(&t, "chart.bar", Plugin);
        has(&t, "#2f6fde", AttrColor);
        has(&t, "\"a b\"", AttrValue);
        has(&t, "canvas", Component);
        has(&t, "::", Fence);
        has(&t, "box", Component);
        has(&t, "#a", AttrId);
        has(&t, "**入力**", Strong);
        has(&t, "let x = \"**no**\";", Code);
        has(&t, "x^2", Math);
        has(&t, "<!-- メモ", Comment);
        has(&t, "続き -->", Comment);
        has(&t, "`c`", Code);
        assert_eq!(t.iter().filter(|(_, k)| *k == MatterRule).count(), 2, "{t:?}");
        assert_eq!(t.iter().filter(|(_, k)| *k == Rule).count(), 2, "the slide breaks: {t:?}");
        assert_eq!(t.iter().filter(|(_, k)| *k == Layout).count(), 1, "not the one in code, nor the one in a comment: {t:?}");
        assert!(!t.iter().any(|(s, k)| *k == Strong && s.contains("no")), "nothing is told apart inside code");
        assert!(!t.iter().any(|(s, k)| k.is_mekuru() && s.contains("pi")), "nor inside math");
    }

    #[test]
    fn braces_that_are_not_attributes_are_text() {
        let t = lexed("---\nmekuru: 1\n---\n\n集合 {a, b} と {x} は本文 {.step}\n");
        assert_eq!(t.iter().filter(|(_, k)| *k == Brace).count(), 2, "{t:?}");
        has(&t, ".step", AttrFlag);
        assert!(lexed("--- some prose\n").is_empty());
    }

    #[test]
    fn half_typed_text_does_not_panic() {
        for s in ["", "---", "---\nmekuru", "**", "`", "$", "[a](", "{", ":::", "::: {", "::: a {b=", "--- {", "--- t {.a", "# ", "*😀", "\\", "\\😀", "<!--", "$$", "```", "- ", "1", "_a_b_", "😀{.x", "a ]( b", ":: box {", ":: box {x=\"", "[^", "[a]{", "![a](b){w=", "x {#"] {
            for cut in 0..=s.len() {
                if s.is_char_boundary(cut) {
                    let _ = tokens(&s[..cut]);
                    let _ = tokens(&format!("---\nmekuru: 1\n---\n{}", &s[..cut]));
                    let _ = tokens(&format!("---\nmekuru: 1\n---\n{}}}", &s[..cut]));
                }
            }
        }
    }
}

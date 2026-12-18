//! The `mekuru` command: build, check, watch and start decks. The compiler
//! itself is the library (`lib.rs`); this file reads arguments, writes the
//! outputs it returns and prints its report.

mod lsp;
mod watch;

use mekuru::{Format, Options, Search, Session, out_pptx, out_svg, project, source, theme, theme_file};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
struct Args {
    cmd: String,
    input: PathBuf,
    out: Option<PathBuf>,
    formats: Vec<String>,
    handout: bool,
    force: bool,
    strict: bool,
    port: u16,
    theme: Option<String>,
    /// HTML: images inside the file, not beside it.
    embed: bool,
}

impl Args {
    /// Where the outputs go: `-o`, or else beside the deck.
    fn out_dir(&self) -> PathBuf {
        self.out.clone().unwrap_or_else(|| match self.input.parent() {
            Some(p) if !p.as_os_str().is_empty() => p.to_path_buf(),
            _ => PathBuf::from("."),
        })
    }
}

const FORMATS: &[&str] = &["pdf", "html", "svg", "png", "json", "pptx"];

fn usage() -> ExitCode {
    eprintln!(
        "usage: mekuru <build|check|watch> <deck.md> [-o DIR] [--pdf] [--html] [--svg] [--png] [--json] [--pptx] [--handout] [--force] [--strict] [--embed]\n\
       mekuru watch <deck.md> [--pdf] [--html] [--port N]\n\
       mekuru new <deck.md> [--theme NAME]\n\
       mekuru theme [NAME]\n\
       mekuru lsp\n\
       mekuru complete <deck.md> --at LINE:COLUMN\n\n\
         new     write a new deck to start from\n\
         theme   list the built-in themes, or print one as TOML to start your own from\n\
         build   compile the deck (default outputs: pdf, html, json)\n\
         check   report diagnostics only\n\
         lsp     for editors: a language server on standard input and output\n\
         complete  for editors: what can be typed at a place, as JSON; the deck's text is\n\
                 read from standard input, LINE and COLUMN count from 0 (COLUMN in UTF-16 units)\n\
         watch   rebuild on every change and open the result (default: --pdf)\n\
                 --pdf   open the PDF in the system viewer\n\
                 --html  serve the HTML and open it in the browser; it reloads itself\n\n\
         --pptx     a PowerPoint deck: text as text boxes, steps as click animations
         --handout  one page per slide (its final step) in PDF/SVG/PNG\n\
         --force    write outputs even when there are errors\n\
         --strict   warnings are errors\n\
         --embed    HTML: the images inside the one file; without it, photos and other\n\
                    raster images are files in <deck>.assets/ beside the HTML"
    );
    ExitCode::from(2)
}

fn parse_args() -> Option<Args> {
    let mut it = std::env::args().skip(1);
    let cmd = it.next()?;
    let mut a = Args { cmd, input: PathBuf::new(), out: None, formats: vec![], handout: false, force: false, strict: false, port: 8000, theme: None, embed: false };
    while let Some(x) = it.next() {
        match x.as_str() {
            "-o" => a.out = Some(PathBuf::from(it.next()?)),
            "--handout" => a.handout = true,
            "--force" => a.force = true,
            "--strict" => a.strict = true,
            "--embed" => a.embed = true,
            "--port" => a.port = it.next()?.parse().ok()?,
            "--theme" => a.theme = Some(it.next()?),
            f if f.starts_with("--") && FORMATS.contains(&&f[2..]) => a.formats.push(f[2..].to_string()),
            f if f.starts_with('-') => return None,
            f => a.input = PathBuf::from(f),
        }
    }
    if a.input.as_os_str().is_empty() {
        return None;
    }
    if a.formats.is_empty() {
        a.formats = if a.cmd == "watch" { vec!["pdf".into()] } else { vec!["pdf".into(), "html".into(), "json".into()] };
    }
    Some(a)
}

fn main() -> ExitCode {
    if std::env::args().nth(1).as_deref() == Some("theme") {
        return theme_cmd(std::env::args().nth(2).as_deref());
    }
    if std::env::args().nth(1).as_deref() == Some("lsp") {
        return lsp::run();
    }
    if std::env::args().nth(1).as_deref() == Some("complete") {
        return complete_cmd(&std::env::args().skip(2).collect::<Vec<_>>());
    }
    let Some(args) = parse_args() else { return usage() };
    match args.cmd.as_str() {
        "build" | "check" => compile_in(&mut Session::new(Search::from_env()), &args, false).code,
        "watch" => watch::run(&args),
        "new" => new_deck(&args),
        _ => usage(),
    }
}

/// The deck `mekuru new` writes: short enough to keep as it is or replace.
/// Without a theme the deck takes the one its `mekuru.toml` names, or the default.
fn template(title: &str, theme: Option<&str>) -> String {
    let theme = theme.map(|t| format!("theme: {t}\n")).unwrap_or_default();
    format!(
        "---\n\
         mekuru: {}\n\
         title: {title}\n\
         {theme}\
         ---\n\
         \n\
         --- title\n\
         \n\
         # {title}\n\
         \n\
         名前\n\
         \n\
         ---\n\
         \n\
         ## はじめに\n\
         \n\
         - 箇条書きはこのように書きます\n\
         - 数式は $E = mc^2$ のように書けます\n\
         \n\
         ::: notes\n\
         発表者ノート（HTML で N キー）。書き方は https://github.com/petitstrawberry/mekuru/blob/main/docs/reference.md\n\
         :::\n",
        theme::MEKURU_SYNTAX
    )
}

/// `mekuru theme`: the built-in themes, or one of them as a file.
/// `mekuru theme`: the themes a deck here can name, or one of them as a file.
fn theme_cmd(name: Option<&str>) -> ExitCode {
    let project = match project::load(Path::new("."), &Search::from_env()) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::from(1);
        }
    };
    let found = theme_file::named_in(&project.theme_dirs);
    let about = |text: &str| text.lines().next().and_then(|l| l.strip_prefix("# ")).unwrap_or("").to_string();
    let Some(name) = name else {
        for (n, text) in theme_file::BUILTIN {
            println!("{n:10} {}", about(text));
        }
        for (n, p) in &found {
            let text = std::fs::read_to_string(p).unwrap_or_default();
            println!("{n:10} {}  ({})", about(&text), p.display());
        }
        eprintln!("\nmekuru theme NAME > my.toml writes one out; then theme: ./my.toml in the deck");
        return ExitCode::SUCCESS;
    };
    if let Some((_, text)) = theme_file::BUILTIN.iter().find(|(n, _)| *n == name) {
        print!("{text}");
        return ExitCode::SUCCESS;
    }
    if let Some((_, p)) = found.iter().find(|(n, _)| n == name) {
        match std::fs::read_to_string(p) {
            Ok(text) => {
                print!("{text}");
                return ExitCode::SUCCESS;
            }
            Err(e) => {
                eprintln!("error: cannot read {}: {e}", p.display());
                return ExitCode::from(1);
            }
        }
    }
    let mut names: Vec<&str> = theme::THEMES.to_vec();
    names.extend(found.iter().map(|(n, _)| n.as_str()));
    eprintln!("error: there is no theme `{name}`\n  = hint: {}", source::hint_for(name, &names));
    ExitCode::from(1)
}

/// `mekuru complete deck.md --at LINE:COLUMN`, the text on standard input:
/// prints `{"replace": N, "items": [...]}`, where the chosen item's `insert`
/// replaces the N UTF-16 units before the place.
fn complete_cmd(args: &[String]) -> ExitCode {
    let mut deck = None;
    let mut at = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--at" => at = it.next().and_then(|v| v.split_once(':')).and_then(|(l, c)| Some((l.parse::<usize>().ok()?, c.parse::<usize>().ok()?))),
            f if f.starts_with('-') => return usage(),
            f => deck = Some(PathBuf::from(f)),
        }
    }
    let (Some(deck), Some((line, column))) = (deck, at) else { return usage() };
    let mut text = String::new();
    if let Err(e) = std::io::Read::read_to_string(&mut std::io::stdin(), &mut text) {
        eprintln!("error: cannot read the deck's text from standard input: {e}");
        return ExitCode::from(1);
    }
    let c = Session::new(Search::from_env()).complete(&text, lsp::offset_at(&text, line, column), &deck);
    let items: Vec<serde_json::Value> = c.items.iter().map(|i| serde_json::json!({ "label": i.label, "insert": i.insert, "detail": i.detail, "kind": i.kind.name() })).collect();
    println!("{}", serde_json::json!({ "replace": text[c.start..c.end].encode_utf16().count(), "items": items }));
    ExitCode::SUCCESS
}

fn new_deck(args: &Args) -> ExitCode {
    let theme = args.theme.as_deref();
    let path = &args.input;
    let dir = path.parent().map(Path::to_path_buf).unwrap_or_default();
    if let Some(theme) = theme {
        if theme_file::is_path(theme) {
            // The deck names the file relative to itself.
            if !dir.join(theme).is_file() {
                eprintln!("error: there is no theme file {}\n  = hint: a theme file is named relative to the deck", dir.join(theme).display());
                return ExitCode::from(1);
            }
        } else if !theme::THEMES.contains(&theme) {
            let dirs = project::load(&dir, &Search::from_env()).map(|p| p.theme_dirs).unwrap_or_default();
            if theme_file::find_named(theme, &dirs).is_none() {
                let found = theme_file::named_in(&dirs);
                let mut names: Vec<&str> = theme::THEMES.to_vec();
                names.extend(found.iter().map(|(n, _)| n.as_str()));
                eprintln!("error: there is no theme `{theme}`\n  = hint: {}", source::hint_for(theme, &names));
                return ExitCode::from(1);
            }
        }
    }
    let title = path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let file = std::fs::OpenOptions::new().write(true).create_new(true).open(path);
    let mut file = match file {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            eprintln!("error: {} already exists; mekuru new never overwrites a file", path.display());
            return ExitCode::from(1);
        }
        Err(e) => {
            eprintln!("error: cannot write {}: {e}", path.display());
            return ExitCode::from(1);
        }
    };
    if let Err(e) = std::io::Write::write_all(&mut file, template(&title, theme).as_bytes()) {
        eprintln!("error: cannot write {}: {e}", path.display());
        return ExitCode::from(1);
    }
    eprintln!("wrote {}\nnext: mekuru watch {}", path.display(), path.display());
    ExitCode::SUCCESS
}

/// The result of one compilation.
pub struct Outcome {
    pub code: ExitCode,
    /// Whether outputs were written.
    pub wrote: bool,
    /// The report, without colour.
    pub log: String,
    /// Files the build read, to watch for changes.
    pub inputs: Vec<PathBuf>,
}

/// One build in a session of its own; plugins get 2 s in tests.
#[cfg(test)]
fn compile(args: &Args, live: bool) -> Outcome {
    let mut s = Session::new(Search::from_env());
    #[cfg(feature = "plugins")]
    s.set_plugin_time_limit(std::time::Duration::from_secs(2));
    compile_in(&mut s, args, live)
}

/// One frame's SVG as PNG bytes, at the SVG's own size. A frame is
/// self-contained — glyphs are outlines in its `<defs>` and pictures are
/// `data:` URIs — so it needs no font and reads no file: a non-`data:` image
/// href is dropped, never followed.
fn svg_frame_png(svg: &str) -> Result<Vec<u8>, String> {
    let opt = usvg::Options {
        resources_dir: None,
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: usvg::ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    };
    let tree = usvg::Tree::from_data(svg.as_bytes(), &opt).map_err(|e| format!("cannot read its SVG: {e}"))?;
    let size = tree.size();
    let (w, h) = ((size.width().round() as u32).max(1), (size.height().round() as u32).max(1));
    out_pptx::tree_png(&tree, w, h)
}

/// Builds the deck and writes what it asked for (`live`: the HTML reloads
/// itself under `mekuru watch`).
fn compile_in(session: &mut Session, args: &Args, live: bool) -> Outcome {
    let build = args.cmd != "check";
    let formats: Vec<Format> = if !build {
        Vec::new()
    } else {
        args.formats
            .iter()
            .map(|f| match f.as_str() {
                "pdf" => Format::Pdf,
                "html" => Format::Html,
                "json" => Format::Json,
                "pptx" => Format::Pptx,
                // PNG is drawn from the SVG, in-process.
                "svg" | "png" => Format::Svg,
                _ => unreachable!(),
            })
            .fold(Vec::new(), |mut v, f| {
                if !v.contains(&f) {
                    v.push(f);
                }
                v
            })
    };
    let mut out = session.compile(&args.input, &Options { formats, handout: args.handout, force: args.force, strict: args.strict });
    let mut produced = Vec::new();
    let mut failed = Vec::new();
    let has_outputs = out.pdf.is_some() || out.html.is_some() || out.json.is_some() || out.pptx.is_some() || !out.svg.is_empty();
    if build && has_outputs {
        let out_dir = args.out_dir();
        let stem = args.input.file_stem().unwrap_or_default().to_string_lossy().to_string();
        if let Err(e) = std::fs::create_dir_all(&out_dir) {
            failed.push(format!("error: cannot create {}: {e}", out_dir.display()));
        } else {
            let write = |p: PathBuf, bytes: &[u8], produced: &mut Vec<PathBuf>, failed: &mut Vec<String>| match std::fs::write(&p, bytes) {
                Ok(()) => produced.push(p),
                Err(e) => failed.push(format!("error: cannot write {}: {e}", p.display())),
            };
            for f in &args.formats {
                match f.as_str() {
                    "pdf" => {
                        if let Some(b) = &out.pdf {
                            write(out_dir.join(format!("{stem}.pdf")), b, &mut produced, &mut failed);
                        }
                    }
                    "html" => {
                        if let Some(h) = &out.html {
                            // The images beside the page, in a folder of mekuru's own: what
                            // a build before left there goes.
                            let dir = format!("{stem}.assets");
                            let _ = std::fs::remove_dir_all(out_dir.join(&dir));
                            let (h, files) = if args.embed { (h.clone(), Vec::new()) } else { out_svg::link_images(h, &dir) };
                            let h = if live { h.replacen("</body></html>", &format!("{}</body></html>", watch::LIVE_SCRIPT), 1) } else { h };
                            if !files.is_empty() {
                                if let Err(e) = std::fs::create_dir_all(out_dir.join(&dir)) {
                                    failed.push(format!("error: cannot create {}: {e}", out_dir.join(&dir).display()));
                                }
                                for (name, bytes) in &files {
                                    if let Err(e) = std::fs::write(out_dir.join(name), bytes) {
                                        failed.push(format!("error: cannot write {}: {e}", out_dir.join(name).display()));
                                    }
                                }
                                produced.push(out_dir.join(&dir));
                            }
                            write(out_dir.join(format!("{stem}.html")), h.as_bytes(), &mut produced, &mut failed);
                        }
                    }
                    "json" => {
                        if let Some(j) = &out.json {
                            write(out_dir.join(format!("{stem}.layout.json")), j.as_bytes(), &mut produced, &mut failed);
                        }
                    }
                    "pptx" => {
                        if let Some(b) = &out.pptx {
                            write(out_dir.join(format!("{stem}.pptx")), b, &mut produced, &mut failed);
                        }
                    }
                    "svg" | "png" => {
                        let dir = out_dir.join(f);
                        if let Err(e) = std::fs::create_dir_all(&dir) {
                            failed.push(format!("error: cannot create {}: {e}", dir.display()));
                            continue;
                        }
                        for fr in &out.svg {
                            let base = format!("{stem}-{:02}-{}", fr.slide, fr.step);
                            if f == "svg" {
                                if let Err(e) = std::fs::write(dir.join(format!("{base}.svg")), &fr.svg) {
                                    failed.push(format!("error: cannot write {}: {e}", dir.display()));
                                    break;
                                }
                            } else {
                                match svg_frame_png(&fr.svg) {
                                    Ok(png) => {
                                        if let Err(e) = std::fs::write(dir.join(format!("{base}.png")), &png) {
                                            failed.push(format!("error: cannot write {}: {e}", dir.join(format!("{base}.png")).display()));
                                            break;
                                        }
                                    }
                                    Err(e) => {
                                        failed.push(format!("error: png: {base}: {e}"));
                                        break;
                                    }
                                }
                            }
                        }
                        produced.push(dir);
                    }
                    _ => unreachable!(),
                }
            }
        }
    }
    // What went wrong writing counts as errors, after the deck's own.
    out.errors += failed.len();
    let mut tail = String::new();
    for p in &produced {
        tail.push_str(&format!("  wrote {}\n", p.display()));
    }
    let extra: String = failed.iter().map(|f| format!("{f}\n")).collect();
    let color = std::io::stderr().is_terminal();
    eprint!("{extra}{}{tail}", out.report(color));
    let log = format!("{extra}{}{tail}", out.report(false));
    Outcome { code: if out.errors > 0 { ExitCode::from(1) } else { ExitCode::SUCCESS }, wrote: !produced.is_empty(), log, inputs: out.inputs }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The template must build cleanly under every theme.
    #[test]
    fn template_builds_without_diagnostics() {
        let dir = std::env::temp_dir().join(format!("mekuru-new-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for th in theme::THEMES {
            let input = dir.join(format!("talk-{th}.md"));
            let _ = std::fs::remove_file(&input);
            let a = Args { cmd: "new".into(), input: input.clone(), out: None, formats: vec![], handout: false, force: false, strict: false, port: 0, theme: Some(th.to_string()), embed: false };
            assert_eq!(new_deck(&a), ExitCode::SUCCESS);
            assert_eq!(new_deck(&a), ExitCode::from(1), "must not overwrite");
            let c = Args { cmd: "check".into(), ..a };
            let o = compile(&c, false);
            assert!(o.log.contains("0 error(s), 0 warning(s)"), "{th}: {}", o.log);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A deck takes the nearest mekuru.toml's settings and themes, and its own front matter wins.
    #[test]
    fn decks_share_a_mekuru_toml() {
        let root = std::env::temp_dir().join(format!("mekuru-shared-{}", std::process::id()));
        let deck_dir = root.join("slides/20261209");
        std::fs::create_dir_all(&deck_dir).unwrap();
        std::fs::create_dir_all(root.join("styles")).unwrap();
        std::fs::write(root.join("mekuru.toml"), "[deck]\ntheme = \"talk\"\naspect = \"16:9\"\npaginate = false\nauthor = \"someone\"\n\n[paths]\nthemes = [\"styles\"]\n").unwrap();
        std::fs::write(root.join("styles/talk.toml"), "base = \"lab\"\n").unwrap();
        let input = deck_dir.join("index.md");
        std::fs::write(&input, "---\nmekuru: 1\naspect: 4:3\ndate: 2026-12-09\nevent: a meetup\n---\n\n## x\n").unwrap();
        let a = Args { cmd: "build".into(), input, out: Some(root.join("out")), formats: vec!["json".into()], handout: false, force: false, strict: false, port: 0, theme: None, embed: false };
        let o = compile(&a, false);
        assert!(o.log.contains("0 error(s), 0 warning(s)"), "{}", o.log);
        assert!(o.log.contains("talk.toml, based on lab (built-in)"), "{}", o.log);
        assert!(o.inputs.iter().any(|p| p.ends_with("mekuru.toml")) && o.inputs.iter().any(|p| p.ends_with("styles/talk.toml")));
        let j: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(root.join("out/index.layout.json")).unwrap()).unwrap();
        assert_eq!(j["canvas"]["w"].as_f64(), Some(960.0), "the deck's aspect wins");
        assert!(!j["slides"][0]["tree"].to_string().contains("\"text\":\"1\""), "mekuru.toml's paginate = false applies");
        assert_eq!((j["author"].as_str(), j["date"].as_str(), j["event"].as_str()), (Some("someone"), Some("2026-12-09"), Some("a meetup")));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Components from the example plugins: found through mekuru.toml, run, and
    /// laid out; their files are watched, and a misspelt one is reported.
    #[cfg(feature = "plugins")]
    #[test]
    fn plugins_draw_components() {
        let root = std::env::temp_dir().join(format!("mekuru-plugins-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let plugins = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/plugins");
        std::fs::write(root.join("mekuru.toml"), format!("[paths]\nplugins = [{:?}]\n\n[plugins]\nqrcode = {:?}\n", plugins.display().to_string(), plugins.join("qr.wasm").display().to_string())).unwrap();
        std::fs::write(root.join("sales.csv"), "city,sales\nTokyo,120\nOsaka,80\n").unwrap();
        let input = root.join("deck.md");
        let deck = "---\nmekuru: 1\n---\n\n## a\n\n::: qr {data=\"https://example.com\" #code .step}\n:::\n\n::: qrcode {data=x #renamed}\n:::\n\n---\n\n## b\n\n::: chart.bar\n| k | v |\n|--|--|\n| one | 3 |\n| two | 1 |\n\nCaption here\n:::\n\n::: chart.bar {data=sales.csv}\n:::\n\n---\n\n::: columns\n::: col\n::: chart.bar\n| k | v |\n|--|--|\n| a long label | 47 |\n| b | 12 |\n:::\n:::\n::: col\nright\n:::\n:::\n";
        std::fs::write(&input, deck).unwrap();
        let a = Args { cmd: "build".into(), input: input.clone(), out: Some(root.join("out")), formats: vec!["json".into()], handout: false, force: false, strict: false, port: 0, theme: None, embed: false };
        let o = compile(&a, false);
        assert!(o.log.contains("0 error(s), 0 warning(s)"), "{}", o.log);
        assert!(o.log.contains("plugins: chart ("), "{}", o.log);
        for f in ["chart.wasm", "qr.wasm", "sales.csv", "mekuru.toml"] {
            assert!(o.inputs.iter().any(|p| p.ends_with(f)), "{f} is watched");
        }
        let j = std::fs::read_to_string(root.join("out/deck.layout.json")).unwrap();
        for s in ["Caption here", "Tokyo", "one", "\"code\"", "\"renamed\""] {
            assert!(j.contains(s), "{s} in the layout");
        }
        // Told its column's width and measuring its text with mekuru, the chart
        // ends exactly at the column's edge: (1120 - 40) / 2 from x = 80.
        let v: serde_json::Value = serde_json::from_str(&j).unwrap();
        fn find<'v>(n: &'v serde_json::Value, text: &str) -> Option<&'v serde_json::Value> {
            if n.get("text").and_then(|t| t.as_str()) == Some(text) {
                return Some(n);
            }
            n.get("children")?.as_array()?.iter().find_map(|c| find(c, text))
        }
        let r = &find(&v["slides"][2]["tree"], "47").expect("the value 47")["rect"];
        let right = r[0].as_f64().unwrap() + r[2].as_f64().unwrap();
        assert!((right - 620.0).abs() < 0.5, "the chart ends at {right}");
        std::fs::write(&input, "---\nmekuru: 1\n---\n\n::: chrat.bar\n:::\n").unwrap();
        let o = compile(&a, false);
        assert!(o.log.contains("there is no component `chrat.bar`") && o.log.contains("did you mean `chart`"), "{}", o.log);
        assert!(o.inputs.iter().any(|p| p.ends_with("mekuru.toml")));
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A plugin under WASI gets only what mekuru.toml grants it: files in the
    /// folders named, the real clock and real randomness; never the network.
    #[cfg(feature = "plugins")]
    #[test]
    fn plugins_get_only_what_is_granted() {
        let root = std::env::temp_dir().join(format!("mekuru-grants-{}", std::process::id()));
        std::fs::create_dir_all(root.join("data")).unwrap();
        std::fs::write(root.join("data/hello.txt"), "hi from data").unwrap();
        let probe = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/plugins/probe.wasm");
        let input = root.join("deck.md");
        let a = Args { cmd: "build".into(), input: input.clone(), out: Some(root.join("out")), formats: vec!["json".into()], handout: false, force: true, strict: false, port: 0, theme: None, embed: false };
        // What the probe answers for `.flag`, or its error.
        let run = |grants: &str, flag: &str| -> String {
            std::fs::write(root.join("mekuru.toml"), format!("[plugins.probe]\nfile = {:?}\n{grants}", probe.display().to_string())).unwrap();
            std::fs::write(&input, format!("---\nmekuru: 1\n---\n\n::: probe {{.{flag}}}\n:::\n")).unwrap();
            let _ = std::fs::remove_dir_all(root.join("out"));
            let o = compile(&a, false);
            assert!(o.log.contains(&format!("probe: flags [\"{flag}\"]")), "its printing is shown: {}", o.log);
            if let Some(e) = o.log.lines().find(|l| l.starts_with("error: `probe`")) {
                return e.to_string();
            }
            let j = std::fs::read_to_string(root.join("out/deck.layout.json")).unwrap();
            let v: serde_json::Value = serde_json::from_str(&j).unwrap();
            let mut texts = Vec::new();
            fn walk(v: &serde_json::Value, out: &mut Vec<String>) {
                if let Some(t) = v.get("text").and_then(|t| t.as_str()) {
                    out.push(t.to_string());
                }
                for c in v.get("children").and_then(|c| c.as_array()).into_iter().flatten() {
                    walk(c, out);
                }
            }
            walk(&v["slides"][0]["tree"], &mut texts);
            texts.into_iter().next().unwrap_or_default()
        };
        assert!(run("", "read").contains("No such file"), "no folder by default");
        assert_eq!(run("", "time"), "t=0", "the clock stands still");
        assert_eq!(run("", "hash"), run("", "hash"), "randomness repeats");
        assert!(run("", "net").contains("net:"), "no network");
        let all = "read = [\"data\"]\nclock = true\nrandom = true\n";
        assert_eq!(run(all, "read"), "hi from data");
        assert!(run(all, "escape").contains("No such file"), "only the folder granted");
        assert_ne!(run(all, "time"), "t=0");
        assert_ne!(run(all, "hash"), run(all, "hash"));
        assert!(run(all, "net").contains("net:"), "the network is never granted");
        // A plugin that sleeps past the limit is stopped, and its thread is
        // joined before the build goes on: the build cannot outlast the limit.
        let t = std::time::Instant::now();
        assert!(run("", "sleep").contains("did not finish"));
        assert!(t.elapsed() < std::time::Duration::from_secs(10), "took {:?}", t.elapsed());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A floated figure narrows the blocks beside it and only those.
    #[test]
    fn blocks_flow_around_a_float() {
        let dir = std::env::temp_dir().join(format!("mekuru-float-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/bench.png"), dir.join("b.png")).unwrap();
        let deck = "---\nmekuru: 1\n---\n\n## 回り込み\n\n![](b.png){.right width=0.4}\n\n- 画像の横にある項目は、全幅なら一行に収まる長さでも折り返す\n\n```rust\nlet a_line_of_code_that_is_much_too_wide_for_the_room_beside = 1;\n```\n\n後ろの段落\n";
        let input = dir.join("f.md");
        std::fs::write(&input, deck).unwrap();
        let a = Args { cmd: "build".into(), input, out: Some(dir.join("out")), formats: vec!["json".into()], handout: false, force: false, strict: false, port: 0, theme: None, embed: false };
        let o = compile(&a, false);
        assert!(o.log.contains("0 error(s), 0 warning(s)"), "{}", o.log);
        let j: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join("out/f.layout.json")).unwrap()).unwrap();
        let mut found = Vec::new();
        fn walk(n: &serde_json::Value, out: &mut Vec<(String, [f64; 4])>) {
            if let (Some(role), Some(r)) = (n["role"].as_str(), n["rect"].as_array()) {
                let r: Vec<f64> = r.iter().map(|v| v.as_f64().unwrap()).collect();
                out.push((role.to_string(), [r[0], r[1], r[2], r[3]]));
            }
            for c in n["children"].as_array().into_iter().flatten() {
                walk(c, out);
            }
        }
        walk(&j["slides"][0]["tree"], &mut found);
        let get = |role: &str| found.iter().find(|(r, _)| r == role).unwrap().1;
        let fig = get("figure");
        let code = get("code");
        let item = get("listitem");
        assert!(fig[0] > 600.0, "the figure stands on the right: {fig:?}");
        // One line at full width; beside the figure it needs two.
        assert!(item[1] < fig[1] + fig[3] && item[3] > 1.5 * 43.5, "the item beside it is narrowed: {item:?}");
        assert!(code[1] >= fig[1] + fig[3], "the wide code goes below it: {code:?} {fig:?}");
        assert!(code[2] > 1000.0, "and takes the full width again: {code:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// PNG output is the frame rasterised in-process at its own size: the
    /// PNG signature and the IHDR size are enough to say so.
    #[test]
    fn png_output_is_a_png_at_the_canvas_size() {
        let dir = std::env::temp_dir().join(format!("mekuru-png-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/bench.png"), dir.join("b.png")).unwrap();
        let input = dir.join("deck.md");
        std::fs::write(&input, "---\nmekuru: 1\n---\n\n## 見出し\n\ntext\n\n![](b.png){width=0.3}\n").unwrap();
        let a = Args { cmd: "build".into(), input, out: Some(dir.join("out")), formats: vec!["png".into()], handout: false, force: false, strict: false, port: 0, theme: None, embed: false };
        let o = compile(&a, false);
        assert!(o.log.contains("0 error(s), 0 warning(s)"), "{}", o.log);
        let png = std::fs::read(dir.join("out/png/deck-01-0.png")).unwrap();
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"), "a PNG");
        let size = |at: usize| u32::from_be_bytes(png[at..at + 4].try_into().unwrap());
        assert_eq!((size(16), size(20)), (1280, 720), "the default canvas, the SVG's own size");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

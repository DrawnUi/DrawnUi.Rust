//! SEO Pre-render: `DRAWNUI_PRERENDER=<web folder>` makes `run` / `run_sized` draw the app
//! headless once per exported shell route and write each page's accessibility tree as plain HTML
//! into the built web page (`<folder>/index.html` and `<folder>/<address>/index.html`). The browser
//! shows the canvas over it and removes it once the live overlay exists, so a running app pays
//! nothing for it. `DRAWNUI_SITE_URL=https://example.com/app/` adds canonical links and a sitemap.
//!
//! The same contract as DrawnUi.Net's `ShellPrerender`: same output, rules and errors.

use std::path::{Path, PathBuf};

use crate::skia::surfaces;
use crate::{AccessibilityNode, App, Aria, Frame, Gpu, Host, PageMeta, PageRoute};

const START: &str = "<!--dui-static-->";
const END: &str = "<!--/dui-static-->";
const SITEMAP_MARK: &str = "<!-- drawnui prerender -->";
const ROBOTS_MARK: &str = "# drawnui prerender";
/// Every page the pre-render writes carries it: only such pages are ever replaced or removed.
const GENERATOR: &str = "<meta name=\"generator\" content=\"drawnui prerender\">";
/// Frames to wait for a route to open, then frames to let it settle (fonts, page transition).
const OPEN_FRAMES: usize = 300;
const SETTLE_FRAMES: usize = 60;

/// A page to write: where, its HTML, and what the report says about it.
struct Page {
    route: String,
    slug: String,
    file: PathBuf,
    html: String,
    url: String,
    stats: Stats,
}

#[derive(Default)]
struct Stats {
    chars: usize,
    main: String,
    h1: bool,
}

pub(crate) fn run(title: &str, size: (f64, f64), make: fn() -> Box<dyn App>, out: PathBuf) -> Result<(), String> {
    crate::PRERENDER.set(true);
    let index = out.join("index.html");
    // The built page as it was before the first pre-render: every run starts from it. A page
    // without pre-rendered content is a fresh build and becomes the template.
    let kept = out.join("index.template.html");
    let built = read(&index)?;
    let fresh = !built.contains(START) || !kept.is_file();
    let template = strip(&if fresh { built.clone() } else { read(&kept)? });
    let found = tags(&template);
    for name in ["head", "body"] {
        if !found.iter().any(|t| t.name == name) {
            return Err(format!("{}: no <{name}> tag; the page needs <head> and <body>", index.display()));
        }
    }
    if fresh {
        write(&kept, &built)?;
    }
    let site = std::env::var("DRAWNUI_SITE_URL").ok().filter(|s| !s.trim().is_empty()).map(|s| format!("{}/", s.trim().trim_end_matches('/')));
    // An absolute base names the app's folder for every page: it must be the site's.
    if let (Some(site), Some(href)) = (&site, found.iter().find(|t| t.name == "base").and_then(|t| t.attr("href")).filter(|h| absolute(h))) {
        // Resolved as a browser does: a protocol-relative base takes the site's scheme, a path the
        // site's origin; without the last "/" a browser resolves "page/" next to the folder, not in it.
        let resolved = if let Some(rest) = href.strip_prefix("//") {
            format!("{}//{rest}", site.split("://").next().unwrap_or("https").to_owned() + ":")
        } else if href.contains("://") {
            href.to_owned()
        } else {
            format!("{}{href}", origin(site).trim_end_matches('/'))
        };
        if !resolved.ends_with('/') || resolved != *site {
            return Err(format!("{}: <base href=\"{href}\"> is not the folder of DRAWNUI_SITE_URL {site}; publish with <base href=\"{}\"> or set the real site URL", index.display(), site_path(site)));
        }
    }
    let (w, h) = (size.0.round() as i32, size.1.round() as i32);

    let home_shot = render(make, w, h, None)?;
    if home_shot.shells > 1 {
        println!("drawnui prerender: warning: {} shells, the first one's routes are written", home_shot.shells);
    }
    let home = home_shot.routes.iter().find(|p| p.route.is_empty()).map(|p| p.meta.clone()).unwrap_or_default();

    // Each exported route's folder: the app's address, else one made from its title.
    let mut chosen: Vec<(PageRoute, String)> = Vec::new();
    let mut errors = Vec::new();
    for p in home_shot.routes.iter().filter(|p| !p.route.is_empty() && p.meta.export) {
        let source = if p.meta.address.is_empty() { &p.title } else { &p.meta.address };
        let slug = slugify(source);
        let suggest = || {
            let s = slugify(&p.route);
            if s.is_empty() { format!("page-{}", chosen.len() + 1) } else { s }
        };
        if slug.is_empty() {
            errors.push(format!("route \"{}\": \"{source}\" gives no address (only a-z and 0-9 make one); set one, e.g. PageMeta::new(\"{}\")", p.route, suggest()));
        } else if let Some((other, _)) = chosen.iter().find(|(_, s)| *s == slug) {
            errors.push(format!("route \"{}\": address \"{slug}/\" is already route \"{}\"'s; set another, e.g. PageMeta::new(\"{}\")", p.route, other.route, suggest()));
        } else {
            let file = out.join(&slug).join("index.html");
            if out.join(&slug).is_file() {
                errors.push(format!("route \"{}\": {} is a file, the page needs a folder there; set another address, e.g. PageMeta::new(\"{}-page\")", p.route, out.join(&slug).display(), slug));
            } else if file.is_file() && !read(&file)?.contains(GENERATOR) {
                errors.push(format!("route \"{}\": {} is not a pre-rendered page; set another address, e.g. PageMeta::new(\"{}-page\")", p.route, file.display(), slug));
            } else {
                chosen.push((p.clone(), slug));
            }
        }
    }
    // Our sitemap: sitemap.xml, or sitemap-pages.xml next to a site's own.
    let owned = |path: &Path, mark: &str| !path.is_file() || std::fs::read_to_string(path).unwrap_or_default().contains(mark);
    let sitemap_name = if owned(&out.join("sitemap.xml"), SITEMAP_MARK) { "sitemap.xml" } else { "sitemap-pages.xml" };
    if site.is_some() && !owned(&out.join(sitemap_name), SITEMAP_MARK) {
        errors.push(format!("{}: the site's own sitemap-pages.xml is in the way of the pages' sitemap", out.display()));
    }
    if !errors.is_empty() {
        return Err(errors.join("\n"));
    }

    // Route -> folder for the browser host: clean addresses in its history for these routes.
    let json = pages_json(chosen.iter().map(|(p, s)| (p.route.as_str(), s.as_str())));
    let links: Vec<(String, String)> = chosen.iter().map(|(p, slug)| (slug.clone(), p.title.clone())).collect();
    let has_title = found.iter().any(|t| t.name == "title");
    // The home page keeps the site's own title (and its link preview titles) unless the app set one.
    let home_title = match (home.title.is_empty(), has_title) {
        (false, _) => format!("{} - {title}", home.title),
        (true, true) => String::new(),
        (true, false) => title.to_owned(),
    };
    let home_url = site.clone().unwrap_or_else(|| "./".into());
    let mut pages = Vec::new();
    let (html, stats) = fill(&template, &home_title, &home, &home_shot.nodes, &links, None, site.as_deref(), &json)?;
    pages.push(Page { route: String::new(), slug: String::new(), file: index.clone(), html, url: home_url, stats });
    for (p, slug) in &chosen {
        let shot = render(make, w, h, Some(&p.route))?;
        let page_title = format!("{} - {title}", if p.meta.title.is_empty() { &p.title } else { &p.meta.title });
        let (html, stats) = fill(&template, &page_title, &p.meta, &shot.nodes, &links, Some((slug, &p.route)), site.as_deref(), &json).map_err(|e| format!("route \"{}\": {e}", p.route))?;
        let url = site.as_ref().map_or(format!("{slug}/"), |s| format!("{s}{slug}/"));
        pages.push(Page { route: p.route.clone(), slug: slug.clone(), file: out.join(slug).join("index.html"), html, url, stats });
    }

    // Everything is known to be right: now write.
    let mut written = Vec::new();
    for page in &pages {
        if let Some(dir) = page.file.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        write(&page.file, &page.html)?;
        written.push(page.file.clone());
    }
    remove_stale(&out, &chosen.iter().map(|(_, s)| s.as_str()).collect::<Vec<_>>());

    // Crawlers read the pages' HTML; the app's wasm (megabytes) only slows their renderer down.
    // A site's own robots.txt stays: the run says what it should hold.
    let path = site.as_deref().map_or("/".to_owned(), site_path);
    let disallow = format!("Disallow: {path}*.wasm");
    let mut maps = Vec::new();
    if let Some(site) = &site {
        if sitemap_name != "sitemap.xml" {
            maps.push(format!("{site}sitemap.xml"));
        }
        maps.push(format!("{site}{sitemap_name}"));
    }
    let robots = out.join("robots.txt");
    if owned(&robots, ROBOTS_MARK) {
        let lines: String = maps.iter().map(|m| format!("Sitemap: {m}\n")).collect();
        write(&robots, &format!("{ROBOTS_MARK}\nUser-agent: *\n{disallow}\n{lines}"))?;
        written.push(robots);
    } else {
        let own = std::fs::read_to_string(&robots).unwrap_or_default();
        for line in std::iter::once(disallow.clone()).chain(maps.iter().map(|m| format!("Sitemap: {m}"))) {
            if !own.contains(&line) {
                println!("drawnui prerender: robots.txt is the site's own: add \"{line}\"");
            }
        }
    }
    if let Some(site) = &site {
        let urls: String = pages.iter().map(|p| format!("  <url><loc>{}</loc></url>\n", esc(&p.url))).collect();
        let file = out.join(sitemap_name);
        write(&file, &format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{SITEMAP_MARK}\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n{urls}</urlset>\n"))?;
        written.push(file);
        if path != "/" {
            println!("drawnui prerender: the site lives under {path}: crawlers read robots.txt only at the origin's root, so put its lines and the Sitemap lines into {}robots.txt", origin(site));
        }
    }
    // Precompressed copies of files just written are stale: the server would send the old page.
    for file in &written {
        for ext in ["br", "gz"] {
            let mut name = file.clone().into_os_string();
            name.push(format!(".{ext}"));
            std::fs::remove_file(PathBuf::from(name)).ok();
        }
    }

    let home_main = pages[0].stats.main.clone();
    for (i, page) in pages.iter().enumerate() {
        let mut warnings = Vec::new();
        if page.stats.chars == 0 {
            warnings.push("empty page");
        } else if i > 0 && page.stats.main == home_main {
            warnings.push("same text as home");
        }
        if !page.stats.h1 {
            warnings.push("no heading");
        }
        let status = if warnings.is_empty() { "ok".to_owned() } else { format!("warning: {}", warnings.join(", ")) };
        let route = if page.route.is_empty() { "(home)" } else { &page.route };
        println!("drawnui prerender: {route} {}/ {} {} chars {status}", page.slug, page.url, page.stats.chars);
    }
    println!("drawnui prerender: {} pages in {}", pages.len(), out.display());
    Ok(())
}

/// Route -> folder as JSON for a script element: "<" written as \u003C, so no text closes it.
fn pages_json<'a>(pages: impl Iterator<Item = (&'a str, &'a str)>) -> String {
    let map: serde_json::Map<String, serde_json::Value> = pages.map(|(r, s)| (r.to_owned(), serde_json::Value::String(s.to_owned()))).collect();
    serde_json::to_string(&map).unwrap_or_default().replace('<', "\\u003C")
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn write(path: &Path, text: &str) -> Result<(), String> {
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Removes pages an earlier run wrote for routes no longer exported (their folder too when
/// nothing else is in it). Files the pre-render did not write stay.
fn remove_stale(out: &Path, slugs: &[&str]) {
    let Ok(dirs) = std::fs::read_dir(out) else { return };
    for dir in dirs.flatten().map(|d| d.path()).filter(|d| d.is_dir()) {
        let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or_default().to_owned();
        let file = dir.join("index.html");
        if slugs.contains(&name.as_str()) || !std::fs::read_to_string(&file).is_ok_and(|t| t.contains(GENERATOR)) {
            continue;
        }
        for f in ["index.html", "index.html.br", "index.html.gz"] {
            std::fs::remove_file(dir.join(f)).ok();
        }
        std::fs::remove_dir(&dir).ok();
    }
}

/// The path part of a site URL, with its slashes: "https://a.com/app/" gives "/app/".
fn site_path(site: &str) -> String {
    let rest = site.split_once("://").map_or(site, |(_, r)| r);
    rest.find('/').map_or("/".to_owned(), |i| rest[i..].to_owned())
}

fn origin(site: &str) -> String {
    let path = site_path(site);
    site[..site.len() - path.len()].to_owned() + "/"
}

struct Shot {
    nodes: Vec<AccessibilityNode>,
    routes: Vec<PageRoute>,
    shells: usize,
}

/// Opens a fresh app at `route` (`None`: its root page), waits until its shell shows that route,
/// lets it settle and answers its last accessibility snapshot and its routes.
fn render(make: fn() -> Box<dyn App>, w: i32, h: i32, route: Option<&str>) -> Result<Shot, String> {
    let mut app = make();
    let mut host = Host { accessibility_on: true, history_on: true, ..Host::default() };
    app.init(&mut host);
    app.location(&route.map_or(String::new(), |r| format!("#/{r}")), None);
    let mut surface = surfaces::raster_n32_premul((w.max(1), h.max(1))).expect("raster surface");
    let mut gpu = Gpu::raster();
    let mut nodes = Vec::new();
    let mut opened = None;
    for i in 0..OPEN_FRAMES + SETTLE_FRAMES {
        for (id, url) in std::mem::take(&mut host.requests) {
            // Remote files and missing ones arrive empty: the text is what counts here.
            app.asset(id, crate::host_desktop::read_app_file(&url).unwrap_or_default());
        }
        // Pictures are not needed for the text; left unanswered they stay quiet.
        host.images.clear();
        host.image_cancels.clear();
        host.bakes.clear();
        let mut frame = Frame { surface: &mut surface, gpu: &mut gpu, width: w as f32, height: h as f32, scale: 1.0, time_ms: i as f64 * 1000.0 / 60.0, host: &mut host };
        app.frame(&mut frame);
        if let Some(n) = host.accessibility.take() {
            nodes = n;
        }
        if opened.is_none() && app.page_shell().1.as_deref() == route {
            opened = Some(i);
        }
        match opened {
            Some(at) if i >= at + SETTLE_FRAMES => break,
            None if i >= OPEN_FRAMES => break,
            _ => {}
        }
    }
    if opened.is_none() {
        return Err(format!("route \"{}\" did not open within {OPEN_FRAMES} frames", route.unwrap_or_default()));
    }
    let (shells, _) = app.page_shell();
    Ok(Shot { nodes, routes: app.page_routes(), shells })
}

/// The template without an earlier pre-render (the script can run on its own output).
fn strip(page: &str) -> String {
    let mut s = page.to_owned();
    while let (Some(a), Some(b)) = (s.find(START), s.find(END)) {
        if b < a {
            break;
        }
        s.replace_range(a..b + END.len(), "");
    }
    s
}

/// At most `max` characters (Unicode scalars), cut at a word with "…" (not counted).
fn clip(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_owned();
    }
    let cut: String = text.chars().take(max).collect();
    let end = cut.rfind(' ').unwrap_or(cut.len());
    format!("{}…", cut[..end].trim_end_matches([',', ';', ':', '.', ' ']))
}

/// A folder name from a title: lowercase letters and digits, words joined by "-"
/// ("Tooltips & Menus": `tooltips-menus`).
fn slugify(text: &str) -> String {
    let lower = text.to_lowercase();
    let words = lower.split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| !w.is_empty());
    words.collect::<Vec<_>>().join("-")
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// A tag in the page: its byte range (a title, script or style element: to its closing tag),
/// its name and attributes, all names lowercase.
#[derive(Debug)]
struct Tag {
    start: usize,
    end: usize,
    name: String,
    attrs: Vec<(String, String)>,
}

impl Tag {
    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }
    /// A meta tag's `name` or `property`, lowercase.
    fn key(&self) -> Option<String> {
        (self.name == "meta").then(|| self.attr("name").or(self.attr("property")).map(str::to_ascii_lowercase)).flatten()
    }
}

/// The page's tags, in order; comments and the inside of script and style elements are skipped.
fn tags(page: &str) -> Vec<Tag> {
    let b = page.as_bytes();
    let lower = page.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(at) = page[i..].find('<').map(|a| a + i) {
        if page[at..].starts_with("<!--") {
            i = page[at..].find("-->").map_or(b.len(), |e| at + e + 3);
            continue;
        }
        let mut j = at + 1;
        if !b.get(j).is_some_and(u8::is_ascii_alphabetic) {
            i = page[at..].find('>').map_or(b.len(), |e| at + e + 1);
            continue;
        }
        while b.get(j).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'-') {
            j += 1;
        }
        let name = lower[at + 1..j].to_owned();
        let mut attrs = Vec::new();
        loop {
            while b.get(j).is_some_and(u8::is_ascii_whitespace) {
                j += 1;
            }
            match b.get(j) {
                None => break,
                Some(b'>') => {
                    j += 1;
                    break;
                }
                Some(b'/') => {
                    j += 1;
                    continue;
                }
                _ => {}
            }
            let n0 = j;
            while b.get(j).is_some_and(|c| !c.is_ascii_whitespace() && !matches!(c, b'=' | b'>' | b'/')) {
                j += 1;
            }
            let attr = lower[n0..j].to_owned();
            while b.get(j).is_some_and(u8::is_ascii_whitespace) {
                j += 1;
            }
            let mut value = String::new();
            if b.get(j) == Some(&b'=') {
                j += 1;
                while b.get(j).is_some_and(u8::is_ascii_whitespace) {
                    j += 1;
                }
                match b.get(j) {
                    Some(q @ (b'"' | b'\'')) => {
                        let close = page[j + 1..].find(*q as char).map_or(b.len(), |e| j + 1 + e);
                        value = page[j + 1..close.min(b.len())].to_owned();
                        j = (close + 1).min(b.len());
                    }
                    _ => {
                        let v0 = j;
                        while b.get(j).is_some_and(|c| !c.is_ascii_whitespace() && *c != b'>') {
                            j += 1;
                        }
                        value = page[v0..j].to_owned();
                    }
                }
            }
            if attr.is_empty() {
                j += 1;
            } else {
                attrs.push((attr, value));
            }
        }
        let mut end = j;
        if matches!(name.as_str(), "title" | "script" | "style") {
            let close = format!("</{name}");
            if let Some(c) = lower[j..].find(&close) {
                end = lower[j + c..].find('>').map_or(b.len(), |e| j + c + e + 1);
            }
        }
        out.push(Tag { start: at, end, name, attrs });
        i = end;
    }
    out
}

/// A base the page keeps: one that does not depend on the page's own folder.
fn absolute(href: &str) -> bool {
    href.starts_with('/') || href.contains("://")
}

/// The page's HTML: the head gets title, description, canonical, link preview tags (and for a
/// route page its base and route), the body starts with the content and links to every page.
#[allow(clippy::too_many_arguments)]
fn fill(template: &str, title: &str, meta: &PageMeta, nodes: &[AccessibilityNode], routes: &[(String, String)], route: Option<(&str, &str)>, site: Option<&str>, pages: &str) -> Result<(String, Stats), String> {
    let found = tags(template);
    // A page with its own <main> (a site around the canvas) keeps it the only one.
    let (open, close) = if found.iter().any(|t| t.name == "main") { ("<div>", "</div>") } else { ("<main>", "</main>") };
    let mut body = format!("<div id=\"dui-static\" style=\"position:absolute;left:0;top:0;width:100%;z-index:-1\">\n{open}\n");
    let mut stats = Stats::default();
    let mut last = "";
    let mut description = String::new();
    for n in nodes {
        let label = n.label.trim();
        if label.is_empty() || label == last {
            continue;
        }
        last = label;
        let text = esc(label);
        let line = match &*n.role {
            r if r == Aria::HEADING && !stats.h1 => {
                stats.h1 = true;
                format!("<h1>{text}</h1>")
            }
            r if r == Aria::HEADING => format!("<h2>{text}</h2>"),
            r if r == Aria::IMG => format!("<p role=\"img\" aria-label=\"{text}\"></p>"),
            r if r == Aria::BUTTON || r == Aria::LINK || r == Aria::TAB || r == Aria::MENU_ITEM => format!("<button type=\"button\">{text}</button>"),
            r if r == Aria::TEXT_BOX || r == Aria::SEARCH_BOX || r == Aria::SCROLL_BAR || r == Aria::SLIDER => continue,
            _ => {
                if description.is_empty() && meta.description.is_empty() && label.chars().count() > 40 {
                    description = clip(label, 160);
                }
                format!("<p>{text}</p>")
            }
        };
        stats.chars += label.chars().count();
        stats.main.push_str(&line);
        body.push_str(&line);
        body.push('\n');
    }
    body.push_str(close);
    // Links relative to the app's base: home "./", a page "<address>/".
    body.push_str("\n<nav>\n<a href=\"./\">Home</a>\n");
    for (r, t) in routes {
        body.push_str(&format!("<a href=\"{r}/\">{}</a>\n", esc(t)));
    }
    body.push_str("</nav>\n</div>\n");

    let own_description = found.iter().any(|t| t.key().as_deref() == Some("description"));
    if !meta.description.is_empty() {
        meta.description.clone_into(&mut description);
    } else if route.is_none() && own_description {
        // The home page keeps the site's own description.
        description.clear();
    }
    let base = found.iter().find(|t| t.name == "base");
    let keep_base = base.is_some_and(|t| t.attr("href").is_some_and(absolute));
    let write_base = route.is_some() && !keep_base;

    let mut head = format!("{GENERATOR}\n");
    if write_base {
        head.insert_str(0, "<base href=\"../\">\n");
    }
    if let Some((_, r)) = route {
        head.push_str(&format!("<meta name=\"dui-route\" content=\"{}\">\n", esc(r)));
    }
    if !description.is_empty() {
        head.push_str(&format!("<meta name=\"description\" content=\"{}\">\n", esc(&description)));
    }
    let url = site.map(|site| format!("{site}{}", route.map_or(String::new(), |(slug, _)| format!("{slug}/"))));
    if let Some(url) = &url {
        head.push_str(&format!("<link rel=\"canonical\" href=\"{}\">\n", esc(url)));
    }
    // Link previews (Open Graph, X): this page's own title, text, address and picture. A relative
    // picture is made absolute with the site's address (previews need one).
    let image = match &*meta.image {
        "" => String::new(),
        i if i.contains("://") => i.to_owned(),
        i => format!("{}{}", site.unwrap_or(""), i.trim_start_matches('/')),
    };
    let mut shared: Vec<(&str, &str, String)> = Vec::new();
    if !title.is_empty() {
        shared.push(("property", "og:title", title.to_owned()));
        shared.push(("name", "twitter:title", title.to_owned()));
    }
    if !description.is_empty() {
        shared.push(("property", "og:description", description.clone()));
        shared.push(("name", "twitter:description", description.clone()));
    }
    if let Some(url) = &url {
        shared.push(("property", "og:url", url.clone()));
    }
    // A new picture's size and text from the template would describe the old one.
    let mut dropped: Vec<&str> = Vec::new();
    if !image.is_empty() {
        let alt = if meta.image_alt.is_empty() { title.to_owned() } else { meta.image_alt.clone() };
        shared.push(("property", "og:image", image.clone()));
        shared.push(("name", "twitter:image", image));
        if !alt.is_empty() {
            shared.push(("property", "og:image:alt", alt.clone()));
            shared.push(("name", "twitter:image:alt", alt));
        }
        dropped.extend(["og:image:width", "og:image:height", "og:image:alt", "twitter:image:alt"]);
    }
    for (attr, key, value) in &shared {
        head.push_str(&format!("<meta {attr}=\"{key}\" content=\"{}\">\n", esc(value)));
    }
    head.push_str(&format!("<script type=\"application/json\" id=\"dui-pages\">{pages}</script>\n"));
    if !title.is_empty() {
        head.push_str(&format!("<title>{}</title>\n", esc(title)));
    }

    // The template's own tags that the page's replace.
    let replaced = |t: &Tag| match t.name.as_str() {
        "title" => !title.is_empty(),
        "base" => write_base,
        "link" => url.is_some() && t.attr("rel").is_some_and(|r| r.split_ascii_whitespace().any(|r| r.eq_ignore_ascii_case("canonical"))),
        "meta" => t.key().is_some_and(|k| (k == "description" && !description.is_empty()) || shared.iter().any(|(_, s, _)| *s == k) || dropped.contains(&k.as_str())),
        _ => false,
    };
    let mut page = template.to_owned();
    for t in found.iter().rev().filter(|t| replaced(t)) {
        page.replace_range(t.start..t.end, "");
    }
    let found = tags(&page);
    let head_at = found.iter().find(|t| t.name == "head").map(|t| t.end).ok_or("no <head> tag")?;
    let body_at = found.iter().find(|t| t.name == "body").map(|t| t.end).ok_or("no <body> tag")?;
    page.insert_str(body_at, &format!("\n{START}\n{body}{END}"));
    page.insert_str(head_at, &format!("\n{START}\n{head}{END}"));
    validate(&page, route.is_some(), url.is_some())?;
    Ok((page, stats))
}

/// One of each tag a page may hold once; the ones the pre-render must write are there.
fn validate(page: &str, route: bool, canonical: bool) -> Result<(), String> {
    let found = tags(page);
    let count = |f: &dyn Fn(&Tag) -> bool| found.iter().filter(|t| f(t)).count();
    let mut problems = Vec::new();
    let mut check = |what: &str, n: usize, must: bool| {
        if n > 1 || (must && n == 0) {
            problems.push(format!("{n} {what}"));
        }
    };
    check("<title>", count(&|t| t.name == "title"), true);
    check("<base>", count(&|t| t.name == "base"), route);
    check("canonical links", count(&|t| t.name == "link" && t.attr("rel").is_some_and(|r| r.eq_ignore_ascii_case("canonical"))), canonical);
    let keys = ["description", "og:title", "og:description", "og:url", "og:image", "og:image:alt", "twitter:title", "twitter:description", "twitter:image", "twitter:image:alt"];
    for key in keys {
        check(key, count(&|t| t.key().as_deref() == Some(key)), false);
    }
    if problems.is_empty() { Ok(()) } else { Err(format!("the page would have {}", problems.join(", "))) }
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;

    fn make() -> Box<dyn crate::App> {
        Box::new(Ui::new((), |_: &mut ()| {
            SkiaShell::new()
                .titles([("about", "About us"), ("help", "Help"), ("item", "Item")])
                .page_meta([
                    ("", crate::PageMeta::default().title("Start here")),
                    ("help", crate::PageMeta::new("old-help")),
                    // The last meta of a route counts.
                    ("help", crate::PageMeta::new("how-to").title("How to use it").description("Help text for previews.").image("og/help.jpg")),
                    ("item", crate::PageMeta::default().export(false)),
                ])
                .route("help", |_: &mut (), _| SkiaLayout::column().children((SkiaLabel::new("Help").accessibility_role(Aria::HEADING),)))
                .route("about", |_: &mut (), _| SkiaLayout::column().children((SkiaLabel::new("About").accessibility_role(Aria::HEADING), SkiaLabel::new("About page text, long enough to be the page description."))))
                .route("item", |_: &mut (), _| SkiaLayout::column())
                .root(SkiaLayout::column().children((SkiaLabel::new("Welcome").accessibility_role(Aria::HEADING), SkiaLabel::new("Home <text> & more"))))
        }))
    }

    fn folder(name: &str) -> std::path::PathBuf {
        let out = std::env::temp_dir().join(format!("dui-prerender-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&out).ok();
        std::fs::create_dir_all(&out).unwrap();
        out
    }

    fn read(path: std::path::PathBuf) -> String {
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
    }

    /// The pre-render at a site address; the environment is this process's, so the tests that
    /// set it run one after another.
    fn run_at(site: &str, out: &std::path::Path, make: fn() -> Box<dyn crate::App>) -> Result<(), String> {
        static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _held = LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // SAFETY: tests that read the variable hold the lock.
        unsafe { std::env::set_var("DRAWNUI_SITE_URL", site) };
        super::run("Demo", (400.0, 300.0), make, out.to_path_buf())
    }

    /// Where a link in a page leads: its href resolved against the page's base and address.
    fn resolve(page_url: &str, page: &str, href: &str) -> String {
        let base = super::tags(page).into_iter().find(|t| t.name == "base").and_then(|t| t.attr("href").map(str::to_owned));
        let mut url = page_url.to_owned();
        for step in base.iter().map(String::as_str).chain(std::iter::once(href)) {
            url = join(&url, step);
        }
        url
    }

    fn join(from: &str, href: &str) -> String {
        if href.contains("://") {
            return href.to_owned();
        }
        let (origin, path) = from.split_at(from.find("://").map_or(0, |i| i + 3 + from[i + 3..].find('/').unwrap_or(from.len() - i - 3)));
        let mut parts: Vec<&str> = if href.starts_with('/') { vec![] } else { path.trim_start_matches('/').split('/').collect() };
        parts.pop();
        for seg in href.trim_start_matches('/').split('/') {
            match seg {
                "." => {}
                ".." => {
                    parts.pop();
                }
                s => parts.push(s),
            }
        }
        format!("{origin}/{}", parts.join("/"))
    }

    #[test]
    fn writes_a_page_per_route_with_text_links_and_sitemap() {
        let out = folder("pages");
        std::fs::write(out.join("index.html"), "<html><head><title>x</title><meta\n name=\"description\" content=\"old\" /><link rel=\"canonical\" href=\"https://old/\" /><meta property=\"og:title\" content=\"old\" /><meta property=\"og:image:width\" content=\"1\" /></head><body><canvas></canvas></body></html>").unwrap();
        for _ in 0..2 {
            // Twice: a second run gives the same pages.
            run_at("https://example.com/app", &out, make).unwrap();
        }
        let home = read(out.join("index.html"));
        let about = read(out.join("about-us/index.html"));
        let help = read(out.join("how-to/index.html"));
        let sitemap = read(out.join("sitemap.xml"));
        let robots = read(out.join("robots.txt"));
        assert_eq!(home.matches("dui-static\"").count(), 1, "{home}");
        assert!(home.contains("<h1>Welcome</h1>") && home.contains("<p>Home &lt;text&gt; &amp; more</p>"), "{home}");
        assert!(home.contains("<a href=\"about-us/\">About us</a>") && home.contains("<title>Start here - Demo</title>"), "{home}");
        assert!(about.contains("<p>About page text, long enough to be the page description.</p>"), "{about}");
        assert!(about.contains("<base href=\"../\">") && about.contains("<meta name=\"dui-route\" content=\"about\">") && about.contains("<title>About us - Demo</title>"), "{about}");
        assert!(about.contains("<link rel=\"canonical\" href=\"https://example.com/app/about-us/\">"), "{about}");
        assert!(about.contains("{\"help\":\"how-to\",\"about\":\"about-us\"}") || about.contains("{\"about\":\"about-us\",\"help\":\"how-to\"}"), "{about}");
        assert!(help.contains("<meta property=\"og:title\" content=\"How to use it - Demo\">") && help.contains("<meta name=\"twitter:description\" content=\"Help text for previews.\">"), "{help}");
        assert!(help.contains("<meta property=\"og:image\" content=\"https://example.com/app/og/help.jpg\">") && help.contains("<meta property=\"og:url\" content=\"https://example.com/app/how-to/\">"), "{help}");
        assert!(help.contains("<meta property=\"og:image:alt\" content=\"How to use it - Demo\">") && !help.contains("og:image:width"), "{help}");
        assert_eq!(help.matches("og:title").count(), 1, "{help}");
        assert!(!about.contains("https://old/") && !about.contains("\"old\"") && !about.contains("duiRoute"), "{about}");
        // The page of a route left out, and of the route's earlier address: none.
        assert!(!out.join("item").exists() && !out.join("old-help").exists());
        // Every link of every page stays inside /app/.
        for (url, page) in [("https://example.com/app/", &home), ("https://example.com/app/about-us/", &about)] {
            assert_eq!(resolve(url, page, "./"), "https://example.com/app/", "{page}");
            assert_eq!(resolve(url, page, "how-to/"), "https://example.com/app/how-to/", "{page}");
        }
        assert!(robots.contains("Disallow: /app/*.wasm") && robots.contains("Sitemap: https://example.com/app/sitemap.xml"), "{robots}");
        assert!(sitemap.contains("<loc>https://example.com/app/</loc>") && sitemap.contains("<loc>https://example.com/app/about-us/</loc>") && !sitemap.contains("/item/"), "{sitemap}");
        std::fs::remove_dir_all(&out).ok();
    }

    #[test]
    fn site_root_keeps_an_absolute_base_and_the_sites_own_files() {
        let out = folder("root");
        std::fs::write(out.join("index.html"), "<!DOCTYPE html><HTML><HEAD lang='en'><BASE HREF='/'><TITLE>Mine</TITLE><META NAME='Description' CONTENT='Site text'></HEAD><BODY class='x'><canvas></canvas></BODY></HTML>").unwrap();
        std::fs::write(out.join("sitemap.xml"), "<urlset>own</urlset>").unwrap();
        std::fs::write(out.join("robots.txt"), "User-agent: *\nAllow: /\n").unwrap();
        std::fs::write(out.join("index.html.br"), "old").unwrap();
        std::fs::create_dir_all(out.join("about-us")).unwrap();
        std::fs::write(out.join("about-us/index.html.gz"), "old").unwrap();
        // A page an earlier run wrote for a route that is gone, and a folder of the site's own.
        std::fs::create_dir_all(out.join("gone")).unwrap();
        std::fs::write(out.join("gone/index.html"), super::GENERATOR).unwrap();
        std::fs::create_dir_all(out.join("keep")).unwrap();
        std::fs::write(out.join("keep/index.html"), "mine").unwrap();
        run_at("https://example.com/", &out, make).unwrap();
        let home = read(out.join("index.html"));
        let about = read(out.join("about-us/index.html"));
        // The site's own base, title and description stay, once each.
        assert_eq!(about.matches("<base").count() + about.matches("<BASE").count(), 1, "{about}");
        assert!(home.contains("<title>Start here - Demo</title>") && !home.contains("Mine") && home.contains("CONTENT='Site text'"), "{home}");
        assert!(!out.join("gone").exists() && read(out.join("keep/index.html")) == "mine");
        assert!(!about.contains("Site text") && about.contains("<meta name=\"description\" content=\"About page text"), "{about}");
        assert_eq!(resolve("https://example.com/about-us/", &about, "how-to/"), "https://example.com/how-to/");
        assert_eq!(read(out.join("sitemap.xml")), "<urlset>own</urlset>");
        assert!(read(out.join("sitemap-pages.xml")).contains("<loc>https://example.com/how-to/</loc>"));
        assert_eq!(read(out.join("robots.txt")), "User-agent: *\nAllow: /\n");
        assert!(!out.join("index.html.br").exists() && !out.join("about-us/index.html.gz").exists());
        std::fs::remove_dir_all(&out).ok();
    }

    #[test]
    fn single_quoted_description_is_replaced_not_doubled() {
        let page = "<html><head><meta name='description' content='old'><title>t</title></head><body></body></html>";
        let meta = crate::PageMeta::default().description("New text");
        let (out, _) = super::fill(page, "T", &meta, &[], &[], Some(("a", "a")), Some("https://e.com/"), "{}").unwrap();
        assert!(!out.contains("'old'") && out.matches("name=\"description\"").count() == 1, "{out}");
    }

    #[test]
    fn missing_head_is_an_error_before_anything_is_written() {
        let out = folder("nohead");
        std::fs::write(out.join("index.html"), "<html><body><canvas></canvas></body></html>").unwrap();
        assert!(run_at("", &out, make).unwrap_err().contains("<head>"));
        assert!(!out.join("about-us").exists() && !out.join("robots.txt").exists());
        std::fs::remove_dir_all(&out).ok();
    }

    #[test]
    fn empty_and_duplicate_addresses_and_foreign_pages_fail_with_the_route() {
        fn clash() -> Box<dyn crate::App> {
            Box::new(Ui::new((), |_: &mut ()| {
                SkiaShell::new()
                    .titles([("tokyo", "東京"), ("a", "A+B"), ("b", "A B")])
                    .route("tokyo", |_: &mut (), _| SkiaLayout::column())
                    .route("a", |_: &mut (), _| SkiaLayout::column())
                    .route("b", |_: &mut (), _| SkiaLayout::column())
                    .root(SkiaLayout::column())
            }))
        }
        let out = folder("clash");
        std::fs::write(out.join("index.html"), "<html><head></head><body></body></html>").unwrap();
        let e = run_at("", &out, clash).unwrap_err();
        assert!(e.contains("route \"tokyo\"") && e.contains("PageMeta::new(\"tokyo\")") && e.contains("route \"b\""), "{e}");
        assert!(!out.join("a-b").exists());
        fn mine() -> Box<dyn crate::App> {
            Box::new(Ui::new((), |_: &mut ()| SkiaShell::new().titles([("a", "Docs")]).route("a", |_: &mut (), _| SkiaLayout::column()).root(SkiaLayout::column())))
        }
        std::fs::create_dir_all(out.join("docs")).unwrap();
        std::fs::write(out.join("docs/index.html"), "<html>the site's own docs</html>").unwrap();
        let e = run_at("", &out, mine).unwrap_err();
        assert!(e.contains("route \"a\"") && e.contains("docs-page"), "{e}");
        assert_eq!(read(out.join("docs/index.html")), "<html>the site's own docs</html>");
        // A file where the page's folder must go: stopped before the home page is written.
        std::fs::remove_dir_all(out.join("docs")).unwrap();
        std::fs::write(out.join("docs"), "a file").unwrap();
        let before = read(out.join("index.html"));
        let e = run_at("", &out, mine).unwrap_err();
        assert!(e.contains("route \"a\"") && e.contains("is a file"), "{e}");
        assert_eq!(read(out.join("index.html")), before);
        std::fs::remove_dir_all(&out).ok();
    }

    #[test]
    fn home_without_a_title_keeps_the_pages_own() {
        let page = "<html><head><title>Mine</title><meta property=\"og:title\" content=\"Mine card\" /></head><body><canvas></canvas></body></html>";
        let (out, _) = super::fill(page, "", &crate::PageMeta::default(), &[], &[], None, Some("https://example.com/"), "{}").unwrap();
        assert!(out.contains("<title>Mine</title>") && out.contains("content=\"Mine card\""), "{out}");
        assert_eq!(out.matches("og:title").count(), 1, "{out}");
    }

    #[test]
    fn pages_json_cannot_close_its_script() {
        let json = super::pages_json([("x</script>", "odd")].into_iter());
        assert_eq!(json, "{\"x\\u003C/script>\":\"odd\"}");
    }

    #[test]
    fn description_counts_characters() {
        let clipped = super::clip(&"word ".repeat(60), 160);
        assert!(clipped.ends_with('…') && clipped.chars().count() <= 161, "{clipped}");
        fn cjk() -> Box<dyn crate::App> {
            Box::new(Ui::new((), |_: &mut ()| {
                SkiaShell::new().titles([("t", "Tokyo")]).route("t", |_: &mut (), _| SkiaLayout::column().children((SkiaLabel::new(&"東".repeat(41)),))).root(SkiaLayout::column())
            }))
        }
        let out = folder("cjk");
        std::fs::write(out.join("index.html"), "<html><head></head><body></body></html>").unwrap();
        run_at("", &out, cjk).unwrap();
        let page = read(out.join("tokyo/index.html"));
        assert!(page.contains(&format!("<meta name=\"description\" content=\"{}\">", "東".repeat(41))), "{page}");
        std::fs::remove_dir_all(&out).ok();
    }


    /// An app whose shell never shows one of its routes (here: the browser address is ignored).
    struct NeverOpens(Box<dyn crate::App>);

    impl crate::App for NeverOpens {
        fn init(&mut self, host: &mut crate::Host) {
            self.0.init(host)
        }
        fn frame(&mut self, frame: &mut crate::Frame) -> bool {
            self.0.frame(frame)
        }
        fn asset(&mut self, id: u32, bytes: Vec<u8>) {
            self.0.asset(id, bytes)
        }
        fn page_routes(&self) -> Vec<crate::PageRoute> {
            self.0.page_routes()
        }
        fn page_shell(&self) -> (usize, Option<String>) {
            self.0.page_shell()
        }
    }

    #[test]
    fn a_route_that_never_opens_stops_the_run_before_anything_is_written() {
        fn stuck() -> Box<dyn crate::App> {
            Box::new(NeverOpens(make()))
        }
        let out = folder("stuck");
        let page = "<html><head><title>x</title></head><body></body></html>";
        std::fs::write(out.join("index.html"), page).unwrap();
        let e = run_at("", &out, stuck).unwrap_err();
        assert!(e.contains("route \"") && e.contains("did not open"), "{e}");
        // Only the untouched template copy: no page, robots or sitemap.
        assert_eq!(read(out.join("index.html")), page);
        assert!(!out.join("about-us").exists() && !out.join("how-to").exists() && !out.join("robots.txt").exists());
        std::fs::remove_dir_all(&out).ok();
    }


    #[test]
    fn an_absolute_base_must_name_the_sites_folder() {
        let at = |base: &str, site: &str| {
            let out = folder("base");
            let page = format!("<html><head><base href=\"{base}\"><title>x</title></head><body></body></html>");
            std::fs::write(out.join("index.html"), &page).unwrap();
            let result = run_at(site, &out, make);
            if result.is_err() {
                assert_eq!(read(out.join("index.html")), page);
                assert!(!out.join("about-us").exists() && !out.join("robots.txt").exists());
            }
            std::fs::remove_dir_all(&out).ok();
            result
        };
        let e = at("/", "https://example.org/app/").unwrap_err();
        assert!(e.contains("<base href=\"/app/\">"), "{e}");
        at("/app/", "https://example.org/app").unwrap();
        // Without the last "/" a browser resolves "pong/" to /pong/.
        assert!(at("/app", "https://example.org/app/").is_err());
        assert!(at("https://example.org/app", "https://example.org/app/").is_err());
        // Protocol-relative: its origin counts.
        assert!(at("//other.org/app/", "https://example.org/app/").is_err());
        at("//example.org/app/", "https://example.org/app/").unwrap();
        at("https://example.org/app/", "https://example.org/app/").unwrap();
        assert!(at("https://cdn.example.net/app/", "https://example.org/app/").is_err());
        at("/", "https://example.org/").unwrap();
    }

}

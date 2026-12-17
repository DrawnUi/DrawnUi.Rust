//! Static pre-render of a web app for search engines: `DRAWNUI_PRERENDER=<web folder>` makes
//! `run` / `run_sized` draw the app headless once per shell route and write each page's
//! accessibility tree as plain HTML into the built web page (`<folder>/index.html` and
//! `<folder>/<route>/index.html`). The browser shows the canvas over it and removes it once the
//! live overlay exists, so a running app pays nothing for it.
//! `DRAWNUI_SITE_URL=https://example.com/app/` adds canonical links and a `sitemap.xml`.

use std::path::PathBuf;

use crate::skia::surfaces;
use crate::{AccessibilityNode, App, Aria, Frame, Gpu, Host};

const START: &str = "<!--dui-static-->";
const END: &str = "<!--/dui-static-->";
const SITEMAP_MARK: &str = "<!-- drawnui prerender -->";

pub(crate) fn run(title: &str, size: (f64, f64), make: fn() -> Box<dyn App>, out: PathBuf) {
    crate::PRERENDER.set(true);
    let page = out.join("index.html");
    // The built page as it was before the first pre-render: every run starts from it. A page
    // without pre-rendered content is a fresh build and becomes the template.
    let kept = out.join("index.template.html");
    let built = std::fs::read_to_string(&page).unwrap_or_else(|e| panic!("DRAWNUI_PRERENDER: {}: {e}", page.display()));
    if !built.contains(START) || !kept.is_file() {
        write(&kept, &built);
    }
    let template = strip(&std::fs::read_to_string(&kept).expect("index.template.html"));
    let site = std::env::var("DRAWNUI_SITE_URL").ok().filter(|s| !s.trim().is_empty()).map(|s| format!("{}/", s.trim_end_matches('/')));
    let (w, h) = (size.0.round() as i32, size.1.round() as i32);

    let (nodes, routes) = render(make, w, h, "");
    let home = routes.iter().find(|p| p.route.is_empty()).map(|p| p.meta.clone()).unwrap_or_default();
    // Each route's folder: the app's address, else one made from its title; only names that can
    // be a folder, each once.
    let mut pages: Vec<(crate::PageRoute, String)> = Vec::new();
    for p in routes.into_iter().filter(|p| !p.route.is_empty()) {
        let slug = slugify(if p.meta.address.is_empty() { &p.title } else { &p.meta.address });
        if !slug.is_empty() && !pages.iter().any(|(_, s)| *s == slug) {
            pages.push((p, slug));
        }
    }
    let links: Vec<(String, String)> = pages.iter().map(|(p, slug)| (slug.clone(), p.title.clone())).collect();
    let mut sitemap = vec![String::new()];
    // The home page keeps the site's own title (and its link preview titles) unless the app set one.
    let home_title = match (home.title.is_empty(), template.contains("<title>")) {
        (false, _) => format!("{} - {title}", home.title),
        (true, true) => String::new(),
        (true, false) => title.to_owned(),
    };
    write(&page, &fill(&template, &home_title, &home, &nodes, &links, "", None, site.as_deref()));
    for (p, slug) in &pages {
        let (nodes, _) = render(make, w, h, &format!("#/{}", p.route));
        let dir = out.join(slug);
        std::fs::create_dir_all(&dir).expect("route folder");
        let page_title = format!("{} - {title}", if p.meta.title.is_empty() { &p.title } else { &p.meta.title });
        write(&dir.join("index.html"), &fill(&template, &page_title, &p.meta, &nodes, &links, "../", Some((slug, &p.route)), site.as_deref()));
        sitemap.push(format!("{slug}/"));
    }
    // Crawlers read the pages' HTML; the app's wasm (megabytes) only makes their renderer give
    // up on the page. A site's own robots.txt stays.
    let robots = out.join("robots.txt");
    if !robots.is_file() || std::fs::read_to_string(&robots).unwrap_or_default().contains(SITEMAP_MARK.trim_start_matches("<!-- ").trim_end_matches(" -->")) {
        let map = site.as_ref().map_or(String::new(), |s| format!("Sitemap: {s}sitemap.xml\n"));
        write(&robots, &format!("# drawnui prerender\nUser-agent: *\nDisallow: /*.wasm\n{map}"));
    }
    if let Some(site) = &site {
        let urls: String = sitemap.iter().map(|p| format!("  <url><loc>{}</loc></url>\n", esc(&format!("{site}{p}")))).collect();
        // A site's own sitemap stays; ours goes next to it for the site to list or merge.
        let name = if out.join("sitemap.xml").is_file() && !std::fs::read_to_string(out.join("sitemap.xml")).unwrap_or_default().contains(SITEMAP_MARK) { "sitemap-pages.xml" } else { "sitemap.xml" };
        write(&out.join(name), &format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n{SITEMAP_MARK}\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\">\n{urls}</urlset>\n"));
    }
    println!("drawnui prerender: {} pages in {}", pages.len() + 1, out.display());
}

fn write(path: &std::path::Path, text: &str) {
    std::fs::write(path, text).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

/// Draws a fresh app at `hash` for five seconds of frames (fonts in, page transitions done) and
/// answers its last accessibility snapshot and its routes.
fn render(make: fn() -> Box<dyn App>, w: i32, h: i32, hash: &str) -> (Vec<AccessibilityNode>, Vec<crate::PageRoute>) {
    let mut app = make();
    let mut host = Host { accessibility_on: true, history_on: true, ..Host::default() };
    app.init(&mut host);
    app.location(hash, None);
    let mut surface = surfaces::raster_n32_premul((w.max(1), h.max(1))).expect("raster surface");
    let mut gpu = Gpu::raster();
    let mut nodes = Vec::new();
    for i in 0..300 {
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
    }
    (nodes, app.page_routes())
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

/// At most `max` characters, cut at a word with "…".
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

/// Removes the tag that holds `needle` (`<meta ... needle ...>`), if any.
fn remove_tag(page: &mut String, needle: &str) {
    let Some(at) = page.find(needle) else { return };
    let (Some(a), Some(b)) = (page[..at].rfind('<'), page[at..].find('>').map(|b| at + b + 1)) else { return };
    page.replace_range(a..b, "");
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// The page's HTML: the head gets title, description, canonical (and for a route page its base
/// and route), the body starts with the content and links to every route.
fn fill(template: &str, title: &str, meta: &crate::PageMeta, nodes: &[AccessibilityNode], routes: &[(String, String)], prefix: &str, route: Option<(&str, &str)>, site: Option<&str>) -> String {
    // A page with its own <main> (a site around the canvas) keeps it the only one.
    let (open, close) = if template.contains("<main") { ("<div>", "</div>") } else { ("<main>", "</main>") };
    let mut body = format!("<div id=\"dui-static\" style=\"position:absolute;left:0;top:0;width:100%;z-index:-1\">\n{open}\n");
    let mut heading = false;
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
            r if r == Aria::HEADING && !heading => {
                heading = true;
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
        body.push_str(&line);
        body.push('\n');
    }
    body.push_str(close);
    body.push_str("\n<nav>\n");
    body.push_str(&format!("<a href=\"{prefix}\">Home</a>\n"));
    for (r, t) in routes {
        body.push_str(&format!("<a href=\"{prefix}{r}/\">{}</a>\n", esc(t)));
    }
    body.push_str("</nav>\n</div>\n");

    if !meta.description.is_empty() {
        meta.description.clone_into(&mut description);
    } else if route.is_none() && template.contains("name=\"description\"") {
        // The home page keeps the site's own description.
        description.clear();
    }
    let mut head = String::new();
    if route.is_some() {
        head.push_str(&format!("<base href=\"{prefix}\">\n"));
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
        i => format!("{}{}", site.unwrap_or(prefix), i.trim_start_matches('/')),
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
    if !image.is_empty() {
        shared.push(("property", "og:image", image.clone()));
        shared.push(("name", "twitter:image", image));
    }
    for (attr, key, value) in &shared {
        head.push_str(&format!("<meta {attr}=\"{key}\" content=\"{}\">\n", esc(value)));
    }
    if let Some((_, r)) = route {
        head.push_str(&format!("<script>window.duiRoute = \"#/{r}\";</script>\n"));
    }

    let mut page = template.to_owned();
    // The template's own description and canonical give way to the page's.
    if !description.is_empty() {
        remove_tag(&mut page, "name=\"description\"");
    }
    if site.is_some() {
        remove_tag(&mut page, "rel=\"canonical\"");
    }
    for (attr, key, _) in &shared {
        remove_tag(&mut page, &format!("{attr}=\"{key}\""));
    }
    // The title: replaced, else added; an empty one keeps the page's own.
    if !title.is_empty() {
        let title_tag = format!("<title>{}</title>", esc(title));
        match (page.find("<title>"), page.find("</title>")) {
            (Some(a), Some(b)) if a < b => page.replace_range(a..b + "</title>".len(), &title_tag),
            _ => head.push_str(&title_tag),
        }
    }
    if let Some(at) = page.find("<head>").map(|a| a + "<head>".len()) {
        page.insert_str(at, &format!("\n{START}\n{head}{END}"));
    }
    if let Some(at) = page.find("<body").and_then(|a| page[a..].find('>').map(|b| a + b + 1)) {
        page.insert_str(at, &format!("\n{START}\n{body}{END}"));
    }
    page
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;

    fn make() -> Box<dyn crate::App> {
        Box::new(Ui::new((), |_: &mut ()| {
            SkiaShell::new()
                .titles([("about", "About us"), ("help", "Help")])
                .page_meta([
                    ("", crate::PageMeta::default().title("Start here")),
                    ("help", crate::PageMeta::new("how-to").title("How to use it").description("Help text for previews.").image("og/help.png")),
                ])
                .route("help", |_: &mut (), _| SkiaLayout::column())
                .route("about", |_: &mut (), _| SkiaLayout::column().children((SkiaLabel::new("About page text, long enough to be the page description."),)))
                .root(SkiaLayout::column().children((SkiaLabel::new("Welcome").accessibility_role(Aria::HEADING), SkiaLabel::new("Home <text> & more"))))
        }))
    }

    #[test]
    fn writes_a_page_per_route_with_text_links_and_sitemap() {
        let out = std::env::temp_dir().join(format!("dui-prerender-{}", std::process::id()));
        std::fs::create_dir_all(&out).unwrap();
        std::fs::write(out.join("index.html"), "<html><head><title>x</title><meta\n name=\"description\" content=\"old\" /><link rel=\"canonical\" href=\"https://old/\" /><meta property=\"og:title\" content=\"old\" /></head><body><canvas></canvas></body></html>").unwrap();
        // SAFETY: only this test reads it, on this thread.
        unsafe { std::env::set_var("DRAWNUI_SITE_URL", "https://example.com/app") };
        for _ in 0..2 {
            // Twice: a second run replaces the first one's content.
            super::run("Demo", (400.0, 300.0), make, out.clone());
        }
        let home = std::fs::read_to_string(out.join("index.html")).unwrap();
        let about = std::fs::read_to_string(out.join("about-us/index.html")).unwrap();
        let sitemap = std::fs::read_to_string(out.join("sitemap.xml")).unwrap();
        let robots = std::fs::read_to_string(out.join("robots.txt")).unwrap();
        assert_eq!(home.matches("dui-static\"").count(), 1, "{home}");
        assert!(home.contains("<h1>Welcome</h1>") && home.contains("<p>Home &lt;text&gt; &amp; more</p>"), "{home}");
        assert!(home.contains("<a href=\"about-us/\">About us</a>") && home.contains("<title>Start here - Demo</title>"), "{home}");
        assert!(about.contains("<p>About page text, long enough to be the page description.</p>"), "{about}");
        assert!(about.contains("<base href=\"../\">") && about.contains("window.duiRoute = \"#/about\"") && about.contains("<title>About us - Demo</title>"), "{about}");
        assert!(about.contains("<link rel=\"canonical\" href=\"https://example.com/app/about-us/\">"), "{about}");
        let help = std::fs::read_to_string(out.join("how-to/index.html")).unwrap();
        assert!(help.contains("<meta property=\"og:title\" content=\"How to use it - Demo\">") && help.contains("<meta name=\"twitter:description\" content=\"Help text for previews.\">"), "{help}");
        assert!(help.contains("<meta property=\"og:image\" content=\"https://example.com/app/og/help.png\">") && help.contains("<meta property=\"og:url\" content=\"https://example.com/app/how-to/\">"), "{help}");
        assert_eq!(help.matches("og:title").count(), 1, "{help}");
        assert!(help.contains("<title>How to use it - Demo</title>") && help.contains("window.duiRoute = \"#/help\""), "{help}");
        assert!(!about.contains("https://old/") && !about.contains("\"old\""), "{about}");
        std::fs::remove_dir_all(&out).ok();
        assert!(robots.contains("Disallow: /*.wasm") && robots.contains("Sitemap: https://example.com/app/sitemap.xml"), "{robots}");
        assert!(sitemap.contains("<loc>https://example.com/app/</loc>") && sitemap.contains("<loc>https://example.com/app/about-us/</loc>"), "{sitemap}");
    }

    #[test]
    fn home_without_a_title_keeps_the_pages_own() {
        let page = "<html><head><title>Mine</title><meta property=\"og:title\" content=\"Mine card\" /></head><body><canvas></canvas></body></html>";
        let out = super::fill(page, "", &crate::PageMeta::default(), &[], &[], "", None, Some("https://example.com/"));
        assert!(out.contains("<title>Mine</title>") && out.contains("content=\"Mine card\""), "{out}");
        assert_eq!(out.matches("og:title").count(), 1, "{out}");
    }
}

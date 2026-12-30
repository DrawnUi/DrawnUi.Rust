//! SkiaRichLabel: a SkiaLabel whose text is markdown, rendered as spans. The markdown is read by
//! the CommonMark standard (pulldown-cmark, plus `~~strikethrough~~`), as the C# engine reads it
//! with CommonMark.NET.

use std::any::{Any, type_name};

use skia_safe::Color;

use crate::control::{Control, Has};
use crate::controls::label::{LabelBuild, LabelProps, SkiaLabel};
use crate::controls::text_span::TextSpan;
use crate::props;
use crate::tree::{Build, Cx, Mut, Raw};
use crate::types::CacheType;

pub(crate) type LinkTapped = Box<dyn FnMut(Raw<'_>, &mut dyn Any, &mut Cx<'_>, &str)>;

/// Defaults of DrawnUI SkiaRichLabel (ColorLink, ColorCodeBackground, ColorCodeBlock).
const LINK: Color = Color::from_argb(255, 0x64, 0x95, 0xED);
const CODE_BACKGROUND: Color = Color::from_argb(255, 0x69, 0x69, 0x69);
const CODE_BLOCK: Color = Color::from_argb(255, 0x22, 0x22, 0x22);

props!(@table RichLabelProps, RichLabelBuild, RichLabelSet {
    /// false = the text is shown as it is, no parsing.
    markdown_enabled / set_markdown_enabled: bool = true, MEASURE;
    /// The color of `[text](url)` links.
    link_color / set_link_color: Color = LINK, MEASURE;
    /// The color of inline code and code blocks.
    code_text_color / set_code_text_color: Color = Color::WHITE, MEASURE;
    /// The color of `#` headings.
    heading_text_color / set_heading_text_color: Color = Color::WHITE, MEASURE;
    /// Behind the lines of a fenced code block.
    code_block_background_color / set_code_block_background_color: Color = CODE_BLOCK, MEASURE;
    /// Behind inline code.
    code_background_color / set_code_background_color: Color = CODE_BACKGROUND, MEASURE;
    /// The line of `~~strikethrough~~`.
    strikeout_color / set_strikeout_color: Color = Color::RED, MEASURE;
    /// Put before a bullet item.
    prefix_bullet / set_prefix_bullet: String = "\u{2022} ".to_owned(), MEASURE;
    /// `{0}` is replaced by the item number.
    prefix_numbered / set_prefix_numbered: String = "{0}. ".to_owned(), MEASURE;
    /// Links are underlined.
    underline_link / set_underline_link: bool = true, MEASURE;
    /// Points, negative = pixels.
    underline_width / set_underline_width: f32 = -1.0, MEASURE;
});

/// A SkiaLabel whose text is markdown, rendered as spans; a tapped link reports its url.
pub struct SkiaRichLabel {
    label: SkiaLabel,
    /// The markdown style properties; the label properties are reached through `Has<LabelProps>`.
    pub p: RichLabelProps,
    /// What the spans were built from: text, font size, style properties.
    parsed: Option<(String, f32, RichLabelProps)>,
    pub(crate) link_tapped: Option<LinkTapped>,
}

impl SkiaRichLabel {
    /// A rich label with markdown text, cached as Operations.
    #[allow(clippy::new_ret_no_self)]
    pub fn new(text: impl Into<String>) -> Build<SkiaRichLabel> {
        let mut rich = SkiaRichLabel { label: SkiaLabel::default(), p: RichLabelProps::default(), parsed: None, link_tapped: None };
        // C# SkiaRichLabel finds a system font for what the label's fonts lack (MatchCharacter).
        rich.label.p.system_font_fallback = true;
        Build::new(rich).text(text.into()).use_cache(CacheType::Operations)
    }

    /// The label the markdown is rendered into.
    pub fn label(&self) -> &SkiaLabel {
        &self.label
    }

    /// The url and the handler of a tapped link, taken out to run.
    pub(crate) fn take_link_tap(&mut self) -> Option<(String, LinkTapped)> {
        let index = self.label.pending_tap?;
        let tag = self.label.spans.get(index).map(|s| s.tag.as_str()).filter(|t| !t.is_empty())?;
        let handler = self.link_tapped.take()?;
        let url = tag.to_owned();
        self.label.pending_tap = None;
        Some((url, handler))
    }

    fn rebuild(&mut self) {
        let text = &self.label.p.text;
        let font_size = self.label.p.font_size;
        if self.parsed.as_ref().is_some_and(|(t, s, p)| t == text && *s == font_size && *p == self.p) {
            return;
        }
        let mut parser = Parser {
            p: &self.p,
            font_size,
            spans: Vec::new(),
            had_block: false,
            state: Inline::default(),
            in_paragraph: false,
            prefix: None,
            lists: Vec::new(),
            code: None,
            link: None,
            strikes: Vec::new(),
            headings: 0,
            joins: None,
        };
        if !text.is_empty() {
            if self.p.markdown_enabled {
                parser.document(text);
            } else {
                parser.span(text, Inline::default(), |_| {});
            }
        }
        self.label.spans = parser.spans;
        self.parsed = Some((text.clone(), font_size, self.p.clone()));
    }
}

impl Has<LabelProps> for SkiaRichLabel {
    fn part(&self) -> &LabelProps {
        &self.label.p
    }
    fn part_mut(&mut self) -> &mut LabelProps {
        &mut self.label.p
    }
}

impl Has<RichLabelProps> for SkiaRichLabel {
    fn part(&self) -> &RichLabelProps {
        &self.p
    }
    fn part_mut(&mut self) -> &mut RichLabelProps {
        &mut self.p
    }
}

impl Build<SkiaRichLabel> {
    /// Runs when a `[text](url)` link is tapped, with the url.
    // Port: C# LinkTapped
    pub fn on_link_tapped<S: Any>(mut self, mut f: impl FnMut(&mut Mut<'_, SkiaRichLabel>, &mut S, &mut Cx<'_>, &str) + 'static) -> Self {
        self.control_mut().link_tapped = Some(Box::new(move |raw, state, cx, url| {
            let state = state.downcast_mut::<S>().unwrap_or_else(|| panic!("handler expects app state `{}`", type_name::<S>()));
            f(&mut raw.typed(), state, cx, url)
        }));
        self
    }
}

impl Control for SkiaRichLabel {
    fn inner(&self) -> Option<&dyn Control> {
        Some(&self.label)
    }
    fn inner_mut(&mut self) -> Option<&mut dyn Control> {
        Some(&mut self.label)
    }

    /// The spans are built again when the text, the font size or a style property changed.
    fn measure(&mut self, cx: &mut crate::control::LayoutCx, width: f32, height: f32) -> skia_safe::Size {
        self.rebuild();
        self.label.measure(cx, width, height)
    }
}

// ---------------------------------------------------------------- markdown

/// Inline emphasis while walking the markdown.
#[derive(Clone, Copy, Default)]
struct Inline {
    bold: bool,
    italic: bool,
    strike: bool,
    heading: u8,
}

/// Spans from markdown read by the CommonMark standard (pulldown-cmark), the way C#
/// SkiaMarkdownLabel.CommonMark renders its CommonMark.NET tree: blocks one line break apart,
/// list items with their prefix, nested lists without indent, HTML and images as plain text.
struct Parser<'a> {
    p: &'a RichLabelProps,
    font_size: f32,
    spans: Vec<TextSpan>,
    /// Blocks are separated by one line break once something was emitted (C# hadParagraph).
    had_block: bool,
    state: Inline,
    /// Inside a paragraph (written, or the text of a tight list item).
    in_paragraph: bool,
    /// The prefix of the list item whose first paragraph or code block has not started yet.
    prefix: Option<String>,
    /// The next number of each open list, `None` for bullets.
    lists: Vec<Option<u64>>,
    /// The text of a code block being read.
    code: Option<String>,
    /// A link being read: its url and the words of its label.
    link: Option<(String, String)>,
    /// Open strikethroughs: true where the source has `~~` (single tildes do not strike, as in C#).
    strikes: Vec<bool>,
    headings: u8,
    /// The last span is words of this style in the current block: more words of it join it (the
    /// reader hands text over in pieces).
    joins: Option<(bool, bool, bool, u8)>,
}

impl Parser<'_> {
    /// C# AddTextSpan + SpanWithAttributes: one span per fragment carrying the inline state.
    fn span(&mut self, text: &str, state: Inline, modify: impl FnOnce(&mut TextSpan)) {
        if text.is_empty() {
            return;
        }
        let mut span = TextSpan::new(text).is_bold(state.bold).is_italic(state.italic).strikeout(state.strike);
        if state.strike {
            span.strikeout_color = self.p.strikeout_color;
        }
        let bigger = match state.heading {
            1 => Some(9.0),
            2 => Some(4.0),
            3 => Some(2.0),
            _ => None,
        };
        if let Some(bigger) = bigger {
            span.is_bold = true;
            span.font_size = Some(self.font_size + bigger);
            span.text_color = Some(self.p.heading_text_color);
        }
        modify(&mut span);
        self.spans.push(span);
        self.joins = None;
    }

    /// A `\n` appended to the last span (or a span of its own).
    fn line_break(&mut self) {
        match self.spans.last_mut() {
            Some(last) => last.text.push('\n'),
            None => self.span("\n", Inline::default(), |_| {}),
        }
    }

    fn begin_block(&mut self) {
        if self.had_block {
            self.line_break();
        }
        self.had_block = true;
        self.joins = None;
    }

    /// A paragraph starts: the line break before it, then the prefix of its list item.
    fn begin_paragraph(&mut self) {
        self.begin_block();
        self.in_paragraph = true;
        if let Some(prefix) = self.prefix.take() {
            self.span(&prefix, Inline::default(), |_| {});
        }
    }

    /// Words of the text: into the link being read, or a span (a tight list item's text starts its paragraph).
    fn text(&mut self, text: &str) {
        if let Some((_, label)) = self.link.as_mut() {
            label.push_str(text);
            return;
        }
        if let Some(code) = self.code.as_mut() {
            code.push_str(text);
            return;
        }
        if !self.in_paragraph && self.headings == 0 {
            self.begin_paragraph();
        }
        let style = (self.state.bold, self.state.italic, self.state.strike, self.state.heading);
        match self.spans.last_mut() {
            Some(last) if self.joins == Some(style) => last.text.push_str(text),
            _ => self.span(text, self.state, |_| {}),
        }
        self.joins = Some(style);
    }

    fn soft_break(&mut self) {
        if let Some((_, label)) = self.link.as_mut() {
            label.push('\n');
        } else {
            self.line_break();
        }
    }

    fn document(&mut self, text: &str) {
        use pulldown_cmark::{Event, Options, Tag, TagEnd};
        self.headings = 0;
        for (event, range) in pulldown_cmark::Parser::new_ext(text, Options::ENABLE_STRIKETHROUGH).into_offset_iter() {
            match event {
                Event::Start(Tag::Paragraph) => self.begin_paragraph(),
                Event::End(TagEnd::Paragraph) => self.in_paragraph = false,
                Event::Start(Tag::Heading { level, .. }) => {
                    self.prefix = None;
                    self.begin_block();
                    self.headings += 1;
                    self.state.heading = (level as u8).min(3);
                }
                Event::End(TagEnd::Heading(_)) => {
                    self.headings -= 1;
                    self.state.heading = 0;
                }
                Event::Start(Tag::CodeBlock(_)) => {
                    self.in_paragraph = false;
                    self.code = Some(String::new());
                }
                Event::End(TagEnd::CodeBlock) => {
                    let code = self.code.take().unwrap_or_default();
                    let code = code.strip_suffix('\n').unwrap_or(&code);
                    self.begin_block();
                    if let Some(prefix) = self.prefix.take() {
                        self.span(&prefix, Inline::default(), |_| {});
                    }
                    let (color, background) = (self.p.code_text_color, self.p.code_block_background_color);
                    for (n, line) in code.split('\n').enumerate() {
                        if n > 0 {
                            self.line_break();
                        }
                        self.span(line, Inline::default(), |s| {
                            s.text_color = Some(color);
                            s.background_color = Some(background);
                        });
                    }
                }
                Event::Start(Tag::List(start)) => {
                    self.prefix = None;
                    self.in_paragraph = false;
                    self.lists.push(start);
                }
                Event::End(TagEnd::List(_)) => {
                    self.lists.pop();
                    self.in_paragraph = false;
                }
                Event::Start(Tag::Item) => {
                    self.in_paragraph = false;
                    self.prefix = Some(match self.lists.last_mut() {
                        Some(Some(number)) => {
                            *number += 1;
                            self.p.prefix_numbered.replace("{0}", &(*number - 1).to_string())
                        }
                        _ => self.p.prefix_bullet.clone(),
                    });
                }
                Event::End(TagEnd::Item) => {
                    self.in_paragraph = false;
                    self.prefix = None;
                }
                Event::Start(Tag::BlockQuote(_)) | Event::End(TagEnd::BlockQuote(_)) => self.in_paragraph = false,
                Event::Start(Tag::HtmlBlock) => {
                    self.prefix = None;
                    self.in_paragraph = false;
                }
                Event::Html(html) => {
                    // Shown as written, as text (C# CommonMark.NET keeps no HTML spans either).
                    let html = html.strip_suffix('\n').unwrap_or(&html).to_owned();
                    self.text(&html);
                }
                Event::End(TagEnd::HtmlBlock) => self.in_paragraph = false,
                Event::InlineHtml(html) => self.text(&html),
                Event::Start(Tag::Strong) => self.state.bold = true,
                Event::End(TagEnd::Strong) => self.state.bold = false,
                Event::Start(Tag::Emphasis) => self.state.italic = true,
                Event::End(TagEnd::Emphasis) => self.state.italic = false,
                Event::Start(Tag::Strikethrough) => {
                    let double = text[range].starts_with("~~");
                    self.strikes.push(double);
                    if double {
                        self.state.strike = true;
                    } else {
                        self.text("~");
                    }
                }
                Event::End(TagEnd::Strikethrough) => {
                    if self.strikes.pop() == Some(false) {
                        self.text("~");
                    }
                    self.state.strike = self.strikes.contains(&true);
                }
                Event::Start(Tag::Link { dest_url, .. }) => self.link = Some((dest_url.into_string(), String::new())),
                Event::End(TagEnd::Link) => {
                    let Some((url, label)) = self.link.take() else { continue };
                    if !self.in_paragraph && self.headings == 0 {
                        self.begin_paragraph();
                    }
                    let shown = if label.is_empty() { url.clone() } else { label };
                    let (color, underline, width) = (self.p.link_color, self.p.underline_link, self.p.underline_width);
                    self.span(&shown, self.state, |s| {
                        s.tag = url;
                        s.text_color = Some(color);
                        s.underline = underline;
                        s.underline_width = width;
                        s.force_capture_input = true;
                    });
                }
                // An image shows its description as text.
                Event::Start(Tag::Image { .. }) | Event::End(TagEnd::Image) => {}
                Event::Text(words) => self.text(&words),
                Event::Code(code) => {
                    if let Some((_, label)) = self.link.as_mut() {
                        label.push_str(&code);
                        continue;
                    }
                    if !self.in_paragraph && self.headings == 0 {
                        self.begin_paragraph();
                    }
                    let (color, background) = (self.p.code_text_color, self.p.code_background_color);
                    self.span(&code, self.state, |s| {
                        s.text_color = Some(color);
                        s.background_color = Some(background);
                    });
                }
                Event::SoftBreak | Event::HardBreak => self.soft_break(),
                _ => {}
            }
        }
    }
}

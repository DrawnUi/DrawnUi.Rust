//! SkiaLabel: text with its own line breaking (no paragraph library, no ICU). The line layout
//! follows DrawnUi.React SkiaLabel (Tokenize, Segment, LayoutLines, Paint): words are slices of
//! the text, a run is what one font draws, and everything paint needs is built in measure. The
//! Chinese / Japanese break rules and the height limit come from the C# engine.
// Runs are shaped with harfrust (joined Arabic, ligatures, emoji sequences) and laid out right to
// left where the text is. AutoSize: FitHorizontal only; no Fill* alignments.

use std::any::Any;
use std::borrow::Cow;
use std::cell::RefCell;
use std::ops::Range;

use unicode_segmentation::UnicodeSegmentation;

use skia_safe::{Color, Contains, Font, GlyphId, Paint, PaintStyle, Point, Rect, Shader, Size, TextBlob, TextBlobBuilder};

use crate::animators::{self, FrameTick};
use crate::control::{Control, GestureCx, Handled, Has, LayoutCx, PaintCx, part_mut};
use crate::controls::rich_label::SkiaRichLabel;
use crate::controls::text_span::{IntoSpans, TextSpan};
use crate::fonts::Fonts;
use crate::gestures::{Gesture, GestureKind};
use crate::keyboard::{Cursor, KeyEvent, KeyKind};
use crate::paint::create_gradient;
use crate::props;
use crate::shaping::{self, Shaped};
use crate::tree::{Build, ControlId, Cx, Mut, Raw};
use crate::types::{CacheType, Dirty, SkiaGradient, Thickness};

/// Where the lines sit in the label, horizontally or vertically.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TextAlignment {
    #[default]
    Start,
    Center,
    End,
}

/// What happens to text wider than the label. As in DrawnUI for .NET and DrawnUI for React only `NoWrap` differs
/// from `WordWrap`; the three truncation modes wrap too and put the ellipsis at the end of the
/// last line MaxLines or the height allows.
/// How the font size follows the room (DrawnUI AutoSizeType).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum AutoSizeType {
    /// The font size is `font_size`.
    #[default]
    None,
    /// Shrinks the font until every paragraph fits the width on one line, nothing is cut by the
    /// height or `max_lines`, and no line is wider than the label (NoWrap included). Never goes above
    /// `font_size`: a text that fits keeps it, and the size comes back up when the text gets shorter
    /// or the label wider. Character spacing is part of the fit.
    FitHorizontal,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum LineBreakMode {
    NoWrap,
    WordWrap,
    CharacterWrap,
    HeadTruncation,
    #[default]
    TailTruncation,
    MiddleTruncation,
}

/// Case applied to the text at layout time; the text itself is kept.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum TextTransform {
    #[default]
    None,
    Lowercase,
    Uppercase,
    /// The first character of every word.
    Titlecase,
}

/// Bold and italic.
// Port: C# FontAttributes flags
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum FontAttributes {
    #[default]
    None,
    Bold,
    Italic,
    BoldItalic,
}

impl FontAttributes {
    /// Bold or BoldItalic.
    pub fn is_bold(self) -> bool {
        matches!(self, FontAttributes::Bold | FontAttributes::BoldItalic)
    }
    /// Italic or BoldItalic.
    pub fn is_italic(self) -> bool {
        matches!(self, FontAttributes::Italic | FontAttributes::BoldItalic)
    }
}

/// Ends a truncated line.
const ELLIPSIS: &str = "\u{2026}";
/// Weight `is_bold` asks for (CSS bold).
const BOLD: i32 = 700;
/// The strikeout sits at half an estimated x-height (DrawnUi.React, the C# fallback).
const X_HEIGHT: f32 = 0.52;

/// A line never starts with these (closing punctuation, small kana, the long vowel mark): JIS X 4051 kinsoku.
const NO_BREAK_BEFORE: &str = "、。，．・：；？！゛゜ヽヾゝゞ々〻ー」』）〕］｝〉》】〗〙〟｠»’”‐゠–〜～ぁぃぅぇぉっゃゅょゎゕゖァィゥェォッャュョヮヵヶㇰㇱㇲㇳㇴㇵㇶㇷㇸㇹㇺㇻㇼㇽㇾㇿ｡｣､･ｰｧｨｩｪｫｬｭｮｯ)]},.!?:;%";

/// A line never ends with these (opening brackets and quotes).
const NO_BREAK_AFTER: &str = "「『（〔［｛〈《【〖〘〝｟«‘“｢([{";

props!(@table LabelProps, LabelBuild, LabelSet {
    /// The text; `\n` breaks the line. Spans, when given, replace it.
    text / set_text: String = String::new(), MEASURE;
    /// Points.
    font_size / set_font_size: f32 = 12.0, MEASURE;
    /// The font size follows the room.
    auto_size / set_auto_size: AutoSizeType = AutoSizeType::None, MEASURE;
    /// A registered font alias; empty = the default font.
    font_family / set_font_family: String = String::new(), MEASURE;
    /// Font aliases tried in order, comma separated, for a character the main font has no glyph
    /// for.
    // Port: DrawnUi.React chain; C# takes one alias
    font_family_fallback / set_font_family_fallback: String = String::new(), MEASURE;
    /// 100..900; 0 = the family's regular face. The nearest registered weight is used.
    font_weight / set_font_weight: i32 = 0, MEASURE;
    /// Bold and italic; `font_weight` wins over Bold.
    font_attributes / set_font_attributes: FontAttributes = FontAttributes::None, MEASURE;
    /// Text color. GreenYellow by default.
    text_color / set_text_color: Color = Color::from_argb(255, 0xAD, 0xFF, 0x2F), DRAW;
    /// -1 = no limit.
    max_lines / set_max_lines: i32 = -1, MEASURE;
    /// Wrapping and truncation (TailTruncation by default).
    line_break_mode / set_line_break_mode: LineBreakMode = LineBreakMode::TailTruncation, MEASURE;
    /// Multiplies the step from one line to the next.
    line_spacing / set_line_spacing: f32 = 1.0, MEASURE;
    /// Multiplies the height of a line (ascent + descent, rounded to whole pixels). The text sits a
    /// little above the middle of the extra room.
    line_height / set_line_height: f32 = 1.0, MEASURE;
    /// Every line as tall as the tallest one; off (the default), each line takes its own height.
    line_height_uniform / set_line_height_uniform: bool = false, MEASURE;
    /// Extra space above a paragraph (a line after `\n`), in line heights with spacing. Default
    /// 0.25.
    paragraph_spacing / set_paragraph_spacing: f32 = 0.25, MEASURE;
    /// 1 = the font's own advances; every 1.0 above adds a point between characters.
    character_spacing / set_character_spacing: f32 = 1.0, MEASURE;
    /// Upper, lower or title case, applied at layout time.
    text_transform / set_text_transform: TextTransform = TextTransform::None, MEASURE;
    /// Drawn instead of a character no font has a glyph for. `None` draws the font's missing-glyph
    /// box.
    // Port: C# FallbackCharacter; C# default: a space
    fallback_character / set_fallback_character: Option<char> = None, MEASURE;
    /// Draws a character that neither the font nor `font_family_fallback` has with a system font
    /// that has it. On the web there are no system fonts, so add your own fallback fonts there.
    /// SkiaRichLabel and SkiaEditor (`use_unicode`) turn it on.
    // Port: C# SkiaRichLabel, SkiaFontManager.MatchCharacter
    system_font_fallback / set_system_font_fallback: bool = false, MEASURE;
    /// Where each line sits in the label. Start and End follow each paragraph's direction (its first
    /// strong letter): in a right-to-left paragraph Start is the right edge and End the left one.
    horizontal_text_alignment / set_horizontal_text_alignment: TextAlignment = TextAlignment::Start, DRAW;
    /// Where the text block sits in the label.
    vertical_text_alignment / set_vertical_text_alignment: TextAlignment = TextAlignment::Start, DRAW;
    /// Outline around the glyphs, drawn under the fill. Transparent = none.
    stroke_color / set_stroke_color: Color = Color::TRANSPARENT, MEASURE;
    /// Points.
    stroke_width / set_stroke_width: f32 = 1.0, MEASURE;
    /// A gradient on the outline instead of `stroke_color`.
    stroke_gradient / set_stroke_gradient: Option<Box<SkiaGradient>> = None, DRAW;
    /// A stroked copy of the glyphs behind them, `drop_shadow_size` points thick, moved by the
    /// offsets. Transparent = none.
    drop_shadow_color / set_drop_shadow_color: Color = Color::TRANSPARENT, MEASURE;
    /// Points.
    drop_shadow_size / set_drop_shadow_size: f32 = 2.0, MEASURE;
    /// Points.
    drop_shadow_offset_x / set_drop_shadow_offset_x: f32 = 2.0, MEASURE;
    /// Points.
    drop_shadow_offset_y / set_drop_shadow_offset_y: f32 = 2.0, MEASURE;
    /// `fill_gradient` and `stroke_gradient` span each line (true) or the whole text box.
    gradient_by_lines / set_gradient_by_lines: bool = true, DRAW;
    /// Lays out every character as typed, as an editor needs it: runs of spaces are kept, spaces at
    /// a wrap hang at the end of the line, and an empty text keeps its empty line. Lines break
    /// after spaces only, also between spans.
    // Port: C# KeepSpacesOnLineBreaks
    keep_spaces_on_line_breaks / set_keep_spaces_on_line_breaks: bool = false, MEASURE;
});

/// One run of a laid-out label (`SkiaLabel::runs`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LabelRun<'a> {
    /// The line it is on, from 0.
    pub line: usize,
    /// What it draws, transformed.
    pub text: &'a str,
    /// Pixels, with the character spacing after every glyph.
    pub width: f32,
    /// 0 = the font of its style; k = the k-th alias of `font_family_fallback`.
    pub fallback: usize,
    /// Index in `SkiaLabel::spans`; `None` for the label's own text.
    pub span: Option<usize>,
}

/// A laid-out line as an editor sees it (`SkiaLabel::text_lines`).
pub struct TextLine<'a> {
    /// The line box, pixels in the label's parent space.
    pub rect: Rect,
    /// Index of its first character in the label's text.
    pub start: usize,
    /// Each character's advance, pixels, in logical order.
    pub advances: &'a [f32],
    /// Each character's visual left edge, pixels from the line's left, in logical order: right-to-left
    /// characters run from the right of their run to its left.
    pub lefts: &'a [f32],
    /// Each character is in right-to-left text.
    pub rtl: &'a [bool],
    /// The line's paragraph is right to left.
    pub base_rtl: bool,
}

impl TextLine<'_> {
    /// One past its last character.
    pub fn end(&self) -> usize {
        self.start + self.advances.len()
    }

    fn carets(&self) -> Carets<'_> {
        Carets { advances: self.advances, lefts: self.lefts, rtl: self.rtl, width: self.rect.width() }
    }

    /// Where the caret before character `index` (of the text) is drawn, pixels: the trailing edge of
    /// the character before it, at the line's start the leading edge of the first one.
    /// Left to right text: the sum of the advances before it.
    pub fn x_of(&self, index: usize) -> f32 {
        self.rect.left + self.carets().x(index.clamp(self.start, self.end()) - self.start)
    }

    /// The caret index nearest to `x` (pixels) on this line; on a tie the smaller index.
    pub fn index_at_x(&self, x: f32) -> usize {
        self.start + self.carets().nearest(x - self.rect.left)
    }

    /// The boxes the characters `start..end` (of the text) cover, pixels, neighbouring boxes merged:
    /// one box in left to right text, more where the selection crosses a direction change.
    pub fn boxes(&self, start: usize, end: usize) -> Vec<(f32, f32)> {
        let (a, b) = (start.clamp(self.start, self.end()) - self.start, end.clamp(self.start, self.end()) - self.start);
        self.carets().boxes(a, b).into_iter().map(|(l, r)| (self.rect.left + l, self.rect.left + r)).collect()
    }
}

/// The caret geometry of one laid-out line (pixels from the line's left), shared by an editor
/// (`TextLine`) and a label's own text selection. Every DrawnUI engine places the caret
/// the same way.
struct Carets<'a> {
    advances: &'a [f32],
    lefts: &'a [f32],
    rtl: &'a [bool],
    width: f32,
}

impl Carets<'_> {
    /// The caret before character `k`: the trailing edge of character `k - 1` (left to right: its
    /// right edge, right to left: its left edge); at the line's start the leading edge of the
    /// first character.
    fn x(&self, k: usize) -> f32 {
        let n = self.advances.len().min(self.lefts.len());
        if n == 0 {
            return 0.0;
        }
        if k == 0 {
            return if self.rtl[0] { self.lefts[0] + self.advances[0] } else { self.lefts[0] };
        }
        let c = (k - 1).min(n - 1);
        if k > n {
            return self.width;
        }
        if self.rtl[c] { self.lefts[c] } else { self.lefts[c] + self.advances[c] }
    }

    /// The caret index whose x is nearest to `x`; on a tie the smaller one.
    fn nearest(&self, x: f32) -> usize {
        let n = self.advances.len().min(self.lefts.len());
        let mut best = (0, f32::MAX);
        for k in 0..=n {
            let d = (self.x(k) - x).abs();
            if d < best.1 {
                best = (k, d);
            }
        }
        best.0
    }

    /// The boxes of characters `a..b`, sorted left to right, touching ones merged.
    fn boxes(&self, a: usize, b: usize) -> Vec<(f32, f32)> {
        let n = self.advances.len().min(self.lefts.len());
        let mut boxes: Vec<(f32, f32)> = (a..b.min(n)).filter(|k| self.advances[*k] > 0.0).map(|k| (self.lefts[k], self.lefts[k] + self.advances[k])).collect();
        boxes.sort_by(|p, q| p.0.total_cmp(&q.0));
        let mut merged: Vec<(f32, f32)> = Vec::with_capacity(boxes.len());
        for (l, r) in boxes {
            match merged.last_mut() {
                Some(last) if l <= last.1 + 0.5 => last.1 = last.1.max(r),
                _ => merged.push((l, r)),
            }
        }
        merged
    }
}

/// A fragment drawn with one font and one style.
struct Run {
    /// Bytes in `Layout::text`.
    text: Range<usize>,
    style: usize,
    /// Index in `Layout::fonts`.
    font: usize,
    /// Pixels, every glyph with its character spacing.
    width: f32,
    /// Glyphs positioned from x = 0 on the baseline.
    blob: Option<TextBlob>,
    /// Pixels from the line's start to where it is drawn: the runs before it, or in a line with
    /// right-to-left text the runs before it in visual order.
    x: f32,
    /// Bidirectional embedding level: odd = right to left (`split_bidi`).
    level: u8,
    /// Its characters in `Layout::advances` (set when the blobs are built).
    chars: Range<usize>,
    /// Where the ink of its first and last glyph starts and ends, pixels from the run's start
    /// (empty run: none). A side bearing or an italic slant puts it outside the run's advances.
    ink: Option<(f32, f32)>,
    /// Shaped (right to left, emoji, complex scripts): drawn at a whole pixel, as DrawnUi.Net draws
    /// shaped text.
    shaped: bool,
}

impl Run {
    /// The run as `segment` measures it: no glyphs or ink yet.
    fn measured(&self) -> Run {
        Run { text: self.text.clone(), style: self.style, font: self.font, width: self.width, blob: None, x: self.x, level: self.level, chars: self.chars.clone(), ink: None, shaped: self.shaped }
    }
}

struct Line {
    runs: Range<usize>,
    /// Bytes in `Layout::text`.
    text: Range<usize>,
    /// Pixels, without the spacing after the last glyph.
    width: f32,
    ascent: f32,
    descent: f32,
    /// First line after a `\n`.
    new_paragraph: bool,
    /// Its paragraph is right to left (`split_bidi`).
    base_rtl: bool,
    /// Indices in `Layout::advances`: one per character of the line.
    advances: Range<usize>,
    /// The word that did not fit and went to the next line had spaces before it: they were left
    /// out of both lines.
    wrapped_spaces: Option<Token>,
}

/// One style resolved for a measure: the label's own or a span's (DrawnUi.React SpanFonts).
struct Style {
    font: usize,
    /// Indices in `Layout::fonts` tried for a glyph the main font lacks.
    fallbacks: Range<usize>,
    ascent: f32,
    descent: f32,
    /// The font's recommended gap between lines (its leading).
    leading: f32,
    size_px: f32,
    /// Advance of a space in the main font.
    space: f32,
    span: Option<usize>,
    weight: i32,
    italic: bool,
    /// Characters no font of the style has may take a system font (`system_font_fallback`).
    system: bool,
    /// Indices in `Layout::fonts` of the system fonts found for its text, tried after `fallbacks`.
    system_faces: Vec<usize>,
}

/// A word to wrap: bytes in `Layout::source`.
#[derive(Clone, Copy)]
struct Token {
    start: usize,
    end: usize,
    style: usize,
    /// Spaces of its own span before it (between words, or the span starts with them); several
    /// stay several, as C#.
    space_before: u16,
    /// Spaces its span ends with.
    trailing_space: u16,
    /// The style and count of the spaces the span before it ends with: a space keeps the style of
    /// the span it was written in (C#), so a highlighted or underlined span does not take the space
    /// before it.
    carried: Option<(usize, u16)>,
}

/// A line being filled.
struct Open {
    runs: usize,
    text: usize,
    /// Sum of the run widths (each with a spacing after its last glyph).
    width: f32,
    ascent: f32,
    descent: f32,
}

/// The lines of the last measure and the buffers every measure reuses.
#[derive(Default)]
struct Layout {
    lines: Vec<Line>,
    runs: Vec<Run>,
    /// The text of all runs, back to back.
    text: String,
    styles: Vec<Style>,
    fonts: Vec<Font>,
    /// The words of the text and the spans, back to back, transformed.
    source: String,
    tokens: Vec<Token>,
    /// Token ranges, one per `\n` paragraph.
    paragraphs: Vec<Range<usize>>,
    /// The word being placed: its runs (text in `source`) and the advance of each character.
    word_runs: Vec<Run>,
    word_widths: Vec<f32>,
    /// What `segment` measured for each token (its runs and character widths in `seg_runs` /
    /// `seg_widths`), kept while the tokens are: breaking the text into lines again at another
    /// width looks the words up instead of measuring them.
    seg_index: Vec<Option<(Range<usize>, Range<usize>)>>,
    seg_runs: Vec<Run>,
    seg_widths: Vec<f32>,
    /// Pixels of the spaces that end the word being placed (they hang past the line's end).
    hang: f32,
    /// Every character's advance with its spacing, line by line.
    advances: Vec<f32>,
    /// Every character's visual left edge from its line's left, and whether it is right to left;
    /// parallel to `advances`.
    lefts: Vec<f32>,
    rtl: Vec<bool>,
    /// Pixels of ink past the line boxes, left and right, of the widest line (`build_blobs`).
    overhang: (f32, f32),
    glyphs: Vec<GlyphId>,
    widths: Vec<f32>,
    /// The last shaped run (`shaping`).
    shaped: Shaped,
}

/// Gradient shaders rebuilt when the gradients, the layout or the box change; read by paint.
#[derive(Default)]
struct Shaders {
    serial: u32,
    box_size: (f32, f32),
    fill: Option<Box<SkiaGradient>>,
    stroke: Option<Box<SkiaGradient>>,
    /// Per line, or one entry for the whole box.
    lines: Vec<(Option<Shader>, Option<Shader>)>,
}

/// Drawn over selected text by default; `SkiaLabel::set_selection_color` changes it.
// Port: C# SkiaLabel.TextSelectionColor
pub const TEXT_SELECTION_COLOR: Color = Color::from_argb(90, 13, 110, 253);

/// The selection color of every label (C# static SkiaLabel.TextSelectionColor).
static SELECTION_COLOR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x5A0D_6EFD);

/// The caption of the Copy button over a touch selection by default;
/// `SkiaLabel::set_copy_button_text` changes it.
// Port: C# SkiaLabel.CopyButtonText
pub const COPY_BUTTON_TEXT: &str = "Copy";

/// The Copy button caption of every label; empty = `COPY_BUTTON_TEXT`.
static COPY_TEXT: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// The Copy button caption now, for one measure or paint.
fn with_copy_text<R>(f: impl FnOnce(&str) -> R) -> R {
    let text = COPY_TEXT.read().unwrap_or_else(|e| e.into_inner());
    f(if text.is_empty() { COPY_BUTTON_TEXT } else { &text })
}

/// The selection of a label with `accessibility_text_selectable` (C# SkiaLabel TEXT SELECTION).
/// Indices count characters of `SkiaLabel::selection_source`.
#[derive(Default)]
struct Selection {
    start: usize,
    length: usize,
    /// The range the press started with: a character, or the double-clicked word.
    anchor: (usize, usize),
    /// A press is selecting: its moves extend the selection.
    selecting: bool,
    /// Made by a long press on touch: the Copy button shows, a tap drops it.
    touch: bool,
    /// The app showed its own context menu for the touch selection: no Copy button.
    copy_hidden: bool,
    copy_pressed: bool,
    /// Time and place of the last click, for a double click.
    last_click: (f64, Point),
}

/// Text with its own line breaking, spans, per-glyph font fallback, stroke, drop shadow and a
/// gradient on the glyphs (DrawnUI SkiaLabel).
#[derive(Default)]
pub struct SkiaLabel {
    /// The label properties.
    pub p: LabelProps,
    /// Styled fragments; when not empty they replace `text`.
    pub spans: Vec<TextSpan>,
    layout: Layout,
    /// The text block of the last measure in pixels: width, height, the effects included.
    block: (f32, f32),
    /// Pixels the stroke and the shadow add to the block: width, height, and the stroke alone.
    extra: (f32, f32, f32),
    paragraph_space: f32,
    /// The height of each line of the last measure, whole pixels.
    line_boxes: Vec<f32>,
    /// The main font's leading, the gap between lines when it has one.
    leading: f32,
    /// The main font's ascent and descent: no line is shorter than the label's own (a strut).
    strut: (f32, f32),
    /// Pixels the glyphs can reach above the ascent, below the descent and, slanted, right of
    /// their advance (top, bottom, right).
    overshoot: (f32, f32, f32),
    /// The rect minus the padding and the scale of the last arrange, pixels: where spans are hit.
    hit_area: (Rect, f32),
    /// The drawing rect of the last arrange, pixels.
    arranged: Rect,
    /// The alias an empty `font_family` stood for at the last measure (the selectable text's font).
    default_family: String,
    /// The spans' text joined, the spoken label (DrawnUi.React DefaultAccessibilityLabel).
    spoken: String,
    /// Grows with every measure.
    serial: u32,
    shaders: RefCell<Shaders>,
    /// A tapped span whose handler runs on the next frame.
    pub(crate) pending_tap: Option<usize>,
    selection: Selection,
    /// The last layout when it was made with no limit on the width (a content-size measure) and
    /// cut nothing: a later measure that only changes the room keeps it while the room holds it.
    reuse: Option<Reuse>,
    /// Scale and `Reuse::key` of the styles and shaped words in `layout`: a measure that only
    /// changes the room breaks those words into lines again without shaping them.
    shaped: Option<u64>,
    /// The font size factor of the last layout (AutoSize; 1 = as set).
    fitted: f32,
}

/// What a kept layout needs and returns (`SkiaLabel::reuse`).
struct Reuse {
    scale: f32,
    /// Text length, span count, spans' text length: a change made without marking the label
    /// for a measure still lays it out again.
    key: (usize, usize, usize),
    /// The room the lines need: the widest line, all lines with their spacing.
    needs: (f32, f32),
    size: Size,
}

impl SkiaLabel {
    /// A label with a text, cached as Operations (as DrawnUI for .NET).
    #[allow(clippy::new_ret_no_self)]
    pub fn new(text: impl Into<String>) -> Build<SkiaLabel> {
        Build::new(SkiaLabel::default()).text(text.into()).use_cache(CacheType::Operations)
    }

    /// Number of lines the last measure produced.
    pub fn lines_count(&self) -> usize {
        self.layout.lines.len()
    }

    /// The lines of the last measure: text and width in pixels.
    pub fn lines(&self) -> impl Iterator<Item = (&str, f32)> {
        self.layout.lines.iter().map(|l| (&self.layout.text[l.text.clone()], l.width))
    }

    /// The runs of the last measure, line by line: text drawn with one font and one style.
    pub fn runs(&self) -> impl Iterator<Item = LabelRun<'_>> {
        let l = &self.layout;
        l.lines.iter().enumerate().flat_map(move |(line, ln)| {
            l.runs[ln.runs.clone()].iter().map(move |run| {
                let style = &l.styles[run.style];
                let fallback = if style.fallbacks.contains(&run.font) { run.font - style.fallbacks.start + 1 } else { 0 };
                LabelRun { line, text: &l.text[run.text.clone()], width: run.width, fallback, span: style.span }
            })
        })
    }

    /// The lines where the last arrange put them, for an editor: with
    /// `keep_spaces_on_line_breaks` every character of `text` is on a line, and the lines hold
    /// them in order, one `\n` between paragraphs.
    pub fn text_lines(&self) -> impl Iterator<Item = TextLine<'_>> {
        let mut next = 0;
        self.placed(self.hit_area.0).enumerate().map(move |(i, (line, origin, height))| {
            next += (line.new_paragraph && i > 0) as usize;
            let advances = &self.layout.advances[line.advances.clone()];
            let (lefts, rtl) = (&self.layout.lefts[line.advances.clone()], &self.layout.rtl[line.advances.clone()]);
            let start = next;
            next += advances.len();
            TextLine { rect: Rect::from_xywh(origin.x, origin.y, line.width, height), start, advances, lefts, rtl, base_rtl: line.base_rtl }
        })
    }

    /// Height of the tallest line in pixels, from the last measure.
    pub fn measured_line_height(&self) -> f32 {
        self.line_boxes.iter().fold(0.0, |most: f32, &h| most.max(h))
    }

    /// The height `count` lines take, pixels, the gaps and paragraph spaces between them included;
    /// lines past the measured ones are as tall as the last.
    pub fn lines_height(&self, count: usize) -> f32 {
        let last = self.line_boxes.last().copied().unwrap_or(0.0);
        (0..count).fold(0.0, |h, i| {
            let line = self.line_boxes.get(i).copied().unwrap_or(last);
            let paragraph = if i > 0 && self.layout.lines.get(i).is_some_and(|l| l.new_paragraph) { self.paragraph_space } else { 0.0 };
            h + paragraph + line + if i + 1 < count { self.line_gap(line) } else { 0.0 }
        })
    }

    /// Size of the text block in pixels, padding excluded, from the last measure.
    pub fn content_size(&self) -> Size {
        Size::new(self.block.0.ceil(), self.block.1.ceil())
    }

    /// Whether a line may break before the character at `index` (counted in characters) inside
    /// a run without spaces: next to a Chinese or Japanese character, never before closing
    /// punctuation, small kana or the long vowel mark, never after an opening bracket. Korean
    /// and Latin break at spaces only.
    pub fn can_break_inside_word(text: &str, index: usize) -> bool {
        let mut chars = text.chars().skip(index.wrapping_sub(1));
        index > 0 && matches!((chars.next(), chars.next()), (Some(before), Some(after)) if can_break_between(before, after))
    }

    /// A line's descent: the largest of its spans' and the label font's.
    fn line_descent(line: &Line, strut: (f32, f32)) -> f32 {
        line.descent.max(strut.1)
    }

    /// A line's height: the largest ascent plus the largest descent of its spans and the label's
    /// own font, times `line_height`, rounded to whole pixels.
    fn own_line_box(line: &Line, strut: (f32, f32), line_height: f32) -> f32 {
        ((line.ascent.max(strut.0) + Self::line_descent(line, strut)) * line_height).round()
    }

    /// The gap after a line of `line_box`: the font's leading times `line_spacing` when it has one,
    /// else the line times `line_spacing - 1`.
    fn gap_after(leading: f32, line_box: f32, line_spacing: f32) -> f32 {
        if leading > 0.0 {
            leading * line_spacing
        } else if line_spacing != 1.0 {
            line_box * (line_spacing - 1.0)
        } else {
            0.0
        }
    }

    fn line_gap(&self, line_box: f32) -> f32 {
        Self::gap_after(self.leading, line_box, self.p.line_spacing)
    }

    /// The baseline from the top of a line of `line_box`: the line's descent above its bottom (the
    /// label font's when every line is as tall as the tallest), the room a line height above 1 adds
    /// split above and below the text.
    fn baseline_in(&self, line: &Line, line_box: f32) -> f32 {
        let room = if self.p.line_height > 0.0 { line_box - line_box / self.p.line_height } else { 0.0 };
        let descent = if self.p.line_height_uniform { self.strut.1 } else { Self::line_descent(line, self.strut) };
        line_box - room / 2.0 - descent
    }

    /// Where the lines go inside `inner` (the rect minus the padding): each with its top-left in
    /// pixels and its height. The same geometry for paint and hit testing.
    fn placed<'a>(&'a self, inner: Rect) -> impl Iterator<Item = (&'a Line, Point, f32)> + 'a {
        let mut y = inner.top + self.extra.2 / 2.0;
        y += match self.p.vertical_text_alignment {
            TextAlignment::Start => 0.0,
            TextAlignment::Center => (inner.height() - self.block.1) / 2.0,
            TextAlignment::End => inner.height() - self.block.1,
        };
        self.layout.lines.iter().enumerate().map(move |(index, line)| {
            if line.new_paragraph && index > 0 {
                y += self.paragraph_space;
            }
            let width = line.width + self.extra.0;
            // Start and End follow the paragraph's direction: a right-to-left paragraph starts at the
            // right edge.
            let alignment = match (self.p.horizontal_text_alignment, line.base_rtl) {
                (TextAlignment::Start, true) => TextAlignment::End,
                (TextAlignment::End, true) => TextAlignment::Start,
                (alignment, _) => alignment,
            };
            // A line wider than the label starts where its paragraph starts, whatever the alignment:
            // the left edge, the right edge for a right-to-left paragraph; it is cut at its end
            // (DrawnUi.Net d8f8ad11b).
            let x = inner.left + self.extra.2 / 2.0
                + match alignment {
                    _ if width > inner.width() && line.base_rtl => inner.width() - width,
                    _ if width > inner.width() => 0.0,
                    TextAlignment::Start => 0.0,
                    TextAlignment::Center => (inner.width() - width) / 2.0,
                    TextAlignment::End => inner.width() - width,
                };
            let height = self.line_boxes.get(index).copied().unwrap_or(0.0);
            let top = y;
            y += height + self.line_gap(height);
            (line, Point::new(x, top), height)
        })
    }

    fn text_area(&self, rect: Rect, padding: Thickness, scale: f32) -> Rect {
        Rect::new(rect.left + padding.left * scale, rect.top + padding.top * scale, rect.right - padding.right * scale, rect.bottom - padding.bottom * scale)
    }

    fn has_stroke(&self) -> bool {
        self.p.stroke_width > 0.0 && self.p.stroke_color.a() > 0
    }

    fn has_shadow(&self) -> bool {
        self.p.drop_shadow_size > 0.0 && self.p.drop_shadow_color.a() > 0
    }

    /// The selected text (`accessibility_text_selectable`), empty when nothing is selected: from
    /// the label's text when the lines are taken from it verbatim, else from the drawn lines.
    pub fn selected_text(&self) -> String {
        let (source, _) = self.selection_source();
        source.chars().skip(self.selection.start).take(self.selection.length).collect()
    }

    /// The drawn lines on a source string, with the character index each line starts at (C#
    /// EnsureSelectionMap): the label's text when every line is found in it in order (the spaces
    /// dropped at wraps are then copied too), else the lines joined, a new line between paragraphs.
    fn selection_source(&self) -> (Cow<'_, str>, Vec<usize>) {
        let l = &self.layout;
        let text = if self.spans.is_empty() { &self.p.text } else { &self.spoken };
        let mut starts = Vec::with_capacity(l.lines.len());
        let (mut at, mut count) = (0, 0);
        for line in &l.lines {
            let value = &l.text[line.text.clone()];
            let Some(found) = text[at..].find(value) else { break };
            count += text[at..at + found].chars().count();
            starts.push(count);
            count += value.chars().count();
            at += found + value.len();
        }
        if starts.len() == l.lines.len() {
            return (Cow::Borrowed(text.as_str()), starts);
        }
        starts.clear();
        let (mut joined, mut count) = (String::new(), 0);
        for (i, line) in l.lines.iter().enumerate() {
            if i > 0 && line.new_paragraph {
                joined.push('\n');
                count += 1;
            }
            starts.push(count);
            let value = &l.text[line.text.clone()];
            joined.push_str(value);
            count += value.chars().count();
        }
        (Cow::Owned(joined), starts)
    }

    /// The caret geometry of a line.
    fn carets<'a>(&'a self, line: &Line) -> Carets<'a> {
        let range = line.advances.clone();
        Carets { advances: &self.layout.advances[range.clone()], lefts: &self.layout.lefts[range.clone()], rtl: &self.layout.rtl[range], width: line.width }
    }

    /// The text index under a point of the label's own space, pixels (C# IndexAt).
    fn index_at(&self, point: Point, starts: &[usize]) -> usize {
        let mut found = None;
        for (i, (line, origin, height)) in self.placed(self.hit_area.0).enumerate() {
            found = Some((i, line, origin));
            if point.y <= origin.y + height {
                break;
            }
        }
        let Some((i, line, origin)) = found else { return 0 };
        // The grapheme boundary nearest on screen: never inside an emoji sequence or a letter's marks.
        let (text, carets, x) = (&self.layout.text[line.text.clone()], self.carets(line), point.x - origin.x);
        let mut at = 0;
        let stops = text.graphemes(true).map(|g| {
            let stop = at;
            at += g.chars().count();
            stop
        });
        let ends = stops.chain(std::iter::once(text.chars().count())).collect::<Vec<_>>();
        let best = ends.iter().copied().fold((0, f32::MAX), |best, k| {
            let d = (carets.x(k) - x).abs();
            if d < best.1 { (k, d) } else { best }
        });
        starts.get(i).copied().unwrap_or(0) + best.0
    }

    /// The selection's rect on each line it covers, pixels, for lines placed in `inner`.
    fn selection_rects(&self, inner: Rect, scale: f32, starts: &[usize]) -> Vec<Rect> {
        let (start, end) = (self.selection.start, self.selection.start + self.selection.length);
        let count = self.layout.lines.len();
        let mut rects = Vec::new();
        for (i, (line, origin, height)) in self.placed(inner).enumerate() {
            let line_start = starts.get(i).copied().unwrap_or(0);
            let line_end = line_start + self.layout.text[line.text.clone()].chars().count();
            let (a, b) = (start.max(line_start), end.min(line_end));
            let continues = end > line_end && i + 1 < count;
            if a > b || (a == b && !continues) {
                continue;
            }
            let carets = self.carets(line);
            let boxes = carets.boxes(a - line_start, b - line_start);
            if boxes.is_empty() {
                // An empty stretch (a selection that only crosses this line's end): a caret-wide mark.
                let x0 = if continues && b == line_end { line.width } else { carets.x(a - line_start) };
                rects.push(Rect::new(origin.x + x0, origin.y, origin.x + x0 + scale, origin.y + height));
            }
            for (x0, x1) in boxes {
                rects.push(Rect::new(origin.x + x0, origin.y, origin.x + x1.max(x0 + scale), origin.y + height));
            }
        }
        rects
    }

    /// The Copy button of a touch selection and its font, inside the label's `bounds` (its cache
    /// clips and its hit box is the label): above the selection, else below it, else beside it on
    /// its first line, overlapping it only when none fits (C# DrawTextSelection).
    fn copy_button(&self, rects: &[Rect], bounds: Rect, scale: f32) -> Option<(Rect, Font)> {
        let (first, last) = (rects.first().filter(|_| self.selection.touch && !self.selection.copy_hidden)?, rects.last()?);
        let font = self.layout.fonts.first()?.with_size(14.0 * scale)?;
        let text_width = with_copy_text(|text| font.measure_str(text, None).0);
        let (height, width, gap) = (32.0 * scale, text_width + 28.0 * scale, 6.0 * scale);
        let centered = (first.center_x() - width / 2.0).clamp(bounds.left, bounds.left.max(bounds.right - width));
        let middle = (first.center_y() - height / 2.0).clamp(bounds.top, bounds.top.max(bounds.bottom - height));
        let (x, y) = if first.top - gap - height >= bounds.top {
            (centered, first.top - gap - height)
        } else if last.bottom + gap + height <= bounds.bottom {
            (centered, last.bottom + gap)
        } else if first.right + gap + width <= bounds.right {
            (first.right + gap, middle)
        } else if first.left - gap - width >= bounds.left {
            (first.left - gap - width, middle)
        } else {
            (centered, bounds.top.max(bounds.bottom - height))
        };
        Some((Rect::from_xywh(x, y, width, height), font))
    }

    /// The Copy button as the label drew it, where gestures land.
    fn copy_button_at(&self, cx: &GestureCx) -> Option<Rect> {
        let (bounds, (inner, scale)) = (cx.base().rect, self.hit_area);
        let (_, starts) = self.selection_source();
        self.copy_button(&self.selection_rects(inner, scale, &starts), bounds, scale).map(|(r, _)| r)
    }

    /// The caption of the Copy button drawn over a touch selection in every label ("Copy" by
    /// default, `COPY_BUTTON_TEXT`). Labels draw it from their next paint: set it in the app's language.
    // Port: C# static SkiaLabel.CopyButtonText
    pub fn set_copy_button_text(text: impl Into<String>) {
        *COPY_TEXT.write().unwrap_or_else(|e| e.into_inner()) = text.into();
    }

    /// The caption of the Copy button drawn over a touch selection in every label.
    pub fn copy_button_text() -> String {
        with_copy_text(str::to_owned)
    }

    /// The color drawn over selected text in every label (a translucent
    /// blue by default, `TEXT_SELECTION_COLOR`). Labels draw with it from their next paint.
    // Port: C# SkiaLabel.TextSelectionColor
    pub fn set_selection_color(color: Color) {
        SELECTION_COLOR.store(u32::from_be_bytes([color.a(), color.r(), color.g(), color.b()]), std::sync::atomic::Ordering::Relaxed);
    }

    /// Characters of the selectable text (`selection_source`).
    pub(crate) fn selection_len(&self) -> usize {
        self.selection_source().0.chars().count()
    }

    /// The character boundary nearest to `local` (the label's own space, pixels).
    pub(crate) fn selection_index_at(&self, local: Point) -> usize {
        let (_, starts) = self.selection_source();
        self.index_at(local, &starts)
    }

    /// The range a mouse press on the label started with (a character, or the double-clicked
    /// word), while that press lasts.
    pub(crate) fn mouse_press_anchor(&self) -> Option<(usize, usize)> {
        (self.selection.selecting && !self.selection.touch).then_some(self.selection.anchor)
    }

    /// Sets the selection from a mouse drag over the canvas. True when it changed.
    pub(crate) fn set_drag_selection(&mut self, start: usize, end: usize) -> bool {
        let length = end.saturating_sub(start);
        let changed = (self.selection.start, self.selection.length) != (start, length) || self.selection.touch;
        (self.selection.start, self.selection.length, self.selection.touch) = (start, length, false);
        changed
    }

    fn select(&mut self, cx: &mut GestureCx, start: usize, end: usize) {
        let length = end.saturating_sub(start);
        if (self.selection.start, self.selection.length) != (start, length) {
            (self.selection.start, self.selection.length) = (start, length);
            cx.invalidate(Dirty::DRAW);
        }
        // The page's selection (copy, clear) knows every label that holds one.
        let (id, selection) = (cx.id, &mut cx.tree.text_selection);
        if length > 0 && !selection.contains(&id) {
            selection.push(id);
        }
    }

    fn clear_selection(&mut self, cx: &mut GestureCx) {
        let s = &mut self.selection;
        (s.selecting, s.copy_pressed) = (false, false);
        if s.length > 0 || s.touch {
            (s.length, s.touch) = (0, false);
            cx.invalidate(Dirty::DRAW);
        }
    }

    /// Puts the selected text on the clipboard. False when nothing is selected.
    fn copy_selection(&self, cx: &mut GestureCx) -> bool {
        let text = self.selected_text();
        if text.is_empty() {
            return false;
        }
        cx.cx().set_clipboard(text);
        true
    }

    /// The index under `point` as an empty range, or the word around it.
    fn anchor_at(&self, point: Point, word: bool) -> (usize, usize) {
        let (source, starts) = self.selection_source();
        let index = self.index_at(point, &starts);
        if word { word_at(&source, index) } else { (index, index) }
    }

    /// Pointer handling of `accessibility_text_selectable` (C# ProcessTextSelection). Mouse: a
    /// press starts a selection, a drag extends it, a double click takes a word. Touch: a long
    /// press takes a word, a drag after it extends it, a Copy button shows. False lets the gesture
    /// go on as usual.
    fn select_text(&mut self, cx: &mut GestureCx, gesture: &Gesture) -> bool {
        let (point, mouse) = (cx.point, !gesture.touch);
        match gesture.kind {
            GestureKind::Down => {
                if self.selection.touch && self.selection.length > 0 && self.copy_button_at(cx).is_some_and(|r| r.contains(point)) {
                    self.selection.copy_pressed = true;
                    return true;
                }
                if !mouse {
                    // Touch: a long press selects, a drag keeps scrolling.
                    return false;
                }
                if !gesture.is_primary() {
                    // A right or middle press leaves the selection as it is, for the context menu
                    // to act on (DrawnUi.Net 70abfbd2): held while something is selected.
                    return self.selection.length > 0;
                }
                let (time, at) = self.selection.last_click;
                let second = gesture.time_ms - time < 450.0 && (point - at).length() < 8.0 * cx.base().scale;
                self.selection.last_click = (if second { f64::NEG_INFINITY } else { gesture.time_ms }, point);
                let anchor = self.anchor_at(point, second);
                (self.selection.anchor, self.selection.touch, self.selection.selecting) = (anchor, false, true);
                self.select(cx, anchor.0, anchor.1);
                cx.focus();
                true
            }
            GestureKind::LongPressing => {
                if mouse {
                    return self.selection.selecting;
                }
                // Over the selection it stays, for the context menu that follows; else the word.
                let (index, _) = self.anchor_at(point, false);
                let (start, end) = (self.selection.start, self.selection.start + self.selection.length);
                let over = self.selection.length > 0 && (start..end).contains(&index);
                let anchor = if over { (start, end) } else { self.anchor_at(point, true) };
                let s = &mut self.selection;
                (s.anchor, s.touch, s.selecting, s.copy_hidden) = (anchor, true, true, false);
                self.select(cx, anchor.0, anchor.1);
                cx.invalidate(Dirty::DRAW);
                cx.focus();
                true
            }
            GestureKind::Panning => {
                if !self.selection.selecting {
                    return false;
                }
                if mouse {
                    // A mouse drag selects through the canvas, across labels (`Ui` text drag).
                    return true;
                }
                let (index, _) = self.anchor_at(point, false);
                let (a, b) = self.selection.anchor;
                self.select(cx, a.min(index), b.max(index));
                true
            }
            GestureKind::Up => {
                if std::mem::take(&mut self.selection.copy_pressed) {
                    if self.copy_button_at(cx).is_some_and(|r| r.contains(point)) {
                        self.copy_selection(cx);
                        self.clear_selection(cx);
                    }
                    return true;
                }
                std::mem::take(&mut self.selection.selecting)
            }
            GestureKind::Tapped => {
                // The Copy button, whichever of Tapped and Up comes first.
                if std::mem::take(&mut self.selection.copy_pressed) {
                    if self.copy_button_at(cx).is_some_and(|r| r.contains(point)) {
                        self.copy_selection(cx);
                        self.clear_selection(cx);
                    }
                    return true;
                }
                if self.selection.length == 0 {
                    // Nothing selected: span links still get their tap.
                    return false;
                }
                if !mouse {
                    self.clear_selection(cx);
                }
                // A click that selected (a double click) is ours: unused, the canvas would read it
                // as a tap on empty space and take the focus, and with it the selection.
                true
            }
            _ => false,
        }
    }

    /// The selection over the lines just drawn, and the Copy button of a touch selection.
    fn paint_selection(&self, canvas: &skia_safe::Canvas, inner: Rect, bounds: Rect, scale: f32) {
        let (_, starts) = self.selection_source();
        let rects = self.selection_rects(inner, scale, &starts);
        let mut paint = Paint::default();
        paint.set_anti_alias(true);
        paint.set_color(Color::new(SELECTION_COLOR.load(std::sync::atomic::Ordering::Relaxed)));
        for rect in &rects {
            canvas.draw_rect(rect, &paint);
        }
        let Some((button, font)) = self.copy_button(&rects, bounds, scale) else { return };
        let radius = button.height() / 2.0;
        paint.set_color(Color::from_argb(235, 33, 37, 41));
        canvas.draw_round_rect(button, radius, radius, &paint);
        paint.set_color(Color::WHITE);
        with_copy_text(|text| {
            let (text_width, metrics) = (font.measure_str(text, None).0, font.metrics().1);
            let origin = (button.center_x() - text_width / 2.0, button.center_y() - (metrics.ascent + metrics.descent) / 2.0);
            canvas.draw_str(text, origin, &font, &paint);
        });
    }

    /// The span with a tap handler under a point in the label's own space, pixels.
    fn span_at(&self, point: Point) -> Option<usize> {
        if self.spans.is_empty() {
            return None;
        }
        let (inner, scale) = self.hit_area;
        let spacing = scale * (self.p.character_spacing - 1.0);
        for (line, origin, height) in self.placed(inner) {
            if point.y < origin.y || point.y >= origin.y + height {
                continue;
            }
            for run in &self.layout.runs[line.runs.clone()] {
                let x = origin.x + run.x;
                let width = run.width - spacing;
                if point.x >= x && point.x < x + width
                    && let Some(span) = self.layout.styles[run.style].span
                    && self.spans[span].has_tap_handler()
                {
                    return Some(span);
                }
            }
        }
        None
    }
}

impl Has<LabelProps> for SkiaLabel {
    fn part(&self) -> &LabelProps {
        &self.p
    }
    fn part_mut(&mut self) -> &mut LabelProps {
        &mut self.p
    }
}

impl<T: Has<LabelProps>> Build<T> {
    /// Styled fragments (`TextSpan`); when given they replace `text`.
    pub fn spans(mut self, spans: impl IntoSpans) -> Self {
        if let Some(label) = part_mut::<SkiaLabel>(self.control_mut() as &mut dyn Control) {
            spans.push_into(&mut label.spans);
        }
        self
    }
}

impl Mut<'_, SkiaLabel> {
    /// Replaces the spans.
    pub fn set_spans(&mut self, spans: impl IntoSpans) {
        let label = self.control_mut();
        label.spans.clear();
        spans.push_into(&mut label.spans);
        self.mark(Dirty::MEASURE);
    }
}

/// The word around a character index, or the character alone when it is not part of one (C#
/// WordAt): letters, digits, `_` and `'` make words.
fn word_at(source: &str, index: usize) -> (usize, usize) {
    let chars: Vec<char> = source.chars().collect();
    let word = |c: &char| c.is_alphanumeric() || *c == '_' || *c == '\'';
    let Some(mut i) = chars.len().checked_sub(1).map(|last| index.min(last)) else { return (0, 0) };
    if !word(&chars[i]) && i > 0 && word(&chars[i - 1]) {
        i -= 1;
    }
    if !word(&chars[i]) {
        return (i, i + 1);
    }
    let start = chars[..i].iter().rposition(|c| !word(c)).map_or(0, |p| p + 1);
    let end = chars[i..].iter().position(|c| !word(c)).map_or(chars.len(), |p| i + p);
    (start, end)
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3000..=0x312F // CJK punctuation, hiragana, katakana, bopomofo
        | 0x3190..=0x33FF // kanbun, strokes, katakana extension, enclosed and compatibility
        | 0x3400..=0x4DBF // ideographs extension A
        | 0x4E00..=0x9FFF // ideographs
        | 0xF900..=0xFAFF // compatibility ideographs
        | 0xFF00..=0xFFEF // full-width and half-width forms
        | 0x20000..=0x3FFFF) // ideographs extensions B and later
}

fn can_break_between(before: char, after: char) -> bool {
    (is_cjk(before) || is_cjk(after)) && !NO_BREAK_BEFORE.contains(after) && !NO_BREAK_AFTER.contains(before)
}

/// Appends a word transformed (DrawnUi.React Transform; Titlecase = the first character of a word).
fn push_transformed(out: &mut String, word: &str, transform: TextTransform) {
    match transform {
        TextTransform::None => out.push_str(word),
        TextTransform::Lowercase => out.extend(word.chars().flat_map(char::to_lowercase)),
        TextTransform::Uppercase => out.extend(word.chars().flat_map(char::to_uppercase)),
        TextTransform::Titlecase => {
            let mut chars = word.chars();
            out.extend(chars.next().into_iter().flat_map(char::to_uppercase));
            out.push_str(chars.as_str());
        }
    }
}

/// Default-ignorable code points: zero width space, (non-)joiner and direction marks, word joiners,
/// variation selectors (U+FE0F after an emoji), tags. Text is not shaped, so where a label's fonts
/// have no glyph for one it draws nothing and takes no room, never the missing-glyph box (C# keeps
/// them in the font of the glyph before them, where shaping hides them).
fn ignorable(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{2060}'..='\u{2064}' | '\u{FE00}'..='\u{FE0F}' | '\u{E0000}'..='\u{E0FFF}')
}

/// Glyphs and advances of `text` in `font`.
fn glyph_widths(font: &Font, text: &str, glyphs: &mut Vec<GlyphId>, widths: &mut Vec<f32>) {
    let count = font.count_str(text);
    glyphs.resize(count, 0);
    widths.resize(count, 0.0);
    font.str_to_glyphs(text, glyphs);
    font.get_widths(glyphs, widths);
}

/// What one measure wraps with. Widths are pixels.
struct Params {
    wrap: bool,
    truncate: bool,
    max_width: f32,
    max_height: f32,
    max_lines: i32,
    /// Extra space after every glyph (CharacterSpacing).
    spacing: f32,
    line_height: f32,
    line_spacing: f32,
    paragraph_space: f32,
}

impl Layout {
    /// Clears what line breaking made, keeping the styles and the shaped words.
    fn clear_lines(&mut self) {
        self.lines.clear();
        self.runs.clear();
        self.text.clear();
        self.advances.clear();
        self.lefts.clear();
        self.rtl.clear();
    }

    fn clear(&mut self) {
        self.seg_index.clear();
        self.seg_runs.clear();
        self.seg_widths.clear();
        self.lines.clear();
        self.runs.clear();
        self.text.clear();
        self.styles.clear();
        self.fonts.clear();
        self.source.clear();
        self.tokens.clear();
        self.paragraphs.clear();
        self.advances.clear();
        self.lefts.clear();
        self.rtl.clear();
    }

    /// One style: its font, the fallback fonts and the metrics of the main one.
    #[allow(clippy::too_many_arguments)]
    fn add_style(&mut self, fonts: &Fonts, family: &str, fallbacks: &str, weight: i32, italic: bool, size_px: f32, span: Option<usize>, system: bool) -> Option<usize> {
        let font = fonts.font_for(family, weight, italic, size_px)?;
        let (_, metrics) = font.metrics();
        let space = font.measure_str(" ", None).0;
        let main = self.fonts.len();
        self.fonts.push(font);
        let first = self.fonts.len();
        for alias in fallbacks.split(',').map(str::trim).filter(|a| !a.is_empty()) {
            if let Some(font) = fonts.font_for(alias, weight, italic, size_px) {
                self.fonts.push(font);
            }
        }
        let fallbacks = first..self.fonts.len();
        let (ascent, descent, leading, system_faces) = (-metrics.ascent, metrics.descent, metrics.leading, Vec::new());
        let style = Style { font: main, fallbacks, ascent, descent, leading, size_px, space, span, weight, italic, system, system_faces };
        self.styles.push(style);
        Some(self.styles.len() - 1)
    }

    /// DrawnUi.React Tokenize: one paragraph per `\n` (and, as C#, per U+2028), a token per word.
    /// A fragment that does not start with a space glues to the previous word (no break
    /// opportunity between them). A character no font of the style has becomes `missing` (C#
    /// FallbackCharacter) when one is given.
    #[allow(clippy::too_many_arguments)]
    fn add_tokens(&mut self, fonts: &Fonts, text: &str, style: usize, transform: TextTransform, missing: Option<char>, keep: bool, wrap: bool) {
        for (p, part) in text.split(['\n', '\u{2028}']).enumerate() {
            if p > 0 || self.paragraphs.is_empty() {
                let at = self.tokens.len();
                self.paragraphs.push(at..at);
            }
            let para = self.paragraphs.len() - 1;
            if keep {
                // A token is a word with the spaces after it; a paragraph may start with spaces.
                let mut rest = part;
                while !rest.is_empty() {
                    let word = rest.find(' ').unwrap_or(rest.len());
                    // Without wrapping a paragraph is one token: one glyph lookup.
                    let end = if wrap { rest.len() - rest[word..].trim_start_matches(' ').len() } else { rest.len() };
                    let start = self.source.len();
                    push_transformed(&mut self.source, &rest[..end], transform);
                    self.add_system_faces(fonts, start, style);
                    if let Some(missing) = missing {
                        self.replace_missing(start, style, missing);
                    }
                    self.tokens.push(Token { start, end: self.source.len(), style, space_before: 0, trailing_space: 0, carried: None });
                    self.paragraphs[para].end = self.tokens.len();
                    rest = &rest[end..];
                }
                continue;
            }
            // Words, each with the count of spaces before it.
            let mut spaces: u16 = 0;
            for word in part.split(' ') {
                if word.is_empty() {
                    spaces = spaces.saturating_add(1);
                    continue;
                }
                let space_before = std::mem::replace(&mut spaces, 1);
                let start = self.source.len();
                push_transformed(&mut self.source, word, transform);
                self.add_system_faces(fonts, start, style);
                if let Some(missing) = missing {
                    self.replace_missing(start, style, missing);
                }
                let tokens = &mut self.paragraphs[para];
                self.tokens.push(Token { start, end: self.source.len(), style, space_before, trailing_space: 0, carried: None });
                tokens.end = self.tokens.len();
            }
            // `spaces` is one more than the spaces after the last word (the split leaves an empty
            // part after each).
            let tokens = self.paragraphs[para].clone();
            if spaces > 1 && let Some(last) = self.tokens[tokens].last_mut() {
                last.trailing_space = last.trailing_space.saturating_add(spaces - 1);
            }
        }
    }

    /// True when no font of the style has a glyph for `c`.
    fn lacks(&self, style: usize, c: char) -> bool {
        let st = &self.styles[style];
        let mut faces = std::iter::once(st.font).chain(st.fallbacks.clone()).chain(st.system_faces.iter().copied());
        faces.all(|f| self.fonts[f].unichar_to_glyph(c as i32) == 0)
    }

    /// A character from `start` on that no font of the style has gets the system font that has
    /// it, one font per face and style (C# SkiaRichLabel `BuildSpanData`: MatchCharacter).
    fn add_system_faces(&mut self, fonts: &Fonts, start: usize, style: usize) {
        if !self.styles[style].system {
            return;
        }
        let mut at = start;
        while let Some(c) = self.source[at..].chars().next() {
            at += c.len_utf8();
            if c == ' ' || !self.lacks(style, c) {
                continue;
            }
            let Some(typeface) = fonts.match_character(c) else { continue };
            let st = &self.styles[style];
            let font = fonts.font_from(&typeface, st.weight, st.italic, st.size_px);
            self.fonts.push(font);
            let index = self.fonts.len() - 1;
            self.styles[style].system_faces.push(index);
        }
    }

    /// Replaces the characters from `start` on that neither the font of the style nor a fallback
    /// has a glyph for.
    fn replace_missing(&mut self, start: usize, style: usize, missing: char) {
        let lacks = |c: char| !ignorable(c) && self.lacks(style, c);
        if self.source[start..].chars().any(lacks) {
            let word: String = self.source[start..].chars().map(|c| if lacks(c) { missing } else { c }).collect();
            self.source.truncate(start);
            self.source.push_str(&word);
        }
    }

    /// A fragment ending with a space puts that space, in its own style, before the next token.
    fn spread_trailing_spaces(&mut self) {
        for para in &self.paragraphs {
            for i in para.clone() {
                if self.tokens[i].trailing_space > 0 && i + 1 < para.end {
                    self.tokens[i + 1].carried = Some((self.tokens[i].style, self.tokens[i].trailing_space));
                    self.tokens[i].trailing_space = 0;
                }
            }
        }
    }

    /// The spaces before a token, in order: the one the span before it ends with, then its own.
    fn spaces_before(token: Token) -> impl Iterator<Item = usize> {
        let (carried, n) = token.carried.unwrap_or((0, 0));
        std::iter::repeat_n(carried, n as usize).chain(std::iter::repeat_n(token.style, token.space_before as usize))
    }

    /// Puts the spaces before a token on the open line, each in its style.
    fn append_spaces(&mut self, open: &mut Open, token: Token, spacing: f32) {
        for style in Self::spaces_before(token) {
            let font = self.styles[style].font;
            let width = self.styles[style].space + spacing;
            let at = self.source.len();
            self.source.push(' ');
            self.append(open, style, font, at..at + 1, width);
        }
    }

    /// DrawnUi.React Segment: splits the text of a token into runs by glyph availability, the main
    /// font or the first fallback that has the glyph (spaces always stay on the main font), and
    /// appends them to the word with the advance of every character.
    fn segment(&mut self, token: Token, spacing: f32) {
        let Layout { styles, fonts, source, glyphs, widths, word_runs, word_widths, shaped, .. } = self;
        let style = &styles[token.style];
        let word = &source[token.start..token.end];
        let count = fonts[style.font].count_str(word);
        glyphs.resize(count, 0);
        fonts[style.font].str_to_glyphs(word, &mut glyphs[..count]);
        // The fallbacks are asked only when the main font lacks a glyph (DrawnUi.React asks always),
        // the system fonts found for the text after them.
        let aliases = style.fallbacks.len();
        let face_at = |k: usize| if k < aliases { style.fallbacks.start + k } else { style.system_faces[k - aliases] };
        let faces = if glyphs.contains(&0) { 1 + aliases + style.system_faces.len() } else { 1 };
        glyphs.resize(count * faces, 0);
        for k in 0..faces - 1 {
            fonts[face_at(k)].str_to_glyphs(word, &mut glyphs[(k + 1) * count..(k + 2) * count]);
        }
        let font_of = |i: usize, c: char| -> (usize, usize) {
            if c == ' ' || glyphs[i] != 0 {
                return (style.font, 0);
            }
            match (0..faces - 1).find(|k| glyphs[(k + 1) * count + i] != 0) {
                Some(k) => (face_at(k), k + 1),
                None => (style.font, 0),
            }
        };
        let mut run_start = (0usize, 0usize);
        let mut current = None;
        let mut flush = |from: (usize, usize), to: (usize, usize), (font, face): (usize, usize)| {
            let text = token.start + from.1..token.start + to.1;
            // Complex scripts and emoji sequences: the widths of the shaped glyphs.
            let part = &word[from.1..to.1];
            if part.chars().any(shaping::needs_shaping)
                && shaping::shape(&fonts[font], part, part.chars().any(shaping::is_rtl), spacing, shaped).is_some()
            {
                word_widths.extend_from_slice(&shaped.advances);
                word_runs.push(Run { text, style: token.style, font, width: shaped.width, blob: None, x: 0.0, level: 0, chars: 0..0, ink: None, shaped: false });
                return;
            }
            let ids = &glyphs[face * count + from.0..face * count + to.0];
            widths.resize(ids.len(), 0.0);
            fonts[font].get_widths(ids, widths);
            for ((c, &id), w) in word[from.1..to.1].chars().zip(ids).zip(widths.iter_mut()) {
                if id == 0 && ignorable(c) {
                    *w = 0.0;
                }
            }
            let mut width = 0.0;
            for w in widths.iter() {
                word_widths.push(w + spacing);
                width += w + spacing;
            }
            word_runs.push(Run { text, style: token.style, font, width, blob: None, x: 0.0, level: 0, chars: 0..0, ink: None, shaped: false });
        };
        for (i, (at, c)) in word.char_indices().enumerate() {
            // A joiner, a variation selector or a skin tone stays with the glyph before it: an
            // emoji sequence is one run in one font.
            let font = match current {
                Some(f) if shaping::joins_previous(c) => f,
                _ => font_of(i, c),
            };
            match current {
                Some(f) if f == font => {}
                Some(f) => {
                    flush(run_start, (i, at), f);
                    run_start = (i, at);
                    current = Some(font);
                }
                None => current = Some(font),
            }
        }
        if let Some(f) = current {
            flush(run_start, (count, word.len()), f);
        }
        let spaces = word.len() - word.trim_end_matches(' ').len();
        self.hang = self.word_widths[self.word_widths.len() - spaces..].iter().sum();
    }

    /// `segment` of token `i`, measured once while the tokens are kept (`seg_index`).
    fn segment_at(&mut self, i: usize, spacing: f32) {
        if self.seg_index.len() < self.tokens.len() {
            self.seg_index.resize(self.tokens.len(), None);
        }
        let token = self.tokens[i];
        match self.seg_index[i].clone() {
            Some((runs, widths)) => {
                self.word_runs.extend(self.seg_runs[runs].iter().map(Run::measured));
                self.word_widths.extend_from_slice(&self.seg_widths[widths]);
                let word = &self.source[token.start..token.end];
                let spaces = word.len() - word.trim_end_matches(' ').len();
                self.hang = self.word_widths[self.word_widths.len() - spaces..].iter().sum();
            }
            None => {
                let (runs, widths) = (self.word_runs.len(), self.word_widths.len());
                self.segment(token, spacing);
                let (r0, w0) = (self.seg_runs.len(), self.seg_widths.len());
                self.seg_runs.extend(self.word_runs[runs..].iter().map(Run::measured));
                self.seg_widths.extend_from_slice(&self.word_widths[widths..]);
                self.seg_index[i] = Some((r0..self.seg_runs.len(), w0..self.seg_widths.len()));
            }
        }
    }

    /// Appends a run to the open line, merged into the last one when both share font and style.
    fn append(&mut self, open: &mut Open, style: usize, font: usize, text: Range<usize>, width: f32) {
        let start = self.text.len();
        self.text.push_str(&self.source[text]);
        let has_runs = self.runs.len() > open.runs;
        match self.runs.last_mut() {
            Some(last) if has_runs && last.font == font && last.style == style => {
                last.text.end = self.text.len();
                last.width += width;
            }
            _ => self.runs.push(Run { text: start..self.text.len(), style, font, width, blob: None, x: 0.0, level: 0, chars: 0..0, ink: None, shaped: false }),
        }
        open.width += width;
        let st = &self.styles[style];
        open.ascent = open.ascent.max(st.ascent);
        open.descent = open.descent.max(st.descent);
    }

    /// Appends the characters `chars` of the word.
    fn append_chars(&mut self, open: &mut Open, chars: Range<usize>) {
        let mut seen = 0;
        for r in 0..self.word_runs.len() {
            let run = &self.word_runs[r];
            let text = &self.source[run.text.clone()];
            let count = text.chars().count();
            let (from, to) = (chars.start.max(seen), chars.end.min(seen + count));
            if from < to {
                let byte = |k: usize| text.char_indices().nth(k - seen).map_or(text.len(), |(b, _)| b);
                let (a, b) = (byte(from), byte(to));
                let width: f32 = self.word_widths[from..to].iter().sum();
                let (style, font, start) = (run.style, run.font, run.text.start);
                self.append(open, style, font, start + a..start + b, width);
            }
            seen += count;
        }
    }

    fn append_word(&mut self, open: &mut Open) {
        for r in 0..self.word_runs.len() {
            let run = &self.word_runs[r];
            let (style, font, text, width) = (run.style, run.font, run.text.clone(), run.width);
            self.append(open, style, font, text, width);
        }
    }

    /// Drops the first `count` characters of the word (they went on a line).
    fn drop_chars(&mut self, count: usize) {
        self.word_widths.drain(..count);
        let source = &self.source;
        let mut left = count;
        self.word_runs.retain_mut(|run| {
            let text = &source[run.text.clone()];
            let chars = text.chars().count();
            if left >= chars {
                left -= chars;
                return false;
            }
            if left > 0 {
                run.text.start += text.char_indices().nth(left).map_or(text.len(), |(b, _)| b);
                left = 0;
            }
            true
        });
        let mut k = 0;
        for run in &mut self.word_runs {
            let chars = source[run.text.clone()].chars().count();
            run.width = self.word_widths[k..k + chars].iter().sum();
            k += chars;
        }
    }

    fn word_text_has_cjk(&self) -> bool {
        self.word_runs.iter().any(|r| self.source[r.text.clone()].chars().any(is_cjk))
    }

    /// C# FitAtBreak: the last place inside the word where a Chinese / Japanese line may break
    /// and `prefix` plus the word up to there still fits. Characters.
    fn fit_cjk(&self, prefix: f32, max_width: f32, spacing: f32) -> Option<usize> {
        if !self.word_text_has_cjk() {
            return None;
        }
        let (mut x, mut best, mut before, mut k) = (prefix, None, ' ', 0);
        for run in &self.word_runs {
            for c in self.source[run.text.clone()].chars() {
                if k > 0 && can_break_between(before, c) {
                    if x - spacing - max_width > 1.0 {
                        return best;
                    }
                    best = Some(k);
                }
                x += self.word_widths[k];
                before = c;
                k += 1;
            }
        }
        best
    }

    fn close(&mut self, open: &mut Open, new_paragraph: bool, spacing: f32, empty_style: usize) {
        let has_runs = self.runs.len() > open.runs;
        let (ascent, descent) = if has_runs {
            (open.ascent, open.descent)
        } else {
            let st = &self.styles[empty_style];
            (st.ascent, st.descent)
        };
        let width = if has_runs { open.width - spacing } else { 0.0 };
        let line = Line { runs: open.runs..self.runs.len(), text: open.text..self.text.len(), width, ascent, descent, new_paragraph, base_rtl: false, advances: 0..0, wrapped_spaces: None };
        self.lines.push(line);
        *open = Open { runs: self.runs.len(), text: self.text.len(), width: 0.0, ascent: 0.0, descent: 0.0 };
    }

    /// DrawnUi.React LayoutLines for one paragraph, plus the C# break inside Chinese / Japanese.
    fn layout_paragraph(&mut self, para: Range<usize>, prm: &Params, main: usize, keep: bool) {
        let mut open = Open { runs: self.runs.len(), text: self.text.len(), width: 0.0, ascent: 0.0, descent: 0.0 };
        let mut last_style = main;
        let mut new_paragraph = true;
        let sp = prm.spacing;
        let mut i = para.start;
        while i < para.end {
            let token = self.tokens[i];
            last_style = token.style;
            self.word_runs.clear();
            self.word_widths.clear();
            self.segment_at(i, sp);
            // Glued fragments (no space between spans) wrap as one word.
            while !keep && i + 1 < para.end && self.tokens[i + 1].space_before == 0 && self.tokens[i + 1].carried.is_none() {
                i += 1;
                self.segment_at(i, sp);
            }
            i += 1;
            loop {
                let has_runs = self.runs.len() > open.runs;
                let word_width: f32 = self.word_runs.iter().map(|r| r.width).sum();
                // Spaces that end the word hang past the line's end (kept spaces only).
                let hang = if keep { self.hang } else { 0.0 };
                // Spaces at a paragraph's start stay (C#); at a wrapped line's start they go.
                let space = (has_runs || new_paragraph) && (token.space_before > 0 || token.carried.is_some());
                let space_width = if space { Self::spaces_before(token).map(|st| self.styles[st].space + sp).sum() } else { 0.0 };
                // C#: a word gets 1 px of room (SkiaLabel `width - limitWidth > 1`), the character fit
                // rounds (`Math.Round(width) > limitWidth`): the width a label reports is rounded, so
                // a label given its own width back keeps its text on one line.
                let fits = |width: f32| width - sp - prm.max_width <= 1.0;
                let chars_fit = |width: f32| (width - sp).round() <= prm.max_width;
                if !prm.wrap || fits(open.width + space_width + word_width - hang) || (!has_runs && fits(word_width - hang)) {
                    if space {
                        self.append_spaces(&mut open, token, sp);
                    }
                    self.append_word(&mut open);
                    break;
                }
                if has_runs {
                    // Chinese / Japanese: the word fills the line up to its last break that fits.
                    if let Some(k) = self.fit_cjk(open.width + space_width, prm.max_width, sp).filter(|k| *k > 0) {
                        if space {
                            self.append_spaces(&mut open, token, sp);
                        }
                        self.append_chars(&mut open, 0..k);
                        self.close(&mut open, new_paragraph, sp, last_style);
                        new_paragraph = false;
                        self.drop_chars(k);
                        continue;
                    }
                    self.close(&mut open, new_paragraph, sp, last_style);
                    if space {
                        self.lines.last_mut().expect("closed").wrapped_spaces = Some(token);
                    }
                    new_paragraph = false;
                    continue;
                }
                if let Some(k) = self.fit_cjk(0.0, prm.max_width, sp).filter(|k| *k > 0) {
                    self.append_chars(&mut open, 0..k);
                    self.close(&mut open, new_paragraph, sp, last_style);
                    new_paragraph = false;
                    self.drop_chars(k);
                    continue;
                }
                // A word wider than the line breaks by characters.
                if space {
                    self.append_spaces(&mut open, token, sp);
                }
                let count = self.word_widths.len();
                for k in 0..count {
                    let width = self.word_widths[k];
                    if self.runs.len() > open.runs && !chars_fit(open.width + width) {
                        self.close(&mut open, new_paragraph, sp, last_style);
                        new_paragraph = false;
                    }
                    self.append_chars(&mut open, k..k + 1);
                }
                break;
            }
        }
        // Spaces the paragraph ends with stay on its last line (C#).
        if let Some(last) = para.end.checked_sub(1).filter(|l| *l >= para.start).map(|l| self.tokens[l]).filter(|t| t.trailing_space > 0) {
            let spaces = Token { space_before: last.trailing_space, carried: None, ..last };
            self.append_spaces(&mut open, spaces, sp);
        }
        self.close(&mut open, new_paragraph, sp, last_style);
    }

    /// Cuts the lines to `kept` and ends the last one with the ellipsis when the mode asks for
    /// it (DrawnUi.React LayoutLines, the MaxLines part).
    fn truncate(&mut self, kept: usize, prm: &Params, main: usize) {
        let Some(last) = self.lines.get(kept - 1) else { return };
        let (runs_end, text_end) = (last.runs.end, last.text.end);
        // C#: the last line is cut by characters, not words: it takes the next line of the same
        // paragraph and the loop below drops characters until the ellipsis fits.
        let next = self.lines.get(kept).filter(|n| prm.truncate && !n.new_paragraph).map(|n| {
            let runs: Vec<_> = self.runs[n.runs.clone()].iter().map(|r| (r.style, r.font, r.width, self.text[r.text.clone()].to_string())).collect();
            (last.wrapped_spaces, runs)
        });
        self.lines.truncate(kept);
        self.runs.truncate(runs_end);
        self.text.truncate(text_end);
        if !prm.truncate {
            return;
        }
        let sp = prm.spacing;
        let line = self.lines.len() - 1;
        if let Some((spaces, runs)) = next {
            let l = &self.lines[line];
            let has_runs = l.runs.end > l.runs.start;
            let mut open = Open { runs: l.runs.start, text: l.text.start, width: if has_runs { l.width + sp } else { 0.0 }, ascent: l.ascent, descent: l.descent };
            if let Some(token) = spaces.filter(|_| has_runs) {
                self.append_spaces(&mut open, token, sp);
            }
            for (style, font, width, text) in runs {
                let at = self.source.len();
                self.source.push_str(&text);
                self.append(&mut open, style, font, at..self.source.len(), width);
            }
            let l = &mut self.lines[line];
            (l.runs.end, l.text.end, l.ascent, l.descent) = (self.runs.len(), self.text.len(), open.ascent, open.descent);
        }
        let tail_style = self.runs.last().map_or(main, |r| r.style);
        self.word_runs.clear();
        self.word_widths.clear();
        let at = self.source.len();
        self.source.push_str(ELLIPSIS);
        let token = Token { start: at, end: self.source.len(), style: tail_style, space_before: 0, trailing_space: 0, carried: None };
        self.segment(token, sp);
        let ellipsis: f32 = self.word_runs.iter().map(|r| r.width).sum();
        let mut width: f32 = self.runs[self.lines[line].runs.clone()].iter().map(|r| r.width).sum();
        while self.runs.len() > self.lines[line].runs.start && width + ellipsis - sp > prm.max_width {
            let r = self.runs.len() - 1;
            let start = self.runs[r].text.start;
            width -= self.runs[r].width;
            // One character less, and no space at the end.
            self.text.pop();
            while self.text.len() > start && self.text.ends_with(' ') {
                self.text.pop();
            }
            if self.text.len() <= start {
                self.text.truncate(start);
                self.runs.pop();
                self.lines[line].runs.end -= 1;
                continue;
            }
            self.runs[r].text.end = self.text.len();
            let font = &self.fonts[self.runs[r].font];
            let text = &self.text[start..];
            self.runs[r].width = font.measure_str(text, None).0 + sp * font.count_str(text) as f32;
            width += self.runs[r].width;
        }
        let mut open = Open { runs: self.lines[line].runs.start, text: self.lines[line].text.start, width, ascent: 0.0, descent: 0.0 };
        self.append_word(&mut open);
        let l = &mut self.lines[line];
        l.runs.end = self.runs.len();
        l.text.end = self.text.len();
        l.width = open.width - sp;
        let st = &self.styles[tail_style];
        l.ascent = l.ascent.max(st.ascent);
        l.descent = l.descent.max(st.descent);
    }

    /// Lines with right-to-left text (C# draws one direction per shaped span; this is the
    /// Unicode bidirectional algorithm, `unicode-bidi`): every run is split where the direction
    /// changes and gets its level. A paragraph is right to left when its first strong letter is.
    /// Text without right-to-left letters is left as it is.
    fn split_bidi(&mut self) {
        if !self.text.chars().any(|c| shaping::is_rtl(c) || c == '\u{200F}') {
            return;
        }
        let old = std::mem::take(&mut self.runs);
        let mut base = unicode_bidi::Level::ltr();
        for li in 0..self.lines.len() {
            if li == 0 || self.lines[li].new_paragraph {
                let end = self.lines[li + 1..].iter().position(|l| l.new_paragraph).map_or(self.lines.len(), |k| li + 1 + k);
                let para = &self.text[self.lines[li].text.start..self.lines[end - 1].text.end];
                // The first strong character decides; the direction marks LRM, RLM and ALM count
                // as strong (C# SkiaLabel.Bidi).
                let strong_rtl = |c: char| match c {
                    '\u{200E}' => Some(false),
                    '\u{200F}' | '\u{061C}' => Some(true),
                    c if shaping::is_rtl(c) => Some(true),
                    c if c.is_alphabetic() => Some(false),
                    _ => None,
                };
                let rtl = para.chars().find_map(strong_rtl).unwrap_or(false);
                base = if rtl { unicode_bidi::Level::rtl() } else { unicode_bidi::Level::ltr() };
            }
            self.lines[li].base_rtl = base.is_rtl();
            let line_text = self.lines[li].text.clone();
            let start = self.runs.len();
            let info = unicode_bidi::BidiInfo::new(&self.text[line_text.clone()], Some(base));
            let level_at = |byte: usize| info.levels.get(byte - line_text.start).map_or(base.number(), |l| l.number());
            for run in &old[self.lines[li].runs.clone()] {
                let mut from = run.text.start;
                let mut level = level_at(from);
                for (b, _) in self.text[run.text.clone()].char_indices().skip(1) {
                    let at = run.text.start + b;
                    let next = level_at(at);
                    if next != level {
                        self.runs.push(Run { text: from..at, style: run.style, font: run.font, width: 0.0, blob: None, x: 0.0, level, chars: 0..0, ink: None, shaped: false });
                        (from, level) = (at, next);
                    }
                }
                self.runs.push(Run { text: from..run.text.end, style: run.style, font: run.font, width: 0.0, blob: None, x: 0.0, level, chars: 0..0, ink: None, shaped: false });
            }
            self.lines[li].runs = start..self.runs.len();
        }
    }

    /// One text blob per run: the glyphs on the baseline from x = 0, shaped where the text needs
    /// it (`shaping`), and where each run goes on its line.
    fn build_blobs(&mut self, spacing: f32) {
        self.split_bidi();
        let Layout { lines, runs, text, fonts, glyphs, widths, advances, lefts, rtl: rtl_chars, shaped, overhang, .. } = self;
        *overhang = (0.0, 0.0);
        for line in lines.iter_mut() {
            let first = advances.len();
            let mut bidi = false;
            for run in &mut runs[line.runs.clone()] {
                let font = &fonts[run.font];
                let run_text = &text[run.text.clone()];
                let rtl = run.level % 2 == 1;
                run.chars = advances.len()..advances.len();
                bidi |= run.level > 0;
                if (rtl || run_text.chars().any(shaping::needs_shaping)) && shaping::shape(font, run_text, rtl, spacing, shaped).is_some() {
                    advances.extend_from_slice(&shaped.advances);
                    run.chars.end = advances.len();
                    run.width = shaped.width;
                    run.shaped = true;
                    if !shaped.glyphs.is_empty() {
                        run.ink = glyph_ink(font, &shaped.glyphs, shaped.positions.first().map_or(0.0, |p| p.x), shaped.positions.last().map_or(0.0, |p| p.x));
                        let mut builder = TextBlobBuilder::new();
                        let (blob_glyphs, positions) = builder.alloc_run_pos(font, shaped.glyphs.len(), None);
                        blob_glyphs.copy_from_slice(&shaped.glyphs);
                        positions.copy_from_slice(&shaped.positions);
                        run.blob = builder.make();
                    }
                    continue;
                }
                glyph_widths(font, run_text, glyphs, widths);
                // An ignorable code point the font lacks: the space glyph (nothing), no room.
                for (k, c) in run_text.chars().enumerate() {
                    if glyphs[k] == 0 && ignorable(c) {
                        glyphs[k] = font.unichar_to_glyph(' ' as i32);
                        widths[k] = 0.0;
                    }
                }
                advances.extend(widths.iter().map(|w| w + spacing));
                run.chars.end = advances.len();
                run.width = widths.iter().map(|w| w + spacing).sum();
                if glyphs.is_empty() {
                    continue;
                }
                let mut builder = TextBlobBuilder::new();
                let (blob_glyphs, positions) = builder.alloc_run_pos_h(font, glyphs.len(), 0.0, None);
                blob_glyphs.copy_from_slice(glyphs);
                let mut x = 0.0;
                for (position, width) in positions.iter_mut().zip(widths.iter()) {
                    *position = x;
                    x += width + spacing;
                }
                let last_x = positions.last().copied().unwrap_or(0.0);
                run.ink = glyph_ink(font, glyphs, 0.0, last_x);
                run.blob = builder.make();
            }
            line.advances = first..advances.len();
            let line_runs = &mut runs[line.runs.clone()];
            if !line_runs.is_empty() {
                line.width = line_runs.iter().map(|r| r.width).sum::<f32>() - spacing;
            }
            place_runs(line_runs, bidi);
            // Where each character is drawn: left to right runs from their x, right to left runs from
            // their right end.
            lefts.resize(advances.len(), 0.0);
            rtl_chars.resize(advances.len(), false);
            for run in line_runs.iter() {
                let backwards = run.level % 2 == 1;
                let mut x = if backwards { run.x + run.width } else { run.x };
                for k in run.chars.clone() {
                    rtl_chars[k] = backwards;
                    if backwards {
                        x -= advances[k];
                        lefts[k] = x;
                    } else {
                        lefts[k] = x;
                        x += advances[k];
                    }
                }
            }
            // Ink past the line's box: a negative side bearing ("j"), an italic slant.
            for run in line_runs.iter() {
                if let Some((left, right)) = run.ink {
                    overhang.0 = overhang.0.max(-(run.x + left));
                    overhang.1 = overhang.1.max(run.x + right - line.width);
                }
            }
        }
    }
}

/// Where the ink of a run's first glyph starts and its last glyph's ends, pixels from the run's
/// start: the glyphs' bounds (side bearings and the font's skew included) at their positions.
fn glyph_ink(font: &Font, glyphs: &[GlyphId], first_x: f32, last_x: f32) -> Option<(f32, f32)> {
    let (first, last) = (*glyphs.first()?, *glyphs.last()?);
    let mut bounds = [Rect::default(); 2];
    font.get_bounds(&[first, last], &mut bounds, None);
    let left = if bounds[0].is_empty() { first_x } else { first_x + bounds[0].left };
    let right = if bounds[1].is_empty() { last_x } else { last_x + bounds[1].right };
    Some((left, right))
}

/// Where each run of a line is drawn: one after the other, or in a line with right-to-left text
/// in visual order (Unicode rule L2: from the highest level down to the lowest odd one, every
/// sequence of runs at that level or higher is reversed).
fn place_runs(runs: &mut [Run], bidi: bool) {
    let mut order: Vec<usize> = (0..runs.len()).collect();
    if bidi {
        let highest = runs.iter().map(|r| r.level).max().unwrap_or(0);
        let lowest_odd = runs.iter().map(|r| r.level).filter(|l| l % 2 == 1).min().unwrap_or(highest + 1);
        let mut level = highest;
        while level >= lowest_odd && level > 0 {
            let mut i = 0;
            while i < order.len() {
                if runs[order[i]].level >= level {
                    let start = i;
                    while i < order.len() && runs[order[i]].level >= level {
                        i += 1;
                    }
                    order[start..i].reverse();
                } else {
                    i += 1;
                }
            }
            level -= 1;
        }
    }
    let mut x = 0.0;
    for k in order {
        runs[k].x = x;
        x += runs[k].width;
    }
}

/// Enter, Space or a screen reader's activation on a label whose whole text is links or tapped
/// spans (C# SkiaLabel.OnAccessibilityActivated): its first one is tapped. False for any other
/// label, which is tapped as every control.
pub(crate) fn activate_link_label(tree: &mut crate::Tree, id: ControlId) -> bool {
    let Some(mut node) = tree.take(id) else { return false };
    let mut hit = false;
    if let Some(control) = node.kind.as_deref_mut() {
        let links = part_mut::<SkiaRichLabel>(control).is_some_and(|r| r.link_tapped.is_some());
        if let Some(label) = part_mut::<SkiaLabel>(control) {
            let linked = |s: &TextSpan| s.tapped.is_some() || (links && !s.tag.is_empty());
            let mut texts = label.spans.iter().enumerate().filter(|(_, s)| !s.text.trim().is_empty()).peekable();
            let first = texts.peek().map(|(i, _)| *i);
            if let Some(first) = first
                && texts.all(|(_, s)| linked(s))
            {
                label.pending_tap = Some(first);
                hit = true;
            }
        }
    }
    tree.put_back(node);
    if hit {
        animators::start_frame(tree, id, fire_span_tap);
    }
    hit
}

/// A frame animator that runs the handler of a tapped span with the app state, then ends.
fn fire_span_tap(id: ControlId, _time_ms: f64, state: &mut dyn Any, cx: &mut Cx<'_>) -> FrameTick {
    let mut tick = FrameTick { keep: false, state_touched: false };
    let Some(mut node) = cx.tree.take(id) else { return tick };
    let mut queue = Vec::new();
    if let Some(control) = node.kind.as_deref_mut() {
        // A rich label answers a tap on a link itself.
        let mut link = None;
        if let Some(rich) = part_mut::<SkiaRichLabel>(control) {
            link = rich.take_link_tap();
        }
        let mut span = None;
        if link.is_none()
            && let Some(label) = part_mut::<SkiaLabel>(control)
            && let Some(index) = label.pending_tap.take()
            && let Some(handler) = label.spans.get_mut(index).and_then(|s| s.tapped.take())
        {
            span = Some((index, handler));
        }
        if let Some((url, mut handler)) = link {
            handler(Raw { id, control, base: &mut node.base, queue: &mut queue }, state, cx, &url);
            tick.state_touched = true;
            if let Some(rich) = part_mut::<SkiaRichLabel>(control) {
                rich.link_tapped = Some(handler);
            }
        } else if let Some((index, mut handler)) = span {
            handler(Raw { id, control, base: &mut node.base, queue: &mut queue }, state, cx);
            tick.state_touched = true;
            if let Some(span) = part_mut::<SkiaLabel>(control).and_then(|l| l.spans.get_mut(index)) {
                span.tapped = Some(handler);
            }
        }
    }
    cx.tree.put_back(node);
    cx.tree.queue.append(&mut queue);
    tick
}

impl SkiaLabel {
    /// One layout with the font sizes times `k` (1 = as set); also whether it fits the width as
    /// FitHorizontal wants.
    fn measure_at(&mut self, cx: &mut LayoutCx, width: f32, height: f32, k: f32) -> (Size, bool) {
        self.fitted = k;
        // Whole pixels as set; a fitted size keeps its fraction.
        let font_px = |points: f32| if k == 1.0 { (points * cx.scale).round() } else { points * cx.scale * k };
        let scale = cx.scale;
        let padding = cx.base().p.padding;
        let (px, py) = (padding.horizontal() * scale, padding.vertical() * scale);
        let key = (self.p.text.len(), self.spans.len(), self.spans.iter().map(|s| s.text.len()).sum());
        if let Some(r) = &self.reuse
            && !cx.base().need_measure
            && r.scale == scale
            && r.key == key
            && width - px - self.extra.0 >= r.needs.0
            && height - py - self.extra.1 >= r.needs.1
        {
            return (r.size, true);
        }
        self.reuse = None;
        // Everything the shaped words depend on: a measure asked again with these unchanged (a
        // parent invalidated, the room changed) breaks the kept words into lines without shaping
        // or measuring them again.
        let shape_key = {
            use std::hash::{Hash, Hasher};
            let p = &self.p;
            let mut h = std::collections::hash_map::DefaultHasher::new();
            (scale.to_bits(), k.to_bits(), cx.fonts.generation(), p.font_size.to_bits(), p.character_spacing.to_bits(), p.font_weight).hash(&mut h);
            (&p.text, &p.font_family, &p.font_family_fallback, p.fallback_character, p.system_font_fallback, p.keep_spaces_on_line_breaks).hash(&mut h);
            std::mem::discriminant(&p.font_attributes).hash(&mut h);
            std::mem::discriminant(&p.text_transform).hash(&mut h);
            (p.line_break_mode == LineBreakMode::NoWrap).hash(&mut h);
            for s in &self.spans {
                (&s.text, &s.font_family, s.font_size.map(f32::to_bits), s.font_weight, s.is_bold, s.is_italic, s.is_visible).hash(&mut h);
            }
            h.finish()
        };
        let relayout = self.shaped == Some(shape_key);
        let p = &self.p;
        let keep = p.keep_spaces_on_line_breaks;
        let layout = &mut self.layout;
        self.serial = self.serial.wrapping_add(1);
        self.block = (0.0, 0.0);
        let main = if relayout {
            layout.clear_lines();
            0
        } else {
            layout.clear();
            self.shaped = None;

            // Styles: the label's own, then one per span.
            let bold = p.font_attributes.is_bold();
            let italic = p.font_attributes.is_italic();
            let weight = if p.font_weight > 0 { p.font_weight } else if bold { BOLD } else { 0 };
            let system = p.system_font_fallback;
            let Some(main) = layout.add_style(cx.fonts, &p.font_family, &p.font_family_fallback, weight, italic, font_px(p.font_size), None, system) else {
                return (Size::new(px, py), true);
            };
            let (mut top, mut bottom) = (0f32, 0f32);
            if p.font_family.is_empty() && let Some(alias) = cx.fonts.default_alias() && self.default_family != alias {
                self.default_family = alias.to_owned();
            }
            let wrap = p.line_break_mode != LineBreakMode::NoWrap;
            if self.spans.is_empty() {
                layout.add_tokens(cx.fonts, &p.text, main, p.text_transform, p.fallback_character, keep, wrap);
            } else {
                for (index, span) in self.spans.iter().enumerate().filter(|(_, s)| s.is_visible && !s.text.is_empty()) {
                    let span_weight = if span.font_weight > 0 {
                        span.font_weight
                    } else if span.is_bold {
                        BOLD
                    } else {
                        weight
                    };
                    let family = span.font_family.as_deref().unwrap_or(&p.font_family);
                    let size = font_px(span.font_size.unwrap_or(p.font_size));
                    let fallback = &p.font_family_fallback;
                    let Some(style) = layout.add_style(cx.fonts, family, fallback, span_weight, italic || span.is_italic, size, Some(index), system) else { continue };
                    layout.add_tokens(cx.fonts, &span.text, style, p.text_transform, p.fallback_character, keep, wrap);
                }
            }
            let mut right = 0f32;
            for font in &layout.fonts {
                let (_, m) = font.metrics();
                top = top.max(m.ascent - m.top);
                bottom = bottom.max(m.bottom - m.descent);
                // A synthetic italic leans right by its skew times the height above the baseline.
                right = right.max(-font.skew_x() * -m.top);
            }
            self.overshoot = (top, bottom, right);
            self.spoken.clear();
            for span in &self.spans {
                self.spoken.push_str(&span.text);
            }
            if self.spans.is_empty() && p.text.is_empty() && !keep {
                return (Size::new(px, py), true);
            }
            // Text of spaces only, or only hidden spans: one empty line (DrawnUi.React).
            if layout.paragraphs.is_empty() {
                layout.paragraphs.push(0..0);
            }
            layout.spread_trailing_spaces();
            self.shaped = Some(shape_key);
            main
        };

        let stroke = if p.stroke_width > 0.0 && p.stroke_color.a() > 0 { p.stroke_width * 2.0 * scale } else { 0.0 };
        let (shadow_w, shadow_h) = if p.drop_shadow_size > 0.0 && p.drop_shadow_color.a() > 0 {
            ((p.drop_shadow_size + p.drop_shadow_offset_x) * scale, (p.drop_shadow_size + p.drop_shadow_offset_y) * scale)
        } else {
            (0.0, 0.0)
        };
        self.extra = (stroke + shadow_w, stroke + shadow_h, stroke);
        let main_style = &layout.styles[main];
        // DrawnUi.Net: LineHeightPixels, the main font's rounded line; paragraphs part by it and its gap.
        self.leading = main_style.leading;
        self.strut = (main_style.ascent, main_style.descent);
        let strut = self.strut;
        let main_box = ((main_style.ascent + main_style.descent) * p.line_height).round();
        self.paragraph_space = (main_box + Self::gap_after(self.leading, main_box, p.line_spacing)) * p.paragraph_spacing;
        let prm = Params {
            wrap: p.line_break_mode != LineBreakMode::NoWrap,
            truncate: matches!(p.line_break_mode, LineBreakMode::TailTruncation | LineBreakMode::HeadTruncation | LineBreakMode::MiddleTruncation),
            max_width: (width - px - self.extra.0).max(0.0),
            max_height: (height - py - self.extra.1).max(0.0),
            max_lines: p.max_lines,
            spacing: scale * (p.character_spacing - 1.0),
            line_height: p.line_height,
            line_spacing: p.line_spacing,
            paragraph_space: self.paragraph_space,
        };
        for i in 0..layout.paragraphs.len() {
            let para = layout.paragraphs[i].clone();
            layout.layout_paragraph(para, &prm, main, keep);
        }

        // MaxLines and the height limit (C#): lines are kept while they fit, at least one.
        let mut kept = layout.lines.len();
        if prm.max_lines > 0 {
            kept = kept.min(prm.max_lines as usize);
        }
        let (uniform, leading) = (p.line_height_uniform, self.leading);
        let tallest = |lines: &[Line]| lines.iter().fold(0f32, |most, l| most.max(Self::own_line_box(l, strut, prm.line_height)));
        let box_of = |l: &Line, tallest: f32| if uniform { tallest } else { Self::own_line_box(l, strut, prm.line_height) };
        let all = tallest(&layout.lines);
        let (mut used, mut fit, mut gap) = (0.0, 0, 0.0);
        for (i, l) in layout.lines.iter().enumerate() {
            let line_box = box_of(l, all);
            used += gap + line_box;
            gap = Self::gap_after(leading, line_box, prm.line_spacing);
            if l.new_paragraph && i > 0 {
                used += prm.paragraph_space;
            }
            if used > prm.max_height && fit > 0 {
                break;
            }
            fit += 1;
        }
        kept = kept.min(fit);
        let natural = prm.max_width.is_infinite() && kept == layout.lines.len();
        let one_line_each = kept == layout.lines.len() && layout.lines.len() == layout.paragraphs.len();
        if kept < layout.lines.len() {
            self.shaped = None;
            layout.truncate(kept, &prm, main);
        }
        layout.build_blobs(prm.spacing);

        let lines = &layout.lines;
        let text_width = lines.iter().fold(0f32, |w, l| w.max(l.width));
        // Each line its own height, or all as tall as the tallest kept one (line_height_uniform).
        let kept_tallest = tallest(lines);
        self.line_boxes.clear();
        self.line_boxes.extend(lines.iter().map(|l| box_of(l, kept_tallest)));
        let mut text_height = 0.0;
        for (i, l) in lines.iter().enumerate() {
            let line_box = self.line_boxes[i];
            text_height += if i + 1 < lines.len() { line_box + Self::gap_after(leading, line_box, prm.line_spacing) } else { line_box };
            if l.new_paragraph && i > 0 {
                text_height += prm.paragraph_space;
            }
        }
        // C#: every paragraph on one line, nothing cut, no line wider than the box (1 px tolerance).
        let fits = one_line_each && text_width <= prm.max_width + 1.0;
        self.block = (text_width + self.extra.0, text_height + self.extra.1);
        // C#: the widest line rounded to whole pixels ("Tab" 27.56 -> 28, "Left" 28.35 -> 28).
        let size = Size::new(self.block.0.round() + px, self.block.1.ceil() + py);
        if natural {
            self.reuse = Some(Reuse { scale, key, needs: (text_width, used), size });
        }
        (size, fits)
    }
}

impl Control for SkiaLabel {
    /// Text alone: no background, stroke, drop shadow, span backgrounds, underline, strikeout or
    /// selection (`paint::fold_opacity`).
    fn folds_opacity(&self, base: &crate::tree::Base) -> bool {
        !base.p.background_color.is_some_and(|c| c.a() > 0)
            && !self.has_stroke()
            && !self.has_shadow()
            && self.selection.length == 0
            && self.spans.iter().all(|s| s.background_color.is_none() && !s.underline && !s.strikeout)
    }

    fn measure(&mut self, cx: &mut LayoutCx, width: f32, height: f32) -> Size {
        if self.p.auto_size == AutoSizeType::None || !(width.is_finite() && width > 0.0 && height > 0.0) {
            return self.measure_at(cx, width, height, 1.0).0;
        }
        let (size, fits) = self.measure_at(cx, width, height, 1.0);
        if fits {
            return size;
        }
        // FitHorizontal: the largest font that fits, to a tenth of a pixel (C# steps down by 0.1 px).
        let full = self.p.font_size * cx.scale;
        let (mut lo, mut hi) = (0.0f32, 1.0f32);
        let mut best = None;
        while (hi - lo) * full > 0.1 {
            let k = (lo + hi) / 2.0;
            let (size, fits) = self.measure_at(cx, width, height, k);
            if fits {
                lo = k;
                best = Some((k, size));
            } else {
                hi = k;
            }
        }
        // C# steps down from the set size by 0.1 px: the first size on that grid that fits.
        let best = best.map(|(k, size)| {
            let grid = 1.0 - ((1.0 - k) * full / 0.1 - 1e-3).ceil() * 0.1 / full;
            (grid.min(k), size)
        });
        match best {
            Some((k, size)) if self.fitted == k => size,
            Some((k, _)) => self.measure_at(cx, width, height, k).0,
            // Nothing fits even a tenth of a pixel: the smallest size tried.
            None => self.measure_at(cx, width, height, (0.1 / full).min(1.0)).0,
        }
    }

    fn arrange(&mut self, cx: &mut LayoutCx) {
        let base = cx.base();
        self.hit_area = (self.text_area(base.rect, base.p.padding, cx.scale), cx.scale);
        self.arranged = base.rect;
    }

    /// React GetAccessibilityTextLines: every laid-out line in points from the drawing rect's
    /// corner, with the CSS font that lines the selectable text up with the glyphs.
    fn accessibility_text_lines(&self, scale: f32) -> Vec<crate::ui::AccessibilityTextLine> {
        let p = &self.p;
        let main = if p.font_family.is_empty() { self.default_family.as_str() } else { p.font_family.as_str() };
        let fallbacks = p.font_family_fallback.split(',').map(str::trim);
        let family = std::iter::once(main).chain(fallbacks).filter(|f| !f.is_empty()).collect::<Vec<_>>().join(", ");
        let font_weight = if p.font_weight > 0 { p.font_weight } else if p.font_attributes.is_bold() { 600 } else { 400 };
        let (origin, s) = (Point::new(self.arranged.left, self.arranged.top), scale.max(0.1));
        self.placed(self.hit_area.0)
            .map(|(line, at, height)| crate::ui::AccessibilityTextLine {
                text: self.layout.text[line.text.clone()].to_owned(),
                left: (at.x - origin.x) / s,
                top: (at.y - origin.y) / s,
                width: line.width / s,
                height: height / s,
                font_family: family.clone(),
                font_weight,
                font_size: p.font_size,
            })
            .collect()
    }

    /// The hand over a span that takes taps (DrawnUi.React WantsPointerCursor).
    fn cursor(&self, local: Point) -> Option<Cursor> {
        self.span_at(local).map(|_| Cursor::Pointer)
    }

    /// The text, or the text of the spans (C# OnTextInternalChanged).
    fn accessibility_label(&self) -> Option<std::borrow::Cow<'_, str>> {
        let text = if self.spans.is_empty() { &self.p.text } else { &self.spoken };
        (!text.is_empty()).then(|| text.as_str().into())
    }

    /// Glyph ink past the line box and the shadow beyond the measured band, whole pixels (C#
    /// ComputeEffectsMargin): a cache keeps them.
    fn effects_margin(&self, scale: f32) -> Thickness {
        // Ink past the glyph boxes: above and below the font's metrics, a slant, the side bearings of
        // the first and last glyph of a line (the hook of "j").
        let (ink_left, ink_right) = self.layout.overhang;
        let (mut left, mut top, mut right, mut bottom) =
            (ink_left.max(0.0).ceil(), self.overshoot.0.ceil(), self.overshoot.2.max(ink_right).ceil(), self.overshoot.1.ceil());
        if self.has_shadow() {
            let p = &self.p;
            let (size, x, y) = (p.drop_shadow_size * scale, p.drop_shadow_offset_x * scale, p.drop_shadow_offset_y * scale);
            left = left.max((size - x).max(0.0));
            top = top.max((size - y).max(0.0));
            right = right.max((size + x).max(0.0));
            bottom = bottom.max((size + y).max(0.0));
        }
        Thickness::new(left, top, right, bottom)
    }

    /// `fill_gradient` goes to one place: the background when the label has one (a background color
    /// with alpha above 0), where the glyphs keep `text_color`; else the glyphs.
    fn paint_background(&self, cx: &mut PaintCx) {
        if has_background(cx) {
            crate::paint::paint_background_rect(cx);
        }
    }

    fn paint(&self, cx: &mut PaintCx) {
        if self.layout.lines.is_empty() {
            return;
        }
        let scale = cx.scale;
        let p = &self.p;
        let inner = self.text_area(cx.rect, cx.base().p.padding, scale);
        let by_lines = p.gradient_by_lines;
        let fill_gradient = if has_background(cx) { &None } else { &cx.base().p.fill_gradient };
        let stroke_gradient = &p.stroke_gradient;

        // Shaders are built at the origin of the rect they fill; the canvas is moved there.
        let mut shaders = self.shaders.borrow_mut();
        let box_size = (inner.width(), inner.height());
        if shaders.serial != self.serial || shaders.fill != *fill_gradient || shaders.stroke != *stroke_gradient || (!by_lines && shaders.box_size != box_size) {
            shaders.serial = self.serial;
            shaders.fill = fill_gradient.clone();
            shaders.stroke = stroke_gradient.clone();
            shaders.box_size = box_size;
            shaders.lines.clear();
            let build = |rect: Rect| {
                let fill = fill_gradient.as_deref().and_then(|g| create_gradient(g, rect, (0.0, 0.0)));
                let stroke = stroke_gradient.as_deref().and_then(|g| create_gradient(g, rect, (0.0, 0.0)));
                (fill, stroke)
            };
            if by_lines {
                for (line, &line_box) in self.layout.lines.iter().zip(&self.line_boxes) {
                    shaders.lines.push(build(Rect::from_wh(line.width, line_box)));
                }
            } else {
                shaders.lines.push(build(Rect::from_wh(box_size.0, box_size.1)));
            }
        }

        let sp = scale * (p.character_spacing - 1.0);
        let mut fill = Paint::default();
        fill.set_anti_alias(true);
        let mut stroke = Paint::default();
        stroke.set_anti_alias(true);
        stroke.set_style(PaintStyle::Stroke);
        stroke.set_stroke_width(p.stroke_width * 2.0 * scale);
        stroke.set_color(p.stroke_color);
        let mut shadow = Paint::default();
        shadow.set_anti_alias(true);
        shadow.set_style(PaintStyle::Stroke);
        shadow.set_stroke_width(p.drop_shadow_size * 2.0 * scale);
        shadow.set_color(p.drop_shadow_color);
        let shadow_offset = ((p.drop_shadow_offset_x * scale).trunc(), (p.drop_shadow_offset_y * scale).trunc());
        let (has_stroke, has_shadow) = (self.has_stroke(), self.has_shadow());
        let mut deco = Paint::default();
        deco.set_anti_alias(true);
        deco.set_style(PaintStyle::Stroke);
        let mut background = Paint::default();
        background.set_anti_alias(true);
        let canvas = cx.canvas;

        for (index, (line, origin, height)) in self.placed(inner).enumerate() {
            // The shader's origin: the line, or the box.
            let (shader_origin, shader) = if by_lines {
                (origin, shaders.lines.get(index))
            } else {
                (Point::new(inner.left, inner.top), shaders.lines.first())
            };
            let (fill_shader, stroke_shader) = shader.map_or((None, None), |(f, s)| (f.clone(), s.clone()));
            fill.set_shader(fill_shader);
            stroke.set_shader(stroke_shader);
            canvas.save();
            canvas.translate(shader_origin);
            let (line_x, y) = (origin.x - shader_origin.x, origin.y - shader_origin.y);
            let baseline = y + self.baseline_in(line, height);
            for run in &self.layout.runs[line.runs.clone()] {
                // A shaped run sits on a whole device pixel, x and baseline (DrawnUi.Net's shaped path).
                let (x, baseline) = if run.shaped {
                    ((shader_origin.x + line_x + run.x).round() - shader_origin.x, (shader_origin.y + baseline).round() - shader_origin.y)
                } else {
                    (line_x + run.x, baseline)
                };
                let style = &self.layout.styles[run.style];
                let span = style.span.map(|i| &self.spans[i]);
                let width = run.width - sp;
                if let Some(color) = span.and_then(|s| s.background_color) {
                    background.set_color(color);
                    canvas.draw_rect(Rect::new(x, y, x + width, y + height), &background);
                }
                let color = span.and_then(|s| s.text_color).unwrap_or(p.text_color);
                if let Some(blob) = &run.blob {
                    // C# DrawText order: drop shadow, stroke, fill.
                    if has_shadow {
                        canvas.draw_text_blob(blob, (x + shadow_offset.0, baseline + shadow_offset.1), &shadow);
                    }
                    if has_stroke {
                        canvas.draw_text_blob(blob, (x, baseline), &stroke);
                    }
                    fill.set_color(color);
                    // A folded opacity (`paint::fold_opacity`): a text-only label takes it here.
                    if cx.alpha < 1.0 {
                        fill.set_alpha_f(fill.alpha_f() * cx.alpha);
                    }
                    canvas.draw_text_blob(blob, (x, baseline), &fill);
                }
                if let Some(span) = span {
                    // DrawnUi.React: the underline 1 scaled px under the baseline, the strikeout at half an x-height.
                    if span.underline && span.underline_width != 0.0 {
                        let w = if span.underline_width > 0.0 { span.underline_width * scale } else { -span.underline_width };
                        let yl = (baseline + scale).round();
                        deco.set_color(color);
                        deco.set_stroke_width(w);
                        canvas.draw_line((x, yl), (x + width, yl), &deco);
                    }
                    if span.strikeout {
                        let yl = (baseline - style.size_px * X_HEIGHT / 2.0).round();
                        deco.set_color(span.strikeout_color);
                        deco.set_stroke_width(span.strikeout_width * scale);
                        canvas.draw_line((x, yl), (x + width, yl), &deco);
                    }
                }
            }
            canvas.restore();
        }
        if self.selection.length > 0 && cx.base().p.accessibility_text_selectable {
            self.paint_selection(canvas, inner, cx.rect, scale);
        }
    }

    /// Ctrl+C (Cmd+C) copies the selection, Ctrl+A selects all, while the label holds it.
    fn on_key(&mut self, cx: &mut GestureCx, event: &KeyEvent) -> bool {
        let m = event.modifiers();
        if event.kind != KeyKind::Down || !(m.ctrl || m.meta) || !cx.base().p.accessibility_text_selectable {
            return false;
        }
        match event.key {
            "KeyC" => self.copy_selection(cx),
            "KeyA" => {
                let count = self.selection_source().0.chars().count();
                self.select(cx, 0, count);
                true
            }
            _ => false,
        }
    }

    /// The app showed its own menu for a touch selection: the Copy button stays away.
    fn on_touch_context_menu(&mut self, cx: &mut GestureCx, taken: bool) {
        if taken && self.selection.touch && !self.selection.copy_hidden {
            self.selection.copy_hidden = true;
            cx.invalidate(Dirty::DRAW);
        }
    }

    /// The focus moved elsewhere (a click outside): the selection goes.
    fn on_focus_changed(&mut self, cx: &mut GestureCx, focused: bool) {
        if !focused {
            self.clear_selection(cx);
        }
    }

    /// Selectable text takes the pointer (`select_text`); a tap on a span with a handler: the
    /// handler runs on the next frame with the app state.
    fn on_gesture(&mut self, cx: &mut GestureCx, gesture: &Gesture) -> Handled {
        if cx.base().p.accessibility_text_selectable && self.select_text(cx, gesture) {
            return Handled::Yes;
        }
        if gesture.kind != GestureKind::Tapped || self.spans.is_empty() {
            return Handled::No;
        }
        let Some(span) = self.span_at(cx.point) else { return Handled::No };
        self.pending_tap = Some(span);
        let (id, point, base) = (cx.id, cx.point, cx.base());
        let (rect, scale, color) = (base.rect, base.scale, base.p.touch_effect_color);
        let (x, y) = ((point.x - rect.left) / scale, (point.y - rect.top) / scale);
        // The ripple for a finger, a pen or the left mouse button only; the span's tap still runs.
        if gesture.is_primary() {
            cx.cx().play_ripple(id, color, x, y, 0.0);
        }
        animators::start_frame(cx.tree, id, fire_span_tap);
        Handled::Yes
    }
}

/// The label has a background: a background color with alpha above 0.
fn has_background(cx: &PaintCx) -> bool {
    cx.base().p.background_color.is_some_and(|c| c.a() > 0)
}

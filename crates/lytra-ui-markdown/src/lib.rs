//! Markdown shown formatted, like Warp's "Rendered" view: headings, text
//! with bold, italic, code and links, lists and task lists, quotes, code
//! blocks, tables and rules.
//!
//! [`parse`] turns the text into [`Block`]s (pure, unit-tested); [`paint`]
//! lays them out, wrapping lines to the width, and draws them. Raw HTML is
//! left out; images show their description.

use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};

use lytra_ui_core::{Rect, Rgb};
use lytra_ui_render::{FontKind, Painter, TextStyle};
use lytra_ui_theme::Theme;
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

/// Sizes in logical pixels (multiplied by the display scale).
const PAD: f32 = 28.0;
const MAX_WIDTH: f32 = 820.0;
const TEXT_SIZE: f32 = 14.0;
const CODE_SIZE: f32 = 12.5;
const HEADING_SIZES: [f32; 6] = [26.0, 21.0, 17.5, 15.5, 14.0, 13.0];
const LINE_SPACING: f32 = 1.55;
const BLOCK_GAP: f32 = 12.0;
const LIST_INDENT: f32 = 24.0;
const QUOTE_INDENT: f32 = 18.0;
const CODE_PAD: f32 = 12.0;
const CELL_PAD: f32 = 10.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub code: bool,
    pub strike: bool,
    /// Image descriptions and the like: dimmer.
    pub muted: bool,
}

/// A piece of text in one style.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Span {
    pub text: String,
    pub style: Style,
    /// Index of its target in [`Markdown::links`].
    pub link: Option<usize>,
}

/// What a list item starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Marker {
    /// A later paragraph of the same item.
    None,
    Bullet,
    Number(u64),
    Task(bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// Level 1 to 6.
    Heading(u8),
    Paragraph,
    Item(Marker),
    Code(Vec<String>),
    Rule,
    /// Rows of cells; the first row is the header.
    Table(Vec<Vec<Vec<Span>>>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub kind: Kind,
    pub spans: Vec<Span>,
    /// How deep in lists (items and what they hold).
    pub depth: u8,
    /// How deep in quotes.
    pub quote: u8,
    /// The line of the text where it starts, from 0.
    pub line: usize,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Markdown {
    pub blocks: Vec<Block>,
    /// Link targets, as written.
    pub links: Vec<String>,
}

impl Markdown {
    /// The plain text of a block's spans.
    fn block_text(block: &Block) -> String {
        block.spans.iter().map(|s| s.text.as_str()).collect()
    }
}

/// What the height of block `index` depends on, besides the width.
fn print(blocks: &[Block], index: usize) -> u64 {
    let mut hasher = DefaultHasher::new();
    // Where a link goes is not seen.
    let spans = |spans: &[Span], hasher: &mut DefaultHasher| {
        spans.len().hash(hasher);
        for span in spans {
            (&span.text, span.style, span.link.is_some()).hash(hasher);
        }
    };
    let block = &blocks[index];
    std::mem::discriminant(&block.kind).hash(&mut hasher);
    match &block.kind {
        Kind::Heading(level) => (level, index > 0).hash(&mut hasher),
        // The next one of a list sits closer.
        Kind::Item(marker) => {
            (marker, blocks.get(index + 1).is_some_and(|next| next.depth > 0)).hash(&mut hasher);
        }
        Kind::Code(lines) => lines.hash(&mut hasher),
        Kind::Table(rows) => {
            for row in rows {
                row.len().hash(&mut hasher);
                row.iter().for_each(|cell| spans(cell, &mut hasher));
            }
        }
        Kind::Paragraph | Kind::Rule => {}
    }
    (block.depth, block.quote).hash(&mut hasher);
    spans(&block.spans, &mut hasher);
    hasher.finish()
}

/// GitHub's anchor for a heading: "## Hello, World" → "hello-world".
pub fn slug(text: &str) -> String {
    text.trim()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            c if c.is_alphanumeric() || c == '-' || c == '_' => Some(c.to_ascii_lowercase()),
            _ => None,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

pub fn parse(text: &str) -> Markdown {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut b = Builder::default();
    let mut lines = text.match_indices('\n').map(|(at, _)| at).peekable();
    let mut line = 0;
    for (event, range) in Parser::new_ext(text, options).into_offset_iter() {
        // What ends says where it started, which may be further up.
        if matches!(event, Event::End(TagEnd::CodeBlock | TagEnd::Table)) {
            b.line = b.opened;
        } else {
            while lines.next_if(|&at| at < range.start).is_some() {
                line += 1;
            }
            b.line = line;
        }
        b.event(event);
    }
    b.flush();
    Markdown { blocks: b.blocks, links: b.links }
}

/// The state while reading the parser's events.
#[derive(Debug, Default)]
struct Builder {
    blocks: Vec<Block>,
    links: Vec<String>,
    current: Option<Block>,
    style: Style,
    bold: u8,
    italic: u8,
    link: Option<usize>,
    /// Open lists: the next number of ordered ones.
    lists: Vec<Option<u64>>,
    /// Marker of an item whose text has not started.
    pending: Option<Marker>,
    quote: u8,
    code: Option<String>,
    table: Option<Vec<Vec<Vec<Span>>>>,
    in_image: bool,
    /// Of the event being read.
    line: usize,
    /// The line where the code or the table being read started.
    opened: usize,
}

impl Builder {
    fn depth(&self) -> u8 {
        u8::try_from(self.lists.len()).unwrap_or(u8::MAX)
    }

    fn flush(&mut self) {
        if let Some(block) = self.current.take()
            && (!block.spans.is_empty() || !matches!(block.kind, Kind::Paragraph))
        {
            self.blocks.push(block);
        }
    }

    fn start(&mut self, kind: Kind) {
        self.flush();
        let (depth, quote, line) = (self.depth(), self.quote, self.line);
        self.current = Some(Block { kind, spans: Vec::new(), depth, quote, line });
    }

    /// Text outside any block starts one: in a list, the item's.
    fn ensure_block(&mut self) {
        if self.current.is_some() {
            return;
        }
        let kind = if self.lists.is_empty() {
            Kind::Paragraph
        } else {
            Kind::Item(self.pending.take().unwrap_or(Marker::None))
        };
        self.start(kind);
    }

    fn text(&mut self, text: &str) {
        if let Some(code) = &mut self.code {
            code.push_str(text);
            return;
        }
        let span = Span { text: text.to_owned(), style: self.style, link: self.link };
        if let Some(rows) = &mut self.table {
            if let Some(cell) = rows.last_mut().and_then(|row| row.last_mut()) {
                push_span(cell, span);
            }
            return;
        }
        self.ensure_block();
        if let Some(block) = &mut self.current {
            push_span(&mut block.spans, span);
        }
    }

    fn update_style(&mut self) {
        self.style.bold = self.bold > 0;
        self.style.italic = self.italic > 0;
        self.style.muted = self.in_image;
    }

    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.open(tag),
            Event::End(tag) => self.close(tag),
            Event::Text(text) => self.text(&text),
            Event::Code(text) => {
                self.style.code = true;
                self.text(&text);
                self.style.code = false;
            }
            Event::SoftBreak => self.text(" "),
            Event::HardBreak => self.text("\n"),
            Event::Rule => {
                self.start(Kind::Rule);
                self.flush();
            }
            Event::TaskListMarker(done) => match &mut self.current {
                Some(Block { kind: Kind::Item(marker), .. }) => *marker = Marker::Task(done),
                _ => self.pending = Some(Marker::Task(done)),
            },
            _ => {}
        }
    }

    fn open(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph => {
                if self.table.is_none() {
                    let kind = match self.pending.take() {
                        Some(marker) => Kind::Item(marker),
                        None if !self.lists.is_empty() => Kind::Item(Marker::None),
                        None => Kind::Paragraph,
                    };
                    self.start(kind);
                }
            }
            Tag::Heading { level, .. } => self.start(Kind::Heading(heading_level(level))),
            Tag::BlockQuote(_) => {
                self.flush();
                self.quote += 1;
            }
            // Indented and fenced blocks show the same.
            Tag::CodeBlock(_) => {
                self.flush();
                self.code = Some(String::new());
                self.opened = self.line;
            }
            Tag::List(start) => {
                self.flush();
                self.lists.push(start);
            }
            Tag::Item => {
                self.flush();
                let marker = match self.lists.last_mut() {
                    Some(Some(next)) => {
                        let number = *next;
                        *next += 1;
                        Marker::Number(number)
                    }
                    _ => Marker::Bullet,
                };
                self.pending = Some(marker);
            }
            Tag::Table(_) => {
                self.flush();
                self.table = Some(Vec::new());
                self.opened = self.line;
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(rows) = &mut self.table {
                    rows.push(Vec::new());
                }
            }
            Tag::TableCell => {
                if let Some(row) = self.table.as_mut().and_then(|rows| rows.last_mut()) {
                    row.push(Vec::new());
                }
            }
            Tag::Emphasis => {
                self.italic += 1;
                self.update_style();
            }
            Tag::Strong => {
                self.bold += 1;
                self.update_style();
            }
            Tag::Strikethrough => self.style.strike = true,
            Tag::Link { dest_url, .. } => {
                self.links.push(dest_url.into_string());
                self.link = Some(self.links.len() - 1);
            }
            Tag::Image { .. } => {
                self.in_image = true;
                self.update_style();
                self.text("[");
            }
            _ => {}
        }
    }

    fn close(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item => self.flush(),
            TagEnd::BlockQuote(_) => {
                self.flush();
                self.quote = self.quote.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                let code = self.code.take().unwrap_or_default();
                let lines = code.strip_suffix('\n').unwrap_or(&code).lines().map(str::to_owned);
                self.start(Kind::Code(lines.collect()));
                self.flush();
            }
            TagEnd::List(_) => {
                self.flush();
                self.lists.pop();
                self.pending = None;
            }
            TagEnd::Table => {
                let rows = self.table.take().unwrap_or_default();
                self.start(Kind::Table(rows));
                self.flush();
            }
            TagEnd::Emphasis => {
                self.italic = self.italic.saturating_sub(1);
                self.update_style();
            }
            TagEnd::Strong => {
                self.bold = self.bold.saturating_sub(1);
                self.update_style();
            }
            TagEnd::Strikethrough => self.style.strike = false,
            TagEnd::Link => self.link = None,
            TagEnd::Image => {
                self.text("]");
                self.in_image = false;
                self.update_style();
            }
            _ => {}
        }
    }
}

/// Adds `span`, joined to the last one when they look the same.
fn push_span(spans: &mut Vec<Span>, span: Span) {
    match spans.last_mut() {
        Some(last) if last.style == span.style && last.link == span.link => {
            last.text.push_str(&span.text);
        }
        _ => spans.push(span),
    }
}

fn heading_level(level: HeadingLevel) -> u8 {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

// --- Drawing ---------------------------------------------------------------

/// What the last drawing found out: how tall everything is, where the
/// links and headings ended up.
#[derive(Debug, Clone, Default)]
pub struct Painted {
    /// Height of the whole document.
    pub height: f32,
    /// Height of the visible part.
    pub view: f32,
    /// Each link's box on screen and its index in [`Markdown::links`].
    pub links: Vec<(Rect, usize)>,
    /// Each heading's anchor and its top, from the document's top.
    pub anchors: Vec<(String, f32)>,
}

/// Where the blocks of a document ended up, so that the next frame skips those
/// out of view: laying out thousands of lines takes longer than a frame.
///
/// It belongs to one [`Markdown`]: another text needs a new one, or
/// [`Cache::follow`] when it is the same with some changes. It starts over by
/// itself when the width or the scale change, but not the fonts.
#[derive(Debug, Clone, Default)]
pub struct Cache {
    /// What the heights depend on: width, scale and where the blocks start.
    key: [f32; 3],
    /// How many blocks the document has.
    count: usize,
    /// The top of each block and the top of the next one, for those laid out:
    /// all of them after a frame.
    blocks: Vec<(f32, f32)>,
    anchors: Vec<(String, f32)>,
    /// The height of each block that was in the text before it changed.
    heights: Vec<Option<f32>>,
}

impl Cache {
    /// Forgets what was laid out in another way, or of another text.
    fn check(&mut self, key: [f32; 3], count: usize) {
        if self.key[..2] != key[..2] || self.count != count {
            *self = Self { key, count, ..Self::default() };
        } else if self.key != key {
            // Only further up or down, as when a title comes above.
            self.heights = self.heights();
            self.blocks.clear();
            self.anchors.clear();
            self.key = key;
        }
    }

    /// Of each block, also when it was not drawn since the text changed.
    fn heights(&self) -> Vec<Option<f32>> {
        if self.blocks.len() < self.count {
            return self.heights.clone();
        }
        // Whole pixels, but for what is lost in adding up so many.
        self.blocks.iter().map(|(top, next)| Some((next - top).round())).collect()
    }

    /// The top of block `index`, from the document's top, once it was drawn.
    /// After the last one, where that one ends.
    pub fn top(&self, index: usize) -> Option<f32> {
        match index.checked_sub(1) {
            Some(before) if index == self.blocks.len() => Some(self.blocks[before].1),
            _ => self.blocks.get(index).map(|(top, _)| *top),
        }
    }

    /// `old`, which it belongs to, is now `new`: keeps the heights of the
    /// blocks that are in both.
    pub fn follow(&mut self, old: &Markdown, new: &Markdown) {
        let known = std::mem::take(self);
        let (old, new) = (&old.blocks, &new.blocks);
        if known.count != old.len() {
            return;
        }
        let heights = known.heights().into_iter().enumerate();
        let heights: HashMap<u64, f32> =
            heights.filter_map(|(i, height)| Some((print(old, i), height?))).collect();
        self.heights = (0..new.len()).map(|i| heights.get(&print(new, i)).copied()).collect();
        (self.key, self.count) = (known.key, new.len());
    }

    /// The top of the block after `index`, not laid out since the text
    /// changed, if it starts at `y` and is known to be out of view.
    fn pass(&self, index: usize, y: f32, top: f32, bottom: f32) -> Option<f32> {
        let next = y + (*self.heights.get(index)?)?;
        (next < top || y > bottom).then_some(next)
    }

    /// The top of the block after `index`, if that one is known to be out of
    /// view: from `top` to `bottom`.
    fn skip(&self, index: usize, top: f32, bottom: f32) -> Option<f32> {
        let &(start, next) = self.blocks.get(index)?;
        (next < top || start > bottom).then_some(next)
    }
}

/// One word (with the spaces after it) ready to place.
struct Token<'a> {
    text: &'a str,
    span: &'a Span,
    style: TextStyle,
    /// Width with and without the trailing spaces.
    width: f32,
    word_width: f32,
    /// The span ends with it: its background stops at the word.
    span_end: bool,
}

/// Draws `md` in `area` scrolled down by `scroll` pixels, under `title`
/// (the file's folder and name) when given.
pub fn paint(
    p: &mut Painter<'_>,
    theme: &Theme,
    md: &Markdown,
    area: Rect,
    scroll: f32,
    scale: f32,
    title: Option<(&str, &str)>,
) -> Painted {
    paint_cached(p, theme, md, area, scroll, scale, title, &mut Cache::default())
}

/// Like [`paint`], in much less time for a long document from the second
/// frame on.
#[allow(clippy::too_many_arguments)]
pub fn paint_cached(
    p: &mut Painter<'_>,
    theme: &Theme,
    md: &Markdown,
    area: Rect,
    scroll: f32,
    scale: f32,
    title: Option<(&str, &str)>,
    cache: &mut Cache,
) -> Painted {
    let s = |v: f32| (v * scale).round();
    let room = (area.w - 2.0 * s(PAD)).min(s(MAX_WIDTH)).max(s(40.0));
    let left = area.x + s(PAD);
    let mut painted = Painted { view: area.h, ..Painted::default() };
    let mut y = s(PAD) * 0.6;
    let mut ctx = Ctx { theme, area, scroll, scale, links: Vec::new() };

    // Like Warp: where the file is, small, then its name, above the text.
    if let Some((folder, name)) = title {
        let small = TextStyle { font: FontKind::Ui, size: s(12.0), color: theme.muted };
        ctx.text_clipped(p, left, y, folder, small, room);
        y += (small.size * LINE_SPACING).round();
        let big = TextStyle { font: FontKind::ReadingBold, size: s(17.0), color: theme.muted };
        ctx.text_clipped(p, left, y, name, big, room);
        y += (big.size * LINE_SPACING).round() + s(BLOCK_GAP);
    }

    cache.check([room, scale, y], md.blocks.len());
    // Backgrounds and marks reach a little past their block.
    let (view_top, view_bottom) = (scroll - s(BLOCK_GAP), scroll + area.h + s(BLOCK_GAP));

    for (i, block) in md.blocks.iter().enumerate() {
        if let Some(next) = cache.skip(i, view_top, view_bottom) {
            y = next;
            continue;
        }
        let known = i < cache.blocks.len();
        let space_above = if i > 0 { s(8.0) } else { 0.0 };
        if !known && matches!(block.kind, Kind::Heading(_)) {
            cache.anchors.push((slug(&Markdown::block_text(block)), y + space_above));
        }
        if !known && let Some(next) = cache.pass(i, y, view_top, view_bottom) {
            cache.blocks.push((y, next));
            y = next;
            continue;
        }
        let start = y;
        let quote_x = f32::from(block.quote) * s(QUOTE_INDENT);
        let list_x = f32::from(block.depth.saturating_sub(1)) * s(LIST_INDENT)
            + if block.depth > 0 { s(LIST_INDENT) } else { 0.0 };
        let x = left + quote_x + list_x;
        let width = (room - quote_x - list_x).max(s(40.0));
        let top = y;
        let gap_after = s(BLOCK_GAP);
        let base = TextStyle {
            font: FontKind::Reading,
            size: s(TEXT_SIZE),
            color: if block.quote > 0 { theme.muted } else { theme.foreground },
        };

        match &block.kind {
            Kind::Heading(level) => {
                let size = s(HEADING_SIZES[usize::from(level.saturating_sub(1)).min(5)]);
                y += space_above;
                let style = TextStyle { font: FontKind::ReadingBold, size, ..base };
                y = ctx.flow(p, &block.spans, style, x, y, width);
                if *level <= 2 {
                    y += s(6.0);
                    ctx.rect(p, left, y, room, 1.0, theme.border, 1.0);
                    y += s(4.0);
                }
            }
            Kind::Paragraph => y = ctx.flow(p, &block.spans, base, x, y, width),
            Kind::Item(marker) => {
                let line_h = (base.size * LINE_SPACING).round();
                let mark_y = y + ((line_h - p.line_height(base)) / 2.0).round();
                let mark_right = x - s(8.0);
                match marker {
                    Marker::None => {}
                    Marker::Bullet => {
                        let dot = if block.depth % 2 == 1 { "•" } else { "◦" };
                        let w = p.measure(dot, base);
                        ctx.text(
                            p,
                            mark_right - w,
                            mark_y,
                            dot,
                            TextStyle { color: theme.muted, ..base },
                        );
                    }
                    Marker::Number(n) => {
                        let label = format!("{n}.");
                        let w = p.measure(&label, base);
                        ctx.text(
                            p,
                            mark_right - w,
                            mark_y,
                            &label,
                            TextStyle { color: theme.muted, ..base },
                        );
                    }
                    Marker::Task(done) => {
                        let size = s(13.0);
                        let bx = mark_right - size;
                        let by = y + ((line_h - size) / 2.0).round();
                        if *done {
                            ctx.rounded(
                                p,
                                Rect::new(bx, by, size, size),
                                s(3.0),
                                theme.accent,
                                1.0,
                            );
                            let check = TextStyle {
                                font: FontKind::UiBold,
                                size: s(11.0),
                                color: theme.background,
                            };
                            let w = p.measure("✓", check);
                            let cy = by + ((size - p.line_height(check)) / 2.0).round();
                            ctx.text(p, bx + ((size - w) / 2.0).round(), cy, "✓", check);
                        } else {
                            ctx.rounded(p, Rect::new(bx, by, size, size), s(3.0), theme.muted, 1.0);
                            let inner = Rect::new(bx + 1.5, by + 1.5, size - 3.0, size - 3.0);
                            ctx.rounded(p, inner, s(2.0), theme.background, 1.0);
                        }
                    }
                }
                y = ctx.flow(p, &block.spans, base, x, y, width);
                // Items of one list sit close together.
                let next_is_item = md.blocks.get(i + 1).is_some_and(|b| b.depth > 0);
                if next_is_item {
                    y -= gap_after - s(4.0);
                }
            }
            Kind::Code(lines) => {
                let mono =
                    TextStyle { font: FontKind::Mono, size: s(CODE_SIZE), color: theme.foreground };
                let line_h = (mono.size * 1.5).round();
                let h = lines.len().max(1) as f32 * line_h + 2.0 * s(CODE_PAD);
                ctx.rounded(p, Rect::new(x, y, width, h), s(6.0), theme.surface, 0.8);
                let mut ly = y + s(CODE_PAD);
                for line in lines {
                    let dy = ((line_h - p.line_height(mono)) / 2.0).round();
                    let text = line.replace('\t', "    ");
                    ctx.text_clipped(
                        p,
                        x + s(CODE_PAD),
                        ly + dy,
                        &text,
                        mono,
                        width - 2.0 * s(CODE_PAD),
                    );
                    ly += line_h;
                }
                y += h;
            }
            Kind::Rule => {
                y += s(4.0);
                ctx.rect(p, x, y, width, s(2.0).max(1.0), theme.border, 1.0);
                y += s(6.0);
            }
            Kind::Table(rows) => y = ctx.table(p, rows, base, x, y, width),
        }

        // Quotes: a bar at the left of their blocks.
        if block.quote > 0 {
            for q in 0..block.quote {
                let bar_x = left + f32::from(q) * s(QUOTE_INDENT);
                ctx.rect(
                    p,
                    bar_x,
                    top,
                    s(3.0),
                    y - top,
                    theme.border.mix(theme.foreground, 0.15),
                    1.0,
                );
            }
        }
        y += gap_after;
        if !known {
            cache.blocks.push((start, y));
        }
    }
    cache.heights = Vec::new();
    painted.anchors.clone_from(&cache.anchors);
    painted.height = y + s(PAD);
    painted.links = ctx.links;
    painted
}

/// Drawing state: where the view is, for skipping and clipping.
struct Ctx<'t> {
    theme: &'t Theme,
    area: Rect,
    scroll: f32,
    scale: f32,
    links: Vec<(Rect, usize)>,
}

impl Ctx<'_> {
    fn s(&self, v: f32) -> f32 {
        (v * self.scale).round()
    }

    /// Screen y of document y `y`.
    fn screen_y(&self, y: f32) -> f32 {
        self.area.y + y - self.scroll
    }

    /// Whether a line from document `y`, `h` tall, is fully in view (text
    /// cannot be clipped, so partly visible lines are left out).
    fn line_visible(&self, y: f32, h: f32) -> bool {
        let top = self.screen_y(y);
        top >= self.area.y && top + h <= self.area.y + self.area.h
    }

    fn text(&self, p: &mut Painter<'_>, x: f32, y: f32, text: &str, style: TextStyle) {
        self.text_clipped(p, x, y, text, style, f32::INFINITY);
    }

    fn text_clipped(
        &self,
        p: &mut Painter<'_>,
        x: f32,
        y: f32,
        text: &str,
        style: TextStyle,
        w: f32,
    ) {
        let h = p.line_height(style);
        if self.line_visible(y, h) {
            p.text_clipped(x, self.screen_y(y), text, style, w);
        }
    }

    /// A box at document coordinates, cut to the view.
    fn rounded(&self, p: &mut Painter<'_>, rect: Rect, radius: f32, color: Rgb, alpha: f32) {
        let top = self.screen_y(rect.y);
        let y0 = top.max(self.area.y);
        let y1 = (top + rect.h).min(self.area.y + self.area.h);
        if y1 > y0 {
            let h = y1 - y0;
            p.rounded_rect(Rect::new(rect.x, y0, rect.w, h), radius.min(h / 2.0), color, alpha);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn rect(&self, p: &mut Painter<'_>, x: f32, y: f32, w: f32, h: f32, color: Rgb, alpha: f32) {
        self.rounded(p, Rect::new(x, y, w, h), 0.0, color, alpha);
    }

    /// Lays `spans` out from `(x, y)` wrapping at `width`; returns the y
    /// below them.
    fn flow(
        &mut self,
        p: &mut Painter<'_>,
        spans: &[Span],
        base: TextStyle,
        x: f32,
        y: f32,
        width: f32,
    ) -> f32 {
        let tokens = tokenize(p, spans, base, self.theme);
        // Lines of (x offset, token).
        let mut lines: Vec<Vec<(f32, &Token<'_>)>> = vec![Vec::new()];
        let mut pen = 0.0;
        for token in &tokens {
            if token.text == "\n" {
                lines.push(Vec::new());
                pen = 0.0;
                continue;
            }
            if pen > 0.0 && pen + token.word_width > width {
                lines.push(Vec::new());
                pen = 0.0;
            }
            // No spaces at the start of a wrapped line.
            if pen == 0.0 && token.text.trim().is_empty() {
                continue;
            }
            lines.last_mut().expect("a line").push((pen, token));
            pen += token.width;
        }

        let base_h = (base.size * LINE_SPACING).round();
        let mut ly = y;
        for line in &lines {
            let line_h = line
                .iter()
                .map(|(_, t)| (t.style.size * LINE_SPACING).round())
                .fold(base_h, f32::max);
            for &(offset, token) in line {
                let sx = x + offset;
                let text_h = p.line_height(token.style);
                let ty = ly + ((line_h - text_h) / 2.0).round();
                let shown_w = if token.span_end { token.word_width } else { token.width };
                if token.span.style.code {
                    let pad = self.s(3.0);
                    let bg = Rect::new(
                        sx - pad,
                        ty - self.s(1.0),
                        shown_w + 2.0 * pad,
                        text_h + self.s(2.0),
                    );
                    self.rounded(p, bg, self.s(3.0), self.theme.surface, 1.0);
                }
                self.text(p, sx, ty, token.text, token.style);
                if token.span.link.is_some() {
                    let under = ty + text_h - self.s(2.0);
                    self.rect(p, sx, under, token.word_width, 1.0, token.style.color, 0.6);
                }
                if token.span.style.strike {
                    let mid = ty + (text_h / 2.0).round();
                    self.rect(p, sx, mid, token.word_width, 1.0, token.style.color, 1.0);
                }
                if let Some(link) = token.span.link
                    && self.line_visible(ly, line_h)
                {
                    let hit = Rect::new(sx, self.screen_y(ly), shown_w, line_h);
                    self.links.push((hit, link));
                }
            }
            ly += line_h;
        }
        ly
    }

    /// A table: columns as wide as their widest cell, narrowed together
    /// when they do not fit.
    fn table(
        &mut self,
        p: &mut Painter<'_>,
        rows: &[Vec<Vec<Span>>],
        base: TextStyle,
        x: f32,
        y: f32,
        width: f32,
    ) -> f32 {
        let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
        if cols == 0 {
            return y;
        }
        let pad = self.s(CELL_PAD);
        let header = TextStyle { font: FontKind::ReadingBold, ..base };
        let mut col_w = vec![0.0_f32; cols];
        for (r, row) in rows.iter().enumerate() {
            let style = if r == 0 { header } else { base };
            for (c, cell) in row.iter().enumerate() {
                let w: f32 =
                    cell.iter().map(|s| p.measure(&s.text, span_style(s, style, self.theme))).sum();
                col_w[c] = col_w[c].max(w + 2.0 * pad);
            }
        }
        let total: f32 = col_w.iter().sum();
        if total > width {
            for w in &mut col_w {
                *w = (*w * width / total).floor();
            }
        }
        let table_w: f32 = col_w.iter().sum();
        let row_h = (base.size * LINE_SPACING).round() + self.s(10.0);
        let line = self.theme.border;

        for (r, row) in rows.iter().enumerate() {
            let ry = y + r as f32 * row_h;
            let style = if r == 0 { header } else { base };
            if r == 0 {
                self.rect(p, x, ry, table_w, row_h, self.theme.surface, 0.6);
            }
            let mut cx = x;
            for (c, w) in col_w.iter().enumerate() {
                if let Some(cell) = row.get(c) {
                    let mut tx = cx + pad;
                    let right = cx + w - pad;
                    for span in cell {
                        let st = span_style(span, style, self.theme);
                        let ty = ry + ((row_h - p.line_height(st)) / 2.0).round();
                        let room = (right - tx).max(0.0);
                        if room <= 0.0 {
                            break;
                        }
                        let drawn = p.measure(&span.text, st).min(room);
                        self.text_clipped(p, tx, ty, &span.text, st, room);
                        tx += drawn;
                    }
                }
                cx += w;
            }
            self.rect(p, x, ry + row_h - 1.0, table_w, 1.0, line, 1.0);
        }
        let h = rows.len() as f32 * row_h;
        // The frame and the lines between columns.
        self.rect(p, x, y, table_w, 1.0, line, 1.0);
        let mut cx = x;
        self.rect(p, cx, y, 1.0, h, line, 1.0);
        for w in &col_w {
            cx += w;
            self.rect(p, cx - 1.0, y, 1.0, h, line, 1.0);
        }
        y + h
    }
}

/// How a span looks on top of the block's `base` style.
fn span_style(span: &Span, base: TextStyle, theme: &Theme) -> TextStyle {
    let style = span.style;
    let bold = style.bold || base.font == FontKind::ReadingBold;
    let font = match (bold, style.italic) {
        _ if style.code => FontKind::Mono,
        (true, true) => FontKind::ReadingBoldItalic,
        (true, false) => FontKind::ReadingBold,
        (false, true) => FontKind::ReadingItalic,
        (false, false) => base.font,
    };
    let size = if style.code { (base.size * 0.88).round() } else { base.size };
    let color = if span.link.is_some() {
        theme.accent
    } else if style.muted {
        theme.muted
    } else {
        base.color
    };
    TextStyle { font, size, color }
}

/// Splits spans into words, each with the spaces after it; a line break
/// is a token of its own.
fn tokenize<'a>(
    p: &mut Painter<'_>,
    spans: &'a [Span],
    base: TextStyle,
    theme: &Theme,
) -> Vec<Token<'a>> {
    let mut tokens = Vec::new();
    for span in spans {
        let style = span_style(span, base, theme);
        let first = tokens.len();
        for (i, part) in span.text.split('\n').enumerate() {
            if i > 0 {
                tokens.push(Token {
                    text: "\n",
                    span,
                    style,
                    width: 0.0,
                    word_width: 0.0,
                    span_end: false,
                });
            }
            let mut rest = part;
            while !rest.is_empty() {
                let word_end = rest.find(char::is_whitespace).unwrap_or(rest.len());
                let after = rest[word_end..]
                    .find(|c: char| !c.is_whitespace())
                    .map_or(rest.len(), |n| word_end + n);
                let text = &rest[..after];
                let word_width = p.measure(&rest[..word_end], style);
                let width = p.measure(text, style);
                tokens.push(Token { text, span, style, width, word_width, span_end: false });
                rest = &rest[after..];
            }
        }
        if let Some(last) = tokens.get_mut(first..).and_then(<[Token<'_>]>::last_mut) {
            last.span_end = true;
        }
    }
    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(md: &Markdown) -> Vec<Kind> {
        md.blocks.iter().map(|b| b.kind.clone()).collect()
    }

    #[test]
    fn headings_paragraphs_and_inline_styles() {
        let md = parse("# Title\n\nSome **bold** and *it* and `code`.\n");
        assert_eq!(kinds(&md), vec![Kind::Heading(1), Kind::Paragraph]);
        let spans = &md.blocks[1].spans;
        let texts: Vec<&str> = spans.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(texts, ["Some ", "bold", " and ", "it", " and ", "code", "."]);
        assert!(spans[1].style.bold && spans[3].style.italic && spans[5].style.code);
    }

    #[test]
    fn lists_numbers_tasks_and_nesting() {
        let md = parse("- a\n  - b\n- [x] done\n\n3. three\n4. four\n");
        let items: Vec<(Kind, u8)> = md.blocks.iter().map(|b| (b.kind.clone(), b.depth)).collect();
        assert_eq!(
            items,
            vec![
                (Kind::Item(Marker::Bullet), 1),
                (Kind::Item(Marker::Bullet), 2),
                (Kind::Item(Marker::Task(true)), 1),
                (Kind::Item(Marker::Number(3)), 1),
                (Kind::Item(Marker::Number(4)), 1),
            ]
        );
        assert_eq!(md.blocks[2].spans[0].text, "done");
    }

    #[test]
    fn code_quotes_rules_tables_and_links() {
        let text = "```rust\nfn main() {}\n```\n\n> quoted\n\n---\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nSee [docs](docs/A.md).\n";
        let md = parse(text);
        assert_eq!(md.blocks[0].kind, Kind::Code(vec!["fn main() {}".into()]));
        assert_eq!((md.blocks[1].kind.clone(), md.blocks[1].quote), (Kind::Paragraph, 1));
        assert_eq!(md.blocks[2].kind, Kind::Rule);
        let Kind::Table(rows) = &md.blocks[3].kind else { panic!("table") };
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1][1][0].text, "2");
        assert_eq!(md.links, ["docs/A.md"]);
        assert_eq!(md.blocks[4].spans[1].link, Some(0));
    }

    #[test]
    fn images_show_their_description_and_html_is_left_out() {
        let md = parse("<p align=\"center\">x</p>\n\n![the logo](logo.png)\n");
        let last = md.blocks.last().expect("a block");
        assert_eq!(Markdown::block_text(last), "[the logo]");
        assert!(last.spans.iter().all(|s| s.style.muted));
    }

    #[test]
    fn only_what_is_out_of_view_is_skipped() {
        let key = [600.0, 1.0, 20.0];
        let mut cache = Cache { key, count: 5, ..Cache::default() };
        assert_eq!(cache.skip(0, 100.0, 200.0), None, "nothing is known yet");
        cache.blocks =
            vec![(20.0, 60.0), (60.0, 110.0), (110.0, 190.0), (190.0, 260.0), (260.0, 300.0)];
        let skipped: Vec<_> = (0..5).map(|i| cache.skip(i, 100.0, 200.0)).collect();
        assert_eq!(skipped, [Some(60.0), None, None, None, Some(300.0)]);
        cache.check(key, 5);
        assert_eq!(cache.blocks.len(), 5, "the same: kept");
        assert_eq!(
            [0, 4, 5, 6].map(|i| cache.top(i)),
            [Some(20.0), Some(260.0), Some(300.0), None]
        );
        cache.check([600.0, 1.0, 70.0], 5);
        assert!(cache.blocks.is_empty(), "further down");
        assert_eq!(cache.heights, [40.0, 50.0, 80.0, 70.0, 40.0].map(Some), "but as tall");
        cache.check([500.0, 1.0, 20.0], 5);
        assert!(cache.heights.is_empty());
        assert!(cache.blocks.is_empty(), "narrower");
    }

    #[test]
    fn each_block_knows_its_line() {
        let text = "\n# T\n\nuno\ndos\n\n```\na\nb\n```\n- x\n  - y\n\n    z\n\n> q\n>\n> r\n\n\
                    | a |\n|---|\n| 1 |\n\n---\n<p>\nno\n</p>\n\n1. fin\r\n2. ya";
        let lines: Vec<usize> = parse(text).blocks.iter().map(|b| b.line).collect();
        assert_eq!(lines, [1, 3, 6, 10, 11, 13, 15, 17, 19, 23, 28, 29]);
        let shown = parse("```\nx\n```\nz\n\n    c\n").blocks;
        assert_eq!(shown.iter().map(|b| b.line).collect::<Vec<_>>(), [0, 3, 5]);
    }

    /// A cache as if each block were as tall as its text is long.
    fn laid_out(md: &Markdown) -> Cache {
        let mut cache = Cache { count: md.blocks.len(), ..Cache::default() };
        let mut y = 16.8;
        for block in &md.blocks {
            let text = Markdown::block_text(block);
            if matches!(block.kind, Kind::Heading(_)) {
                cache.anchors.push((slug(&text), y));
            }
            cache.blocks.push((y, y + text.len() as f32));
            y += text.len() as f32;
        }
        cache
    }

    #[test]
    fn only_what_changed_is_laid_out_again() {
        let text = "# uno\n\ndos\n\n- tres\n- [cuatro](a)\n\n# cinco\n\n| a |\n|---|\n";
        let old = parse(text);
        let kept = |text: &str| {
            let new = parse(text);
            let mut cache = laid_out(&old);
            cache.follow(&old, &new);
            assert_eq!((cache.count, cache.blocks.len()), (new.blocks.len(), 0));
            cache.heights.iter().map(|height| height.map(|h| h as u8)).collect::<Vec<_>>()
        };
        let all = [Some(3), Some(3), Some(4), Some(6), Some(5), Some(0)];
        assert_eq!(kept(text), all);
        let both = kept(&text.replace("dos", "dos y algo").replace("cinco", "seis"));
        assert_eq!(both, [Some(3), None, Some(4), Some(6), None, Some(0)], "in several places");
        // Twice without a frame in between.
        let (once, twice) = (parse(&text.replace("dos", "2")), parse(&text.replace("uno", "1")));
        let mut cache = laid_out(&old);
        cache.follow(&old, &once);
        cache.follow(&once, &twice);
        let still: Vec<bool> = cache.heights.iter().map(Option::is_some).collect();
        assert_eq!(still, [false, false, true, true, true, true]);
        let link = kept(&text.replace("dos", "[dos](b)"));
        assert_eq!(link, [Some(3), None, Some(4), Some(6), Some(5), Some(0)], "links renumbered");
        let above = kept(&format!("dos\n\n{text}"));
        assert_eq!(above[..3], [Some(3), None, Some(3)], "the heading is not the first one now");
        let shorter = kept("- tres\n");
        assert_eq!(shorter, [None], "the list goes on no more");
        assert_eq!(kept(""), []);
        let mut never_drawn = Cache::default();
        never_drawn.follow(&old, &old);
        assert!(never_drawn.heights.is_empty());
    }

    #[test]
    fn known_heights_are_enough_out_of_view() {
        let heights = vec![Some(3.0), None, Some(4.0), Some(6.0)];
        let cache = Cache { count: 4, heights, ..Cache::default() };
        assert_eq!(cache.pass(1, 20.0, 100.0, 200.0), None, "it changed");
        assert_eq!(cache.pass(2, 20.0, 100.0, 200.0), Some(24.0));
        assert_eq!(cache.pass(2, 98.0, 100.0, 200.0), None, "in view");
        assert_eq!(cache.pass(3, 201.0, 100.0, 200.0), Some(207.0));
        assert_eq!(cache.pass(4, 201.0, 100.0, 200.0), None);
    }

    #[test]
    fn bold_and_italic_go_together() {
        let md = parse("**a *b*** *c* d `e`\n");
        let theme = Theme::default();
        let base = |font| TextStyle { font, size: 14.0, color: theme.foreground };
        let fonts = |font| -> Vec<FontKind> {
            let spans = md.blocks[0].spans.iter().filter(|span| span.text != " ");
            spans.map(|span| span_style(span, base(font), &theme).font).collect()
        };
        use FontKind::{Mono, Reading, ReadingBold, ReadingBoldItalic, ReadingItalic};
        assert_eq!(fonts(Reading), [ReadingBold, ReadingBoldItalic, ReadingItalic, Reading, Mono]);
        assert_eq!(
            fonts(ReadingBold),
            [ReadingBold, ReadingBoldItalic, ReadingBoldItalic, ReadingBold, Mono],
            "in a heading"
        );
    }

    #[test]
    fn heading_anchors_like_github() {
        assert_eq!(slug("Hello, World!"), "hello-world");
        assert_eq!(slug("Atajos de teclado"), "atajos-de-teclado");
        assert_eq!(slug("F1 — Núcleo"), "f1--núcleo");
    }
}

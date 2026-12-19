//! Text and tables that run over pages: the part of ReportLab's `platypus` the documents use,
//! with the same line breaks, spacing and page breaks.
//!
//! Build a list of `Flow` and give it to `print`. Sizes are in points. Layout is worked out in
//! `f64`, as in Python, so a line that just fits there just fits here.

use std::collections::VecDeque;

use super::{Canvas, Colour, Font, Image, string_width};

/// Slack for rounding, ReportLab's `_FUZZ`.
const FUZZ: f64 = 1e-6;
/// How much of a blank may be squeezed out to fit one more word.
const SHRINK: f64 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Centre,
    Right,
}

impl Align {
    /// The part of the free space that goes to the left.
    fn share(self) -> f64 {
        match self {
            Self::Left => 0.0,
            Self::Centre => 0.5,
            Self::Right => 1.0,
        }
    }
}

/// Python's `ParagraphStyle`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Style {
    pub font: Font,
    pub size: f64,
    /// From one baseline to the next.
    pub leading: f64,
    pub colour: Colour,
    pub align: Align,
    pub space_before: f64,
    pub space_after: f64,
    /// Never the last thing on a page, for headings.
    pub keep_with_next: bool,
}

impl Style {
    pub fn new(font: Font, size: f64, leading: f64) -> Self {
        Self {
            font,
            size,
            leading,
            colour: Colour::BLACK,
            align: Align::Left,
            space_before: 0.0,
            space_after: 0.0,
            keep_with_next: false,
        }
    }
}

/// A run of text inside a paragraph. The text is literal; a newline starts a new line.
#[derive(Debug, Clone, PartialEq)]
pub struct Span {
    pub text: String,
    pub size: f64,
    pub colour: Colour,
}

/// Something that takes a place on the page, one below the other.
#[derive(Clone)]
pub enum Flow {
    Paragraph(Paragraph),
    Table(Table),
    Space(f64),
    Picture {
        image: Image,
        width: f64,
        height: f64,
    },
}

impl Flow {
    pub fn text(text: &str, style: Style) -> Self {
        Self::spans([(text, style.colour)], style)
    }

    /// One paragraph in several colours.
    pub fn spans<'a>(spans: impl IntoIterator<Item = (&'a str, Colour)>, style: Style) -> Self {
        let span = |(text, colour): (&str, Colour)| Span {
            text: text.to_owned(),
            size: style.size,
            colour,
        };
        Self::Paragraph(Paragraph::new(spans.into_iter().map(span), style))
    }

    fn style(&self) -> Option<&Style> {
        match self {
            Self::Paragraph(paragraph) => Some(&paragraph.style),
            _ => None,
        }
    }

    fn space_before(&self) -> f64 {
        self.style().map_or(0.0, |style| style.space_before)
    }

    fn space_after(&self) -> f64 {
        match self {
            Self::Table(table) => table.space_after,
            _ => self.style().map_or(0.0, |style| style.space_after),
        }
    }

    fn keeps_with_next(&self) -> bool {
        self.style().is_some_and(|style| style.keep_with_next)
    }

    /// Width and height when `available` is the width of the place it goes to.
    fn measure(&self, available: f64) -> (f64, f64) {
        match self {
            Self::Paragraph(paragraph) => (available, paragraph.height(available)),
            Self::Table(table) => (table.widths.iter().sum(), table.heights().iter().sum()),
            Self::Space(height) => (1.0, *height),
            Self::Picture { width, height, .. } => (*width, *height),
        }
    }

    /// Draws it with its top left corner at `x`, `top`.
    fn draw(&self, canvas: &mut Canvas, x: f64, top: f64, available: f64) {
        match self {
            Self::Paragraph(paragraph) => paragraph.draw(canvas, x, top, available),
            Self::Table(table) => table.draw(canvas, x, top),
            Self::Space(_) => {}
            Self::Picture {
                image,
                width,
                height,
            } => canvas.draw_image(
                image,
                (x as f32, (top - height) as f32),
                (*width as f32, *height as f32),
            ),
        }
    }

    /// Cuts it so that the first part is no higher than `height`.
    fn split(self, available: f64, height: f64) -> Split {
        match self {
            Self::Paragraph(paragraph) => paragraph.split(available, height),
            Self::Table(table) => table.split(height),
            other => Split::Uncut(other),
        }
    }
}

enum Split {
    Cut(Flow, Flow),
    /// It cannot be cut there.
    Uncut(Flow),
}

// Paragraphs.

#[derive(Debug, Clone, PartialEq)]
enum Word {
    /// The pieces touch: a word that goes on in another colour.
    Text(Vec<Span>),
    NewLine,
    /// Where a paragraph was wrapped before a page break cut it.
    Wrap,
}

impl Word {
    fn as_text(&self) -> Option<&[Span]> {
        match self {
            Self::Text(spans) => Some(spans),
            Self::NewLine | Self::Wrap => None,
        }
    }
}

#[derive(Clone)]
pub struct Paragraph {
    style: Style,
    words: Vec<Word>,
}

struct Line {
    words: Vec<Vec<Span>>,
    /// What the words leave free. Negative when blanks are squeezed.
    free: f64,
    size: f64,
    /// A newline ended it, not the width.
    is_ended: bool,
}

fn width(text: &str, font: Font, size: f64) -> f64 {
    // At size 1000 the sum is a whole number, so `f32` loses nothing.
    f64::from(string_width(text, font, 1000.0)) * 0.001 * size
}

/// Blanks that separate words. A no-break space does not.
fn is_blank(ch: char) -> bool {
    (ch.is_whitespace() && ch != '\u{a0}') || matches!(ch, '\u{1c}'..='\u{1f}' | '\u{200b}')
}

fn words(spans: impl Iterator<Item = Span>) -> Vec<Word> {
    let mut words = Vec::new();
    let mut open: Vec<Span> = Vec::new();
    let close = |open: &mut Vec<Span>, words: &mut Vec<Word>| {
        if !open.is_empty() {
            words.push(Word::Text(std::mem::take(open)));
        }
    };
    for span in spans {
        for (index, line) in span.text.split('\n').enumerate() {
            if index > 0 {
                close(&mut open, &mut words);
                words.push(Word::NewLine);
            }
            for (index, text) in line.split(is_blank).enumerate() {
                if index > 0 {
                    close(&mut open, &mut words);
                }
                if !text.is_empty() {
                    open.push(Span {
                        text: text.to_owned(),
                        ..span.clone()
                    });
                }
            }
        }
    }
    close(&mut open, &mut words);
    // ReportLab drops a line break that is the whole text.
    if words == [Word::NewLine] {
        words.clear();
    }
    words
}

impl Paragraph {
    /// For text of several sizes. The font and the distance between lines are the style's.
    pub fn new(spans: impl IntoIterator<Item = Span>, style: Style) -> Self {
        Self {
            style,
            words: words(spans.into_iter()),
        }
    }

    /// One colour and size, and nothing that is markup in ReportLab. It then measures a line a
    /// little differently.
    fn is_plain(&self) -> bool {
        let mut spans = self.words.iter().map(|word| match word.as_text()? {
            [span] if !span.text.contains(['<', '>', '&']) => Some((span.size, span.colour)),
            _ => None,
        });
        let first = spans.next().flatten();
        first.is_some() && spans.all(|span| span == first)
    }

    fn width_of(&self, word: &[Span]) -> f64 {
        word.iter()
            .map(|span| width(&span.text, self.style.font, span.size))
            .sum()
    }

    /// The blank after a word is as wide as the word's first letters are large.
    fn blank_after(&self, word: &[Span]) -> f64 {
        word.first()
            .map_or(0.0, |span| width(" ", self.style.font, span.size))
    }

    fn lines(&self, available: f64) -> Vec<Line> {
        let mut lines = Vec::new();
        let mut line: Vec<Vec<Span>> = Vec::new();
        let (mut used, mut blank, mut squeeze) = (0.0, 0.0, 0.0);
        let end = |line: &mut Vec<Vec<Span>>, used: f64, lines: &mut Vec<Line>, is_ended| {
            let words = std::mem::take(line);
            let sizes = words.iter().flatten().map(|span| span.size);
            lines.push(Line {
                free: available - used,
                size: sizes.reduce(f64::max).unwrap_or(self.style.size),
                words,
                is_ended,
            });
        };
        for next in &self.words {
            let Some(word) = next.as_text() else {
                end(&mut line, used, &mut lines, *next == Word::NewLine);
                (used, blank, squeeze) = (0.0, 0.0, 0.0);
                continue;
            };
            let wide = self.width_of(word);
            let longer = used + blank + wide;
            if longer <= available + squeeze + blank * SHRINK {
                line.push(word.to_vec());
                (used, squeeze) = (longer, squeeze + blank * SHRINK);
            } else if wide > available {
                // Wider than a line: goes on behind the last word, broken between letters.
                let mut pieces = self.broken(word, used + blank, available);
                let last = pieces.pop().unwrap_or_default();
                let mut before = used + blank;
                for piece in pieces {
                    used = before + self.width_of(&piece);
                    // Not one letter fits behind the last word. Only a paragraph of one kind
                    // of text then counts the blank.
                    if piece.is_empty() {
                        used = if self.is_plain() {
                            before
                        } else {
                            used - blank
                        };
                    } else {
                        line.push(piece);
                    }
                    end(&mut line, used, &mut lines, false);
                    before = 0.0;
                }
                (used, squeeze) = (self.width_of(&last), 0.0);
                line.push(last);
            } else {
                if !line.is_empty() {
                    end(&mut line, used, &mut lines, false);
                }
                line.push(word.to_vec());
                (used, squeeze) = (wide, 0.0);
            }
            blank = self.blank_after(word);
        }
        if !line.is_empty() {
            end(&mut line, used, &mut lines, false);
        }
        lines
    }

    /// A word cut so that the first piece fills a line of which `used` is taken, and each
    /// other piece fills a line of its own.
    fn broken(&self, word: &[Span], used: f64, available: f64) -> Vec<Vec<Span>> {
        let (mut pieces, mut piece) = (Vec::new(), Vec::<Span>::new());
        let mut at = used;
        for (index, span) in word.iter().enumerate() {
            for (letter, ch) in span.text.chars().enumerate() {
                let wide = width(ch.encode_utf8(&mut [0; 4]), self.style.font, span.size);
                if at + wide > available && (!piece.is_empty() || wide <= available) {
                    pieces.push(std::mem::take(&mut piece));
                    at = 0.0;
                }
                at += wide;
                let goes_on = letter > 0 || index == 0;
                match piece.last_mut().filter(|_| goes_on) {
                    Some(last) => last.text.push(ch),
                    None => piece.push(Span {
                        text: ch.to_string(),
                        ..span.clone()
                    }),
                }
            }
        }
        pieces.push(piece);
        pieces
    }

    fn height(&self, available: f64) -> f64 {
        self.lines(available).len() as f64 * self.style.leading
    }

    fn draw(&self, canvas: &mut Canvas, x: f64, top: f64, available: f64) {
        let lines = self.lines(available);
        let mut y = top - lines.first().map_or(0.0, |line| line.size);
        for line in &lines {
            self.draw_line(canvas, line, x, y);
            y -= self.style.leading;
        }
    }

    fn draw_line(&self, canvas: &mut Canvas, line: &Line, mut x: f64, y: f64) {
        let font = self.style.font;
        let blanks = line.words.len().saturating_sub(1);
        let mut spacing = 0.0;
        if line.free > -1e-8 || blanks == 0 {
            x += line.free * self.style.align.share();
        } else {
            spacing = line.free / blanks as f64;
            canvas.set_word_spacing(spacing as f32);
        }
        // Neighbouring words of one kind are one string.
        let mut runs: Vec<Span> = Vec::new();
        for (index, word) in line.words.iter().enumerate() {
            for (part, span) in word.iter().enumerate() {
                let gap = if index > 0 && part == 0 { " " } else { "" };
                match runs.last_mut() {
                    Some(run) if run.size == span.size && run.colour == span.colour => {
                        run.text.push_str(gap);
                        run.text.push_str(&span.text);
                    }
                    Some(run) => {
                        run.text.push_str(gap);
                        runs.push(span.clone());
                    }
                    None => runs.push(span.clone()),
                }
            }
        }
        for run in runs {
            canvas.set_font(font, run.size as f32);
            canvas.set_fill(run.colour);
            canvas.draw_string(x as f32, y as f32, &run.text);
            let blanks = run.text.matches(' ').count() as f64;
            x += width(&run.text, font, run.size) + spacing * blanks;
        }
        if spacing != 0.0 {
            canvas.set_word_spacing(0.0);
        }
    }

    fn split(self, available: f64, height: f64) -> Split {
        let fitting = (height / self.style.leading) as usize;
        let lines = self.lines(available);
        // A single line never stays behind.
        if fitting <= 1 || lines.len() <= fitting {
            return Split::Uncut(Flow::Paragraph(self));
        }
        let mut kept = lines;
        let rest = kept.split_off(fitting);
        // ReportLab starts the rest with an empty line when the cut is at a newline.
        let gap = kept.last().is_some_and(|line| line.is_ended);
        let part = |mut words: Vec<Word>, lines: Vec<Line>| {
            let count = lines.len();
            for (index, line) in lines.into_iter().enumerate() {
                let is_blank = line.words.is_empty();
                words.extend(line.words.into_iter().map(Word::Text));
                if is_blank || index + 1 < count {
                    words.push(if line.is_ended {
                        Word::NewLine
                    } else {
                        Word::Wrap
                    });
                }
            }
            Flow::Paragraph(Self {
                style: self.style,
                words,
            })
        };
        let gap = if gap { vec![Word::NewLine] } else { Vec::new() };
        Split::Cut(part(Vec::new(), kept), part(gap, rest))
    }
}

// Tables.

#[derive(Clone)]
pub struct Cell {
    pub content: Vec<Flow>,
    pub align: Align,
}

impl From<Vec<Flow>> for Cell {
    fn from(content: Vec<Flow>) -> Self {
        Self {
            content,
            align: Align::Left,
        }
    }
}

impl From<Flow> for Cell {
    fn from(content: Flow) -> Self {
        vec![content].into()
    }
}

/// Where a ruled line goes: along one edge of a row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    Above(usize),
    Below(usize),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rule {
    pub edge: Edge,
    pub weight: f64,
    pub colour: Colour,
}

/// Python's `Table`. Make one with `Table::new` and change what differs.
#[derive(Clone)]
pub struct Table {
    pub widths: Vec<f64>,
    pub rows: Vec<Vec<Cell>>,
    /// The first row is printed again on every page.
    pub has_header: bool,
    /// A row that does not fit may be cut between its lines of text.
    pub split_in_row: bool,
    pub align: Align,
    /// Contents hang from the top of their row instead of standing on its bottom.
    pub hang: bool,
    pub pad_sides: (f64, f64),
    pub pad_top: f64,
    pub pad_bottom: f64,
    pub header_fill: Option<Colour>,
    pub rules: Vec<Rule>,
    /// A frame around the whole table.
    pub outline: Option<(f64, Colour)>,
    pub space_after: f64,
}

impl Table {
    /// ReportLab's defaults: centred, 6 points free at the sides and 3 above and below.
    pub fn new(widths: Vec<f64>, rows: Vec<Vec<Cell>>) -> Self {
        Self {
            widths,
            rows,
            has_header: false,
            split_in_row: false,
            align: Align::Centre,
            hang: false,
            pad_sides: (6.0, 6.0),
            pad_top: 3.0,
            pad_bottom: 3.0,
            header_fill: None,
            rules: Vec::new(),
            outline: None,
            space_after: 0.0,
        }
    }

    fn inner_width(&self, column: f64) -> f64 {
        column - self.pad_sides.0 - self.pad_sides.1
    }

    /// The height of a cell's contents. Space before the first and after the last is ignored.
    fn content_height(&self, cell: &Cell, column: f64) -> f64 {
        let each = cell.content.iter().map(|flow| {
            let (_, height) = flow.measure(self.inner_width(column));
            height + flow.space_before() + flow.space_after()
        });
        let outside = cell.content.first().map_or(0.0, Flow::space_before)
            + cell.content.last().map_or(0.0, Flow::space_after);
        each.sum::<f64>() - outside
    }

    fn heights(&self) -> Vec<f64> {
        let height = |row: &Vec<Cell>| {
            row.iter()
                .zip(&self.widths)
                .map(|(cell, column)| self.content_height(cell, *column))
                .fold(0.0, f64::max)
                + self.pad_top
                + self.pad_bottom
        };
        self.rows.iter().map(height).collect()
    }

    fn draw(&self, canvas: &mut Canvas, left: f64, top: f64) {
        let right = left + self.widths.iter().sum::<f64>();
        let mut edges = vec![top];
        let mut y = top;
        for height in self.heights() {
            y -= height;
            edges.push(y);
        }
        let bottom = y;
        if let (Some(fill), Some(below)) = (self.header_fill, edges.get(1)) {
            canvas.set_fill(fill);
            canvas.rect(
                (left as f32, *below as f32),
                ((right - left) as f32, (top - below) as f32),
                true,
            );
        }
        for (row, edge) in self.rows.iter().zip(edges.windows(2)) {
            let mut x = left;
            for (cell, column) in row.iter().zip(&self.widths) {
                self.draw_cell(canvas, cell, x, *column, (edge[0], edge[1]));
                x += column;
            }
        }
        canvas.set_round_line_ends();
        let mut rule = |from: (f64, f64), to: (f64, f64), weight: f64, colour: Colour| {
            canvas.set_stroke(colour);
            canvas.set_line_width(weight as f32);
            canvas.line((from.0 as f32, from.1 as f32), (to.0 as f32, to.1 as f32));
        };
        for line in &self.rules {
            let edge = match line.edge {
                Edge::Above(row) => row,
                Edge::Below(row) => row + 1,
            };
            if let Some(y) = edges.get(edge) {
                rule((left, *y), (right, *y), line.weight, line.colour);
            }
        }
        if let Some((weight, colour)) = self.outline {
            rule((left, top), (right, top), weight, colour);
            rule((left, bottom), (right, bottom), weight, colour);
            rule((left, bottom), (left, top), weight, colour);
            rule((right, bottom), (right, top), weight, colour);
        }
    }

    fn draw_cell(
        &self,
        canvas: &mut Canvas,
        cell: &Cell,
        x: f64,
        column: f64,
        (top, bottom): (f64, f64),
    ) {
        let inner = self.inner_width(column);
        let mut y = if self.hang {
            top - self.pad_top
        } else {
            bottom + self.pad_bottom + self.content_height(cell, column)
        };
        y += cell.content.first().map_or(0.0, Flow::space_before);
        for flow in &cell.content {
            let (wide, high) = flow.measure(inner);
            y -= flow.space_before();
            let x = x + self.pad_sides.0 + (inner - wide) * cell.align.share();
            flow.draw(canvas, x, y, inner);
            y -= high + flow.space_after();
        }
    }

    /// Splits between two rows. When not one row fits below the header, inside a row.
    fn split(mut self, height: f64) -> Split {
        let header = usize::from(self.has_header);
        let (mut used, mut fitting) = (0.0, 0);
        for row in self.heights() {
            if used + row > height {
                break;
            }
            used += row;
            fitting += 1;
        }
        if fitting == self.rows.len() || fitting < header {
            return Split::Uncut(Flow::Table(self));
        }
        if fitting <= header {
            if !self.split_in_row || !self.halve_row(fitting, height - used) {
                return Split::Uncut(Flow::Table(self));
            }
            fitting += 1;
        }
        let (first, rest) = self.cut_before(fitting);
        Split::Cut(Flow::Table(first), Flow::Table(rest))
    }

    /// Makes two rows of one, the first no higher than `height`. Contents that hang only.
    fn halve_row(&mut self, at: usize, height: f64) -> bool {
        let room = height - self.pad_top;
        let halves: Option<Vec<_>> = self.rows[at]
            .iter()
            .zip(&self.widths)
            .map(|(cell, column)| halves(cell, room, self.inner_width(*column)))
            .collect();
        let Some(halves) = halves else {
            return false;
        };
        let (above, below) = halves.into_iter().unzip();
        self.rows[at] = above;
        self.rows.insert(at + 1, below);
        for rule in &mut self.rules {
            match &mut rule.edge {
                Edge::Above(row) if *row > at => *row += 1,
                Edge::Below(row) if *row >= at => *row += 1,
                _ => {}
            }
        }
        true
    }

    /// The rows before `at`, and the others below a copy of the header. A line at the cut is
    /// drawn on both pages.
    fn cut_before(mut self, at: usize) -> (Self, Self) {
        let header = usize::from(self.has_header);
        let mut rules = Vec::new();
        for rule in &self.rules {
            let twin = match rule.edge {
                Edge::Below(row) if row + 1 == at => Some(Edge::Above(at)),
                Edge::Above(row) if row == at => Some(Edge::Below(at - 1)),
                _ => None,
            };
            rules.extend(twin.map(|edge| Rule { edge, ..*rule }));
            rules.push(*rule);
        }
        let row_of = |rule: &Rule| match rule.edge {
            Edge::Above(row) | Edge::Below(row) => row,
        };
        let moved = |rule: &Rule| {
            let shift = |row: usize| if row < header { row } else { row - at + header };
            let edge = match rule.edge {
                Edge::Above(row) => Edge::Above(shift(row)),
                Edge::Below(row) => Edge::Below(shift(row)),
            };
            Rule { edge, ..*rule }
        };
        let below = self.rows.split_off(at);
        let rest = Self {
            rows: self.rows[..header].iter().cloned().chain(below).collect(),
            rules: rules
                .iter()
                .filter(|rule| row_of(rule) < header || row_of(rule) >= at)
                .map(moved)
                .collect(),
            widths: self.widths.clone(),
            ..self
        };
        self.rules = rules;
        self.rules.retain(|rule| row_of(rule) < at);
        self.space_after = 0.0;
        (self, rest)
    }
}

/// A cell's contents cut at `room`, or `None` when nothing would stay above.
fn halves(cell: &Cell, room: f64, available: f64) -> Option<(Cell, Cell)> {
    let (mut above, mut below) = (Vec::new(), Vec::new());
    let mut used = 0.0;
    for flow in &cell.content {
        let (_, high) = flow.measure(available);
        let top = used + flow.space_before();
        if !below.is_empty() {
            below.push(flow.clone());
        } else if top + high <= room {
            used = top + high + flow.space_after();
            above.push(flow.clone());
        } else {
            match flow.clone().split(available, room - top) {
                Split::Cut(first, rest) => {
                    above.push(first);
                    below.push(rest);
                }
                Split::Uncut(_) if above.is_empty() => return None,
                Split::Uncut(whole) => below.push(whole),
            }
        }
    }
    let part = |content| Cell {
        content,
        align: cell.align,
    };
    Some((part(above), part(below)))
}

// Pages.

/// The part of every page the contents may use.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    pub left: f64,
    pub bottom: f64,
    pub width: f64,
    pub height: f64,
}

/// Something that cannot be cut is higher than a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a part of the document is too high for a page")]
pub struct TooHigh;

/// Prints the contents on as many pages as they need. `begin_page` draws what is on every
/// page, before its contents.
pub fn print(
    canvas: &mut Canvas,
    frame: Frame,
    story: Vec<Flow>,
    begin_page: impl Fn(&mut Canvas),
) -> Result<(), TooHigh> {
    let mut story = VecDeque::from(story);
    let mut place = Place::top_of(frame);
    // How many of the next flows are already known to be on the page they should be on.
    let mut kept = 0;
    begin_page(canvas);
    while let Some(flow) = story.pop_front() {
        let headings = 1 + story
            .iter()
            .take_while(|flow| flow.keeps_with_next())
            .count();
        if kept == 0 && flow.keeps_with_next() {
            kept = headings + 1;
            let group = std::iter::once(&flow).chain(story.iter().take(headings));
            if !place.is_top && stacked_height(group, frame.width) > place.room(&flow) {
                canvas.show_page();
                begin_page(canvas);
                place = Place::top_of(frame);
            }
        }
        kept = kept.saturating_sub(1);
        match place.put(canvas, flow) {
            Put::All => {}
            // The rest may still have a part that fits below.
            Put::Part(rest) => story.push_front(rest),
            Put::Nothing(_) if place.is_top => return Err(TooHigh),
            Put::Nothing(flow) => {
                story.push_front(flow);
                canvas.show_page();
                begin_page(canvas);
                place = Place::top_of(frame);
            }
        }
    }
    Ok(())
}

enum Put {
    All,
    /// The rest is left.
    Part(Flow),
    Nothing(Flow),
}

/// The height of flows one below the other, without the space around them.
fn stacked_height<'a>(flows: impl Iterator<Item = &'a Flow>, available: f64) -> f64 {
    let (mut total, mut after) = (0.0, None);
    for flow in flows {
        let (_, height) = flow.measure(available);
        if height <= FUZZ {
            continue;
        }
        if let Some(after) = after {
            total += f64::max(flow.space_before(), after);
        }
        total += height;
        after = Some(flow.space_after());
    }
    total
}

/// Where the next flow goes.
struct Place {
    frame: Frame,
    y: f64,
    is_top: bool,
    /// The space asked for below the last flow. The next one's space above overlaps it.
    after: f64,
}

impl Place {
    fn top_of(frame: Frame) -> Self {
        Self {
            frame,
            y: frame.bottom + frame.height,
            is_top: true,
            after: 0.0,
        }
    }

    fn gap(&self, flow: &Flow) -> f64 {
        if self.is_top {
            0.0
        } else {
            (flow.space_before() - self.after).max(0.0)
        }
    }

    fn room(&self, flow: &Flow) -> f64 {
        self.y - self.frame.bottom - self.gap(flow)
    }

    /// Draws as much of the flow as fits.
    fn put(&mut self, canvas: &mut Canvas, flow: Flow) -> Put {
        let room = self.room(&flow);
        if room <= 0.0 {
            return Put::Nothing(flow);
        }
        let (_, high) = flow.measure(self.frame.width);
        if high <= room + FUZZ {
            self.draw(canvas, &flow, high);
            return Put::All;
        }
        match flow.split(self.frame.width, room) {
            Split::Cut(first, rest) => {
                let (_, high) = first.measure(self.frame.width);
                self.draw(canvas, &first, high.min(room));
                Put::Part(rest)
            }
            Split::Uncut(flow) => Put::Nothing(flow),
        }
    }

    fn draw(&mut self, canvas: &mut Canvas, flow: &Flow, high: f64) {
        let available = self.frame.width;
        let (wide, _) = flow.measure(available);
        let share = match flow {
            Flow::Table(table) => table.align.share(),
            Flow::Picture { .. } => 0.5,
            Flow::Paragraph(_) | Flow::Space(_) => 0.0,
        };
        let top = self.y - self.gap(flow);
        let x = self.frame.left + (available - wide) * share;
        flow.draw(canvas, x, top, available);
        self.after = flow.space_after();
        let below = top - high - self.after;
        self.is_top &= below == self.y;
        self.y = below;
    }
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::{
        super::{
            A4,
            recording::{compare, drawn},
        },
        *,
    };

    /// `fixtures/flow.json` is what ReportLab drew for the same story: rows of 60 lines that are
    /// cut, their header again on each page, a heading that stays with its text and a smaller
    /// text in a paragraph. Documents cover the rest, in `document.rs`.
    #[test]
    fn rows_are_cut_where_reportlab_cut_them() {
        let body = Style::new(Font::Helvetica, 10.0, 14.0);
        let heading = Style::new(Font::HelveticaBold, 12.0, 16.0);
        let label = Style {
            space_before: 9.0,
            space_after: 3.0,
            keep_with_next: true,
            ..heading
        };
        let mut story = Vec::new();
        for number in 1..=3 {
            let lines = (0..60).map(|line| format!("Instruction {line} for line {number}"));
            let cell = |text: &str, style| vec![Cell::from(Flow::text(text, style))];
            let rows = vec![
                cell(&format!("Line {number}"), heading),
                cell("Our ref", body),
                cell(&lines.collect::<Vec<_>>().join("\n"), body),
                cell("Qty: 2", body),
            ];
            story.push(Flow::Table(Table {
                has_header: true,
                split_in_row: true,
                hang: true,
                pad_sides: (4.0, 4.0),
                header_fill: Some(Colour::hex(0xF4_F4_F4)),
                space_after: 11.0,
                ..Table::new(vec![300.0], rows)
            }));
        }
        story.push(Flow::text("Total", label));
        let span = |text: &str, size| Span {
            text: text.into(),
            size,
            colour: Colour::BLACK,
        };
        let sizes = vec![span("Field one\n", 10.0), span("its small note", 8.0)];
        story.push(Flow::Paragraph(Paragraph::new(sizes, body)));
        let frame = Frame {
            left: 50.0,
            bottom: 60.0,
            width: 400.0,
            height: 500.0,
        };
        let mut canvas = Canvas::new(A4);
        print(&mut canvas, frame, story, |_| {}).unwrap();
        let recorded: Value = serde_json::from_str(include_str!("fixtures/flow.json")).unwrap();
        let mut wrong = Vec::new();
        compare("story", &drawn(&canvas.save()), &recorded, &mut wrong);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    }

    #[test]
    fn what_is_higher_than_a_page_is_refused() {
        let body = Style::new(Font::Helvetica, 10.0, 14.0);
        let frame = Frame {
            left: 0.0,
            bottom: 0.0,
            width: 100.0,
            height: 50.0,
        };
        let cell = Cell::from(Flow::text("1\n2\n3\n4\n5", body));
        let story = vec![Flow::Table(Table::new(vec![80.0], vec![vec![cell]]))];
        let refused = print(&mut Canvas::new((100.0, 50.0)), frame, story, |_| {});
        assert_eq!(refused, Err(TooHigh));
    }
}

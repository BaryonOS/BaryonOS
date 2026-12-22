//! Comparison of a current text with a proposed one: the differences first,
//! then the whole text in reading order. It covers both texts completely and
//! needs no allocation. It reads text only and gives no right to change it.
use crate::text::Proportional;

/// Byte range in one of the two texts.
pub type Span = (usize, usize);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Kind {
    Same,
    Changed,
    OnlyCurrent,
    OnlyProposed,
}

/// One line of the current text beside its counterpart in the proposed text.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Row {
    pub kind: Kind,
    /// Line number in the current text, or in the proposed text when the line
    /// exists only there.
    pub number: usize,
    pub current: Option<Span>,
    pub proposed: Option<Span>,
}

/// Lines searched on each side for the place where the texts meet again.
// shortcut: a longer inserted block shows as changed lines, never as equal;
// use a real edit distance when people compare such texts.
const WINDOW: usize = 32;

#[derive(Clone, Copy)]
struct Side<'a> {
    text: &'a str,
    /// Start of the next line, `None` after the last one.
    next: Option<usize>,
    number: usize,
}
impl<'a> Side<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            next: (!text.is_empty()).then_some(0),
            number: 0,
        }
    }
    fn line(&self, span: Span) -> &'a str {
        &self.text[span.0..span.1]
    }
}
impl Iterator for Side<'_> {
    type Item = Span;
    fn next(&mut self) -> Option<Span> {
        let start = self.next?;
        let end = self.text.as_bytes()[start..]
            .iter()
            .position(|byte| *byte == b'\n')
            .map(|at| start + at);
        self.next = end.map(|end| end + 1);
        self.number += 1;
        Some((start, end.unwrap_or(self.text.len())))
    }
}

pub struct Rows<'a> {
    current: Side<'a>,
    proposed: Side<'a>,
    /// Rows already decided: changed pairs, then single lines of each side.
    changed: usize,
    only_current: usize,
    only_proposed: usize,
}
pub fn rows<'a>(current: &'a str, proposed: &'a str) -> Rows<'a> {
    Rows {
        current: Side::new(current),
        proposed: Side::new(proposed),
        changed: 0,
        only_current: 0,
        only_proposed: 0,
    }
}
impl Rows<'_> {
    /// Both sides are at different lines: find the nearest equal line.
    // Not inlined: its line table is on the stack only while it searches.
    #[inline(never)]
    fn meet(&mut self) {
        let mut spans = [[(0, 0); WINDOW]; 2];
        let mut counts = [0; 2];
        for (index, side) in [self.current, self.proposed].into_iter().enumerate() {
            for (slot, span) in spans[index].iter_mut().zip(side) {
                *slot = span;
                counts[index] += 1;
            }
        }
        for distance in 1..2 * WINDOW - 1 {
            for a in distance.saturating_sub(WINDOW - 1)..=distance.min(WINDOW - 1) {
                let b = distance - a;
                if a >= counts[0] || b >= counts[1] {
                    continue;
                }
                let (x, y) = (spans[0][a], spans[1][b]);
                let line = self.current.line(x);
                // Blank lines are everywhere and do not show where texts meet.
                if line.bytes().any(|byte| byte > b' ') && line == self.proposed.line(y) {
                    self.changed = a.min(b);
                    self.only_current = a - self.changed;
                    self.only_proposed = b - self.changed;
                    return;
                }
            }
        }
        self.changed = 1;
    }
}
impl Iterator for Rows<'_> {
    type Item = Row;
    #[inline(never)]
    fn next(&mut self) -> Option<Row> {
        let mut kind = Kind::Changed;
        if self.changed + self.only_current + self.only_proposed == 0 {
            let (mut current, mut proposed) = (self.current, self.proposed);
            match (current.next(), proposed.next()) {
                (None, None) => return None,
                (Some(_), None) => self.only_current = 1,
                (None, Some(_)) => self.only_proposed = 1,
                (Some(a), Some(b)) if current.line(a) == proposed.line(b) => kind = Kind::Same,
                _ => self.meet(),
            }
        }
        if kind == Kind::Same {
        } else if self.changed > 0 {
            self.changed -= 1;
        } else if self.only_current > 0 {
            self.only_current -= 1;
            kind = Kind::OnlyCurrent;
        } else {
            self.only_proposed -= 1;
            kind = Kind::OnlyProposed;
        }
        let (mut current, mut proposed) = (None, None);
        if kind != Kind::OnlyProposed {
            current = self.current.next();
        }
        if kind != Kind::OnlyCurrent {
            proposed = self.proposed.next();
        }
        Some(Row {
            kind,
            number: if current.is_some() {
                self.current.number
            } else {
                self.proposed.number
            },
            current,
            proposed,
        })
    }
}

/// One visual line of the comparison.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Line {
    /// Heading of the first part; the number of differences is in `Page`.
    Differences,
    /// Heading of the second part, with every line in reading order.
    Whole,
    /// Says what is different in the lines below it.
    Caption(Row),
    /// Both columns, or only one of them when the columns are stacked.
    Text {
        row: Row,
        current: Option<Span>,
        proposed: Option<Span>,
    },
}

/// Visual lines kept for one page; more than the tallest panel shows.
pub const LINES: usize = 12;

#[derive(Clone, Copy, Debug)]
pub struct Page {
    lines: [Line; LINES],
    count: usize,
    pub top: usize,
    /// Visual lines in the whole comparison.
    pub total: usize,
    pub differences: usize,
}
impl Page {
    pub const EMPTY: Self = Self {
        lines: [Line::Differences; LINES],
        count: 0,
        top: 0,
        total: 0,
        differences: 0,
    };
    pub fn lines(&self) -> &[Line] {
        &self.lines[..self.count]
    }
    /// Whether lines follow after this page.
    pub fn more(&self) -> bool {
        self.top + self.count < self.total
    }
    /// The visible part of one side of the text line that begins at visual
    /// line `first`, with its last visual line. `None` when no text line
    /// begins there, or it has no text on this side.
    pub fn part(&self, first: usize, proposed: bool) -> Option<(usize, usize, Span)> {
        let row = |at: usize| match self.lines().get(at) {
            Some(Line::Text { row, .. }) => Some(*row),
            _ => None,
        };
        let wanted = row(first)?;
        if first > 0 && row(first - 1) == Some(wanted) {
            return None;
        }
        let mut part = None;
        for (at, line) in self.lines().iter().enumerate().skip(first) {
            let Line::Text {
                row,
                current,
                proposed: other,
            } = *line
            else {
                break;
            };
            if row != wanted {
                break;
            }
            if let Some(span) = if proposed { other } else { current } {
                let (from, _, (start, _)) = part.unwrap_or((at, at, span));
                part = Some((from, at, (start, span.1)));
            }
        }
        part
    }
    /// Lay out `rows` visual lines from `top`, or the last full page.
    pub fn new(
        texts: (&str, &str),
        metrics: Proportional,
        stacked: bool,
        top: usize,
        rows: usize,
    ) -> Self {
        let mut page = Self::EMPTY;
        page.fill(texts, metrics, stacked, top, rows);
        page
    }
    /// The same in place, for a page that is too large to copy around.
    pub fn fill(
        &mut self,
        texts: (&str, &str),
        metrics: Proportional,
        stacked: bool,
        top: usize,
        rows: usize,
    ) {
        let rows = rows.clamp(1, LINES);
        self.layout(texts, metrics, stacked, top, rows);
        let last = self.total.saturating_sub(rows);
        if top > last {
            self.layout(texts, metrics, stacked, last, rows);
        }
    }
    #[inline(never)]
    fn layout(
        &mut self,
        (current, proposed): (&str, &str),
        metrics: Proportional,
        stacked: bool,
        top: usize,
        rows: usize,
    ) {
        let page = self;
        (page.count, page.top, page.total, page.differences) = (0, top, 0, 0);
        page.push(Line::Differences, rows);
        for whole in [false, true] {
            if whole {
                page.push(Line::Whole, rows);
            }
            for row in self::rows(current, proposed) {
                let same = row.kind == Kind::Same;
                if same && !whole {
                    continue;
                }
                if !same {
                    page.differences += usize::from(!whole);
                    page.push(Line::Caption(row), rows);
                }
                let mut left = wrap(current, row.current, metrics);
                // An equal line needs no second copy below the first.
                let below = if stacked && same { None } else { row.proposed };
                let mut right = wrap(proposed, below, metrics);
                loop {
                    let current = left.next();
                    let proposed = if stacked && current.is_some() {
                        None
                    } else {
                        right.next()
                    };
                    if current.is_none() && proposed.is_none() {
                        break;
                    }
                    page.push(
                        Line::Text {
                            row,
                            current,
                            proposed,
                        },
                        rows,
                    );
                }
            }
        }
    }
    fn push(&mut self, line: Line, rows: usize) {
        if self.total >= self.top && self.count < rows {
            self.lines[self.count] = line;
            self.count += 1;
        }
        self.total += 1;
    }
}

/// The visual lines of one text line at the column width.
fn wrap(
    text: &str,
    mut rest: Option<Span>,
    metrics: Proportional,
) -> impl Iterator<Item = Span> + '_ {
    core::iter::from_fn(move || {
        let (start, end) = rest?;
        let cut = metrics
            .cells(&text[start..end])
            .find(|cell| cell.position.row > 0)
            .map(|cell| start + cell.start)
            // After the last space, unless one word fills the whole line.
            .map(|cut| {
                let spaces = &text.as_bytes()[start..cut];
                let space = spaces.iter().rposition(|byte| *byte == b' ');
                space.map_or(cut, |at| start + at + 1)
            });
        rest = cut.map(|cut| (cut, end));
        Some((start, cut.unwrap_or(end)))
    })
}

use crate::forms::Field;
use anyhow::{Result, ensure};
use lopdf::ObjectId;
use pulse_ui::egui::{Pos2, Rect, Vec2, pos2, vec2};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::Arc,
};

pub const MAX_PAGES: usize = 500;
pub const MAX_MARKS: usize = 2_000;
pub const MAX_TEXT: usize = 4_000;
pub const INKS: [(&str, [u8; 3]); 4] = [
    ("Black", [15, 20, 32]),
    ("Blue", [22, 61, 166]),
    ("Red", [176, 22, 34]),
    ("Green", [0, 108, 78]),
];

// All editor geometry is in physical points from the displayed page's top left.
pub fn turned_size(size: Vec2, turns: u8) -> Vec2 {
    if turns.is_multiple_of(2) {
        size
    } else {
        vec2(size.y, size.x)
    }
}

pub fn turned(r: Rect, size: Vec2, turns: u8) -> Rect {
    let rotate = |p: Pos2| match turns % 4 {
        1 => pos2(size.y - p.y, p.x),
        2 => pos2(size.x - p.x, size.y - p.y),
        3 => pos2(p.y, size.x - p.x),
        _ => p,
    };
    Rect::from_two_pos(rotate(r.min), rotate(r.max))
}

pub fn contain(r: Rect, page: Vec2) -> Rect {
    let size = r.size().min(page);
    let min = r.min.to_vec2().clamp(Vec2::ZERO, page - size);
    Rect::from_min_size(min.to_pos2(), size)
}

#[derive(Clone, PartialEq)]
pub struct Text {
    pub body: String,
    pub size: f32,
    pub bold: bool,
    pub opaque: bool,
}

impl Default for Text {
    fn default() -> Self {
        Self {
            body: String::new(),
            size: 14.,
            bold: false,
            opaque: false,
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Drawing {
    pub paths: Arc<Vec<Vec<Pos2>>>,
    pub width: f32,
    pub signature: bool,
}

impl Drawing {
    pub fn from_strokes(
        strokes: &[Vec<Pos2>],
        width: f32,
        signature: bool,
    ) -> Option<(Self, Rect)> {
        let bounds = Rect::from_points(&strokes.iter().flatten().copied().collect::<Vec<_>>());
        if !bounds.is_finite() || bounds.size().length() < 2. {
            return None;
        }
        let bounds = bounds.expand(width);
        let paths = strokes
            .iter()
            .filter(|path| path.len() > 1)
            .map(|path| {
                path.iter()
                    .map(|&point| ((point - bounds.min) / bounds.size()).to_pos2())
                    .collect()
            })
            .collect::<Vec<_>>();
        (!paths.is_empty()).then(|| {
            (
                Self {
                    paths: Arc::new(paths),
                    width,
                    signature,
                },
                bounds,
            )
        })
    }
}

#[derive(Clone, PartialEq)]
pub enum Content {
    Text(Text),
    Check,
    Cross,
    Highlight,
    Ink(Drawing),
    Redact,
}

impl Content {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Text(t) if t.opaque => "Replacement",
            Self::Text(_) => "Text",
            Self::Check => "Check mark",
            Self::Cross => "Cross",
            Self::Highlight => "Highlight",
            Self::Ink(d) if d.signature => "Signature",
            Self::Ink(_) => "Ink",
            Self::Redact => "Redaction",
        }
    }
}

#[derive(Clone, PartialEq)]
pub struct Mark {
    pub rect: Rect,
    pub turn: u8,
    pub color: [u8; 3],
    pub content: Content,
}

impl Mark {
    pub fn new(rect: Rect, content: Content, color: [u8; 3]) -> Self {
        Self {
            rect,
            content,
            color,
            turn: 0,
        }
    }

    pub fn redaction(&self) -> bool {
        matches!(self.content, Content::Redact)
    }
}

#[derive(Clone)]
pub struct Page {
    pub source: Option<usize>,
    pub size: Vec2,
    pub turn: u8,
    pub fields: Arc<[Field]>,
    pub updates: BTreeMap<ObjectId, String>,
    pub marks: Vec<Mark>,
}

impl Page {
    pub fn blank(size: Vec2) -> Self {
        Self {
            source: None,
            size,
            turn: 0,
            fields: Arc::from([]),
            updates: BTreeMap::new(),
            marks: Vec::new(),
        }
    }

    pub fn field_rect(&self, field: &Field) -> Rect {
        turned(field.rect, turned_size(self.size, self.turn), self.turn)
    }

    pub fn value<'a>(&'a self, field: &'a Field) -> &'a str {
        self.updates.get(&field.id).unwrap_or(&field.value)
    }

    pub fn rotate(&mut self, turns: u8) {
        for mark in &mut self.marks {
            mark.rect = turned(mark.rect, self.size, turns);
            mark.turn = (mark.turn + turns) % 4;
        }
        self.size = turned_size(self.size, turns);
        self.turn = (self.turn + turns) % 4;
    }

    pub fn redactions(&self) -> usize {
        self.marks.iter().filter(|m| m.redaction()).count()
    }

    pub fn hit(&self, at: Pos2) -> Option<usize> {
        // Redactions are always painted last, irrespective of creation order.
        self.marks
            .iter()
            .rposition(|m| m.redaction() && m.rect.contains(at))
            .or_else(|| self.marks.iter().rposition(|m| m.rect.contains(at)))
    }
}

#[derive(Clone)]
pub struct Book {
    pub pages: Vec<Arc<Page>>,
    pub index: usize,
    revision: u64,
}

impl Book {
    pub fn new(pages: Vec<Arc<Page>>) -> Self {
        Self {
            pages,
            index: 0,
            revision: 0,
        }
    }

    pub fn page(&self) -> &Arc<Page> {
        &self.pages[self.index]
    }

    pub fn page_mut(&mut self) -> &mut Page {
        Arc::make_mut(&mut self.pages[self.index])
    }

    pub fn set_field(&mut self, id: ObjectId, value: &str) {
        for page in &mut self.pages {
            if let Some(field) = page.fields.iter().find(|f| f.id == id) {
                if value == field.value {
                    Arc::make_mut(page).updates.remove(&id);
                } else {
                    Arc::make_mut(page).updates.insert(id, value.to_owned());
                }
            }
        }
    }

    pub fn insert_after(&mut self, page: Page) {
        if self.pages.len() < MAX_PAGES {
            self.index += 1;
            self.pages.insert(self.index, Arc::new(page));
        }
    }

    pub fn remove(&mut self) {
        if self.pages.len() > 1 {
            self.pages.remove(self.index);
            self.index = self.index.min(self.pages.len() - 1);
        }
    }

    pub fn move_to(&mut self, target: usize) {
        let page = self.pages.remove(self.index);
        self.index = target.min(self.pages.len());
        self.pages.insert(self.index, page);
    }

    pub fn redactions(&self) -> usize {
        self.pages.iter().map(|p| p.redactions()).sum()
    }

    pub fn form_export(&self, source_count: usize, protected: bool) -> Result<()> {
        ensure!(!protected, "Signed or XFA documents require a flat copy.");
        ensure!(
            self.pages.len() == source_count
                && self
                    .pages
                    .iter()
                    .enumerate()
                    .all(|(i, p)| { p.source == Some(i) && p.turn == 0 && p.marks.is_empty() }),
            "Only field changes can be saved in an interactive copy. Use a flat copy for marks, redactions or page changes."
        );
        ensure!(
            self.pages.iter().any(|p| !p.updates.is_empty()),
            "Change an existing form field to save an interactive copy."
        );
        Ok(())
    }

    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=MAX_PAGES).contains(&self.pages.len()),
            "Invalid page count"
        );
        for (n, page) in self.pages.iter().enumerate() {
            for mark in &page.marks {
                ensure!(
                    mark.rect.is_finite()
                        && mark.rect.is_positive()
                        && Rect::from_min_size(Pos2::ZERO, page.size)
                            .expand(0.01)
                            .contains_rect(mark.rect),
                    "Move the invalid {} on page {} inside the page.",
                    mark.content.label(),
                    n + 1
                );
                if let Content::Text(text) = &mark.content {
                    ensure!(
                        text.opaque || !text.body.trim().is_empty(),
                        "Finish or delete the empty text box on page {}.",
                        n + 1
                    );
                }
            }
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Edit {
    Mark(usize, usize),
    Field(ObjectId),
}

pub struct History {
    pub book: Book,
    past: VecDeque<Book>,
    future: Vec<Book>,
    group: Option<Edit>,
    saved: u64,
    next: u64,
}

impl History {
    pub fn new(book: Book) -> Self {
        Self {
            book,
            past: VecDeque::new(),
            future: Vec::new(),
            group: None,
            saved: 0,
            next: 1,
        }
    }

    pub fn change(&mut self, edit: Option<Edit>, update: impl FnOnce(&mut Book)) {
        if edit.is_none() || self.group != edit {
            if self.past.len() == 80 {
                self.past.pop_front();
            }
            self.past.push_back(self.book.clone());
        }
        self.future.clear();
        self.group = edit;
        update(&mut self.book);
        self.book.revision = self.next;
        self.next += 1;
    }

    pub fn end_group(&mut self) {
        self.group = None;
    }

    pub fn saved(&mut self) {
        self.saved = self.book.revision;
        self.end_group();
    }

    pub fn dirty(&self) -> bool {
        self.saved != self.book.revision
    }

    pub fn can_undo(&self) -> bool {
        !self.past.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.future.is_empty()
    }

    pub fn undo(&mut self) {
        if let Some(previous) = self.past.pop_back() {
            self.future
                .push(std::mem::replace(&mut self.book, previous));
            self.end_group();
        }
    }

    pub fn redo(&mut self) {
        if let Some(next) = self.future.pop() {
            self.past.push_back(std::mem::replace(&mut self.book, next));
            self.end_group();
        }
    }
}

use anyhow::{Context, Result, bail, ensure};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use emath::{Pos2, Rect, pos2, vec2};
use image::{ImageFormat, RgbImage};
use paper_pdf::{
    forms::{self, FieldKind},
    model::{
        Book, Content, Drawing, History, INKS, MAX_MARKS, MAX_PAGES, MAX_TEXT, Mark, Page, Text,
        contain, turned_size,
    },
    ocr, output,
    paint::{self, Fonts},
    render::{Apartment, Renderer},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    fs::File,
    io::{Cursor, Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

#[path = "readings.rs"]
mod readings;
#[path = "task.rs"]
mod task;
use readings::Readings;
use task::{Outcome, Task};

#[derive(Default)]
pub struct Engine {
    document: Option<Document>,
}

struct Document {
    source: PathBuf,
    bytes: Arc<Vec<u8>>,
    pdf: Renderer,
    fonts: Arc<Fonts>,
    history: History,
    protected: bool,
    skipped: usize,
    languages: Vec<String>,
    recognition: Readings,
    task: Option<Task>,
    _apartment: Apartment,
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
enum Change {
    Rotate {
        clockwise: bool,
    },
    Move {
        target: usize,
        from: Option<usize>,
    },
    Reverse,
    Duplicate,
    Blank {
        paper: Option<String>,
    },
    Remove,
    Number,
    Field {
        index: usize,
        value: Option<String>,
    },
    Place {
        kind: String,
        area: [f32; 4],
        color: usize,
        body: String,
        size: f32,
        bold: bool,
    },
    Stroke {
        points: Vec<[f32; 2]>,
        color: usize,
        width: f32,
        signature: bool,
    },
    Sign {
        strokes: Vec<Vec<[f32; 2]>>,
        area: [f32; 4],
        color: usize,
        width: f32,
    },
    EditMark {
        index: usize,
        area: [f32; 4],
        color: usize,
        body: String,
        bold: bool,
        opaque: bool,
        size: f32,
    },
    DuplicateMark {
        index: usize,
    },
    RemoveMark {
        index: usize,
    },
    Resize {
        index: usize,
        area: [f32; 4],
    },
    RedactMatches {
        query: String,
        hit: Option<usize>,
        expected: Option<usize>,
        replacement: Option<String>,
    },
}

fn rectangle([x, y, w, h]: [f32; 4]) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

fn coordinates(r: Rect) -> [f32; 4] {
    [r.min.x, r.min.y, r.width(), r.height()]
}

fn field_index(book: &Book) -> Value {
    let fields: Vec<_> = book
        .pages
        .iter()
        .enumerate()
        .flat_map(|(page, sheet)| {
            sheet.fields.iter().enumerate().map(move |(index, field)| {
                let kind = match &field.kind {
                    FieldKind::Text {
                        multiline: true, ..
                    } => "Multiline text".to_owned(),
                    FieldKind::Text { .. } => "Text".to_owned(),
                    FieldKind::Choice(_) => "Choice".to_owned(),
                    FieldKind::Button { on, radio: true } => format!("Option {on}"),
                    FieldKind::Button { .. } => "Check box".to_owned(),
                };
                json!({
                    "page":page,"index":index,"name":field.name,"kind":kind,
                    "edited":sheet.updates.contains_key(&field.id)
                })
            })
        })
        .collect();
    Value::Array(fields)
}

fn ink(color: usize) -> Result<[u8; 3]> {
    Ok(INKS.get(color).context("Choose an ink color.")?.1)
}

fn add_mark(page: &mut Page, mark: Mark) -> Result<()> {
    ensure!(
        page.marks.len() < MAX_MARKS,
        "Up to {MAX_MARKS} marks per page."
    );
    page.marks.push(mark);
    Ok(())
}

// Stage an entire operation, including multi-page changes, before committing to history.
fn changed(original: &Book, action: Change, recognition: &Readings) -> Result<Book> {
    let mut book = original.clone();
    match action {
        Change::Rotate { clockwise } => book.page_mut().rotate(if clockwise { 1 } else { 3 }),
        Change::Move { target, from } => {
            ensure!(target < book.pages.len(), "Choose an existing page.");
            if let Some(from) = from {
                ensure!(from < book.pages.len(), "Choose an existing page.");
                book.index = from;
            }
            book.move_to(target);
        }
        Change::Reverse => {
            book.pages.reverse();
            book.index = book.pages.len() - book.index - 1;
        }
        Change::Duplicate | Change::Blank { .. } => {
            ensure!(
                book.pages.len() < MAX_PAGES,
                "Up to {MAX_PAGES} pages per PDF."
            );
            let page = if let Change::Blank { paper } = action {
                Page::blank(match paper.as_deref() {
                    None | Some("Same size") => book.page().size,
                    Some("A4") => vec2(595.28, 841.89),
                    Some("US Letter") => vec2(612., 792.),
                    _ => bail!("Choose a blank page size."),
                })
            } else {
                (**book.page()).clone()
            };
            book.insert_after(page);
        }
        Change::Remove => {
            ensure!(book.pages.len() > 1, "Keep at least one page.");
            book.remove();
        }
        Change::Number => {
            let count = book.pages.len();
            for (index, page) in book.pages.iter_mut().enumerate() {
                let w = page.size.x.min(110.);
                let h = page.size.y.min(24.);
                let rect =
                    Rect::from_min_size(pos2((page.size.x - w) / 2., page.size.y - h), vec2(w, h));
                let content = Content::Text(Text {
                    body: format!("{} / {count}", index + 1),
                    size: 12.,
                    ..Text::default()
                });
                add_mark(Arc::make_mut(page), Mark::new(rect, content, INKS[0].1))?;
            }
        }
        Change::Field { index, value } => {
            let field = book.page().fields.get(index).context("Select a field.")?;
            if let Some(value) = &value {
                let valid = match &field.kind {
                    FieldKind::Text { multiline, limit } => {
                        value.chars().count() <= *limit
                            && (*multiline || !value.contains(['\r', '\n']))
                    }
                    FieldKind::Choice(choices) => choices.iter().any(|(key, _)| key == value),
                    FieldKind::Button { on, radio } => value == on || (!radio && value == "Off"),
                };
                ensure!(valid, "This value is not allowed by the form field.");
            }
            let id = field.id;
            let value = value.unwrap_or_else(|| field.value.clone());
            book.set_field(id, &value);
        }
        Change::Place {
            kind,
            area,
            color,
            body,
            size,
            bold,
        } => {
            let content = match kind.as_str() {
                "text" | "replace" => {
                    ensure!(
                        body.chars().count() <= MAX_TEXT,
                        "Keep text within {MAX_TEXT} characters."
                    );
                    ensure!(
                        (5.0..=120.).contains(&size),
                        "Choose a font size of 5–120 pt."
                    );
                    Content::Text(Text {
                        body,
                        size,
                        bold,
                        opaque: kind == "replace",
                    })
                }
                "check" => Content::Check,
                "cross" => Content::Cross,
                "highlight" => Content::Highlight,
                "redact" => Content::Redact,
                _ => bail!("Select a page tool."),
            };
            add_mark(
                book.page_mut(),
                Mark::new(rectangle(area), content, ink(color)?),
            )?;
        }
        Change::Stroke {
            points,
            color,
            width,
            signature,
        } => {
            ensure!(
                (2..=16_384).contains(&points.len()) && (0.4..=12.).contains(&width),
                "Draw a shorter stroke, with width 0.4–12 pt."
            );
            let sheet = Rect::from_min_size(Pos2::ZERO, book.page().size);
            let stroke: Vec<_> = points.into_iter().map(|[x, y]| pos2(x, y)).collect();
            ensure!(
                stroke.iter().all(|p| sheet.contains(*p)),
                "Draw on the page."
            );
            let (drawing, area) = Drawing::from_strokes(&[stroke], width, signature)
                .context("Draw a longer line.")?;
            add_mark(
                book.page_mut(),
                Mark::new(area.intersect(sheet), Content::Ink(drawing), ink(color)?),
            )?;
        }
        Change::Sign {
            strokes,
            area,
            color,
            width,
        } => {
            ensure!(
                (1..=100).contains(&strokes.len())
                    && (0.4..=12.).contains(&width)
                    && strokes.iter().all(|s| (2..=4000).contains(&s.len())
                        && s.iter()
                            .all(|[x, y]| (0.0..=300.).contains(x) && (0.0..=135.).contains(y))),
                "Draw a signature on the pad first. Use up to 100 strokes."
            );
            let strokes: Vec<Vec<_>> = strokes
                .into_iter()
                .map(|s| s.into_iter().map(|[x, y]| pos2(x, y)).collect())
                .collect();
            let (drawing, bounds) =
                Drawing::from_strokes(&strokes, width, true).context("Draw a longer signature.")?;
            let area = rectangle(area);
            let page = book.page_mut();
            ensure!(
                area.is_finite()
                    && area.width() >= 0.
                    && area.height() >= 0.
                    && Rect::from_min_size(Pos2::ZERO, page.size)
                        .expand(0.01)
                        .contains_rect(area),
                "Place the signature inside the page."
            );
            let limit = if area.size().min_elem() < 1. {
                vec2(155., 62.)
            } else {
                area.size()
            };
            let size = bounds.size() * (limit.min(page.size) / bounds.size()).min_elem();
            let rect = contain(Rect::from_center_size(area.center(), size), page.size);
            add_mark(page, Mark::new(rect, Content::Ink(drawing), ink(color)?))?;
        }
        Change::EditMark {
            index,
            area,
            color,
            body,
            bold,
            opaque,
            size,
        } => {
            let mark = book
                .page_mut()
                .marks
                .get_mut(index)
                .context("Select a mark.")?;
            mark.rect = rectangle(area);
            match &mut mark.content {
                Content::Text(text) => {
                    ensure!(
                        body.chars().count() <= MAX_TEXT && (5.0..=120.).contains(&size),
                        "Enter up to {MAX_TEXT} characters at 5–120 pt."
                    );
                    *text = Text {
                        body,
                        size,
                        bold,
                        opaque,
                    };
                    mark.color = ink(color)?;
                }
                Content::Ink(drawing) => {
                    ensure!(
                        (0.4..=12.).contains(&size),
                        "Use a stroke width of 0.4–12 pt."
                    );
                    drawing.width = size;
                    mark.color = ink(color)?;
                }
                Content::Check | Content::Cross => mark.color = ink(color)?,
                Content::Redact | Content::Highlight => {}
            }
        }
        Change::DuplicateMark { index } => {
            let page = book.page_mut();
            let mut mark = page.marks.get(index).context("Select a mark.")?.clone();
            mark.rect = contain(mark.rect.translate(vec2(12., 12.)), page.size);
            add_mark(page, mark)?;
        }
        Change::RemoveMark { index } => {
            ensure!(index < book.page().marks.len(), "Select a mark.");
            book.page_mut().marks.remove(index);
        }
        Change::Resize { index, area } => {
            book.page_mut()
                .marks
                .get_mut(index)
                .context("Select a mark.")?
                .rect = rectangle(area);
        }
        Change::RedactMatches {
            query,
            hit,
            expected,
            replacement,
        } => {
            recognition.apply(&mut book, &query, hit, expected, replacement)?;
        }
    }
    book.validate()?;
    Ok(book)
}

impl Document {
    fn open(path: &Path) -> Result<Self> {
        const LIMIT: u64 = 128 << 20;
        ensure!(
            path.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf")),
            "Choose a PDF."
        );
        let file = File::open(path)?;
        ensure!(file.metadata()?.is_file(), "Choose a regular PDF file.");
        let mut bytes = Vec::new();
        file.take(LIMIT + 1).read_to_end(&mut bytes)?;
        ensure!(bytes.len() as u64 <= LIMIT, "Choose a PDF up to 128 MiB.");
        let apartment = Apartment::start()?;
        let parsed = forms::parse(&bytes)?;
        let pdf = Renderer::open(&bytes)?;
        let index = forms::inspect(&parsed, &pdf)?;
        Ok(Self {
            source: std::path::absolute(path)?,
            bytes: Arc::new(bytes),
            pdf,
            fonts: Arc::new(Fonts::load()?),
            history: History::new(Book::new(index.pages)),
            protected: index.protected,
            skipped: index.skipped,
            languages: ocr::languages().unwrap_or_default(),
            recognition: Readings::default(),
            task: None,
            _apartment: apartment,
        })
    }

    fn raster(&self, page: &Page, edge: u32) -> Result<RgbImage> {
        let base = self
            .pdf
            .base(page.source, turned_size(page.size, page.turn), edge)?;
        paint::composite(&self.fonts, page, base)
    }

    fn encode(&self, page: &Page, edge: u32) -> Result<String> {
        let mut encoded = Cursor::new(Vec::new());
        self.raster(page, edge)?
            .write_to(&mut encoded, ImageFormat::Png)?;
        Ok(STANDARD.encode(encoded.into_inner()))
    }

    fn preview(&self, page: &Page) -> Result<String> {
        self.encode(page, 2048)
    }

    fn view(&self, image: String) -> Result<Value> {
        let book = &self.history.book;
        let page = book.page();
        let fields: Vec<_> = page
            .fields
            .iter()
            .map(|f| {
                let spec = match &f.kind {
                    FieldKind::Text { multiline, limit } => {
                        json!({"kind":"text","multiline":multiline,"limit":limit})
                    }
                    FieldKind::Choice(options) => json!({"kind":"choice","options":options}),
                    FieldKind::Button { on, radio } => {
                        json!({"kind":"button","on":on,"radio":radio})
                    }
                };
                json!({"name":f.name,"required":f.required,"value":page.value(f),"spec":spec,
                "area":coordinates(page.field_rect(f))})
            })
            .collect();
        let marks: Vec<_> = page
            .marks
            .iter()
            .map(|m| {
                let style = match &m.content {
                    Content::Text(text) => json!({"text":text.body,"size":text.size,"bold":text.bold,"opaque":text.opaque}),
                    Content::Ink(drawing) => json!({"width":drawing.width}),
                    _ => Value::Null,
                };
                json!({"label":m.content.label(),"area":coordinates(m.rect),"style":style,
                    "color":INKS.iter().position(|ink| ink.1==m.color).unwrap_or(0)})
            })
            .collect();
        let pages: Vec<_> = book.pages.iter().map(|p| {
            json!({"source":p.source,"turn":p.turn,"marks":p.marks.len(),"fields":p.fields.len(),
                "redactions":p.redactions(),"read":self.recognition.get(p).is_some()})
        }).collect();
        let info = json!({
            "path":self.source,"pages":pages,"index":book.index,"width":page.size.x,"height":page.size.y,
            "fields":fields,"marks":marks,"skipped":self.skipped,"redactions":book.redactions(),
            "canForm":book.form_export(self.pdf.count()?, self.protected).is_ok(),
            "dirty":self.history.dirty(),"undo":self.history.can_undo(),"redo":self.history.can_redo(),
            "languages":self.languages,"reading":self.recognition.summary(book),
        });
        Ok(json!({"info":info,"image":image}))
    }

    fn save(&mut self, request: &Value) -> Result<Value> {
        let path = selected_path(request)?;
        ensure!(
            !path.try_exists()?
                && !std::path::absolute(path)?
                    .as_os_str()
                    .eq_ignore_ascii_case(self.source.as_os_str()),
            "Choose a new name. Paper never overwrites files."
        );
        let book = &self.history.book;
        if request["op"] == "save_text" {
            let text = self.recognition.document(book);
            ensure!(!text.trim().is_empty(), "No recognized words to save.");
            output::write_new(
                path,
                "txt",
                |w| Ok(w.write_all(text.as_bytes())?),
                || Ok(()),
            )?;
        } else {
            ensure!(
                request["reviewed"].as_u64() == Some(book.redactions() as u64),
                "Review all redactions first."
            );
            let format = match request["format"].as_str() {
                Some("flat") => {
                    let dpi: u32 = serde_json::from_value(request["dpi"].clone())?;
                    output::Format::Flat(dpi)
                }
                Some("form") => {
                    book.form_export(self.pdf.count()?, self.protected)?;
                    output::Format::Form
                }
                _ => bail!("Choose a PDF format."),
            };
            self.task = Some(Task::save(self, path.to_owned(), format)?);
            if request["background"] == true {
                return Ok(json!({"busy":true}));
            }
            self.finish()?;
        }
        Ok(json!(true))
    }

    fn finish(&mut self) -> Result<Value> {
        match self.task.take().context("No task running.")?.finish()? {
            Outcome::Read(results) => {
                self.recognition.add(results);
                let mut summary = self.recognition.summary(&self.history.book);
                summary["busy"] = json!(false);
                Ok(summary)
            }
            Outcome::Saved => {
                self.history.saved();
                Ok(json!({"busy":false}))
            }
            Outcome::Cancelled => Ok(json!({"busy":false,"cancelled":true})),
        }
    }

    fn handle(&mut self, request: &Value) -> Result<Value> {
        let op = request["op"].as_str().context("Choose an action.")?;
        if let Some(task) = &self.task {
            return match op {
                "cancel" => {
                    task.cancel();
                    Ok(json!(true))
                }
                "progress" if task.done() => self.finish(),
                "progress" => Ok(task.progress()),
                _ => bail!("Wait for the current task or cancel it."),
            };
        }
        let image = match op {
            "save" | "save_text" => return self.save(request),
            "read" => {
                let language = request["language"].as_str().unwrap_or_default().to_owned();
                self.task = Some(Task::read(self, request["all"] == true, language)?);
                return if request["background"] == true {
                    Ok(json!({"busy":true}))
                } else {
                    self.finish()
                };
            }
            "find" => {
                let query = request["query"].as_str().context("Enter a search term.")?;
                let hits = self.recognition.matches(&self.history.book, query)?;
                return Ok(json!(
                    hits.iter()
                        .map(|(index, rect)| json!({"page":index, "area":coordinates(*rect)}))
                        .collect::<Vec<_>>()
                ));
            }
            "fields" => return Ok(field_index(&self.history.book)),
            "thumbnail" => {
                let index: usize = serde_json::from_value(request["index"].clone())?;
                let page = self
                    .history
                    .book
                    .pages
                    .get(index)
                    .context("Choose an existing page.")?;
                return Ok(json!(self.encode(page, 166)?));
            }
            "go" => {
                let index: usize = serde_json::from_value(request["index"].clone())?;
                let page = self
                    .history
                    .book
                    .pages
                    .get(index)
                    .context("Choose an existing page.")?;
                let image = self.preview(page)?;
                self.history.book.index = index;
                image
            }
            "undo" | "redo" => {
                let undo = op == "undo";
                if undo {
                    ensure!(self.history.can_undo(), "Nothing to undo.");
                    self.history.undo();
                } else {
                    ensure!(self.history.can_redo(), "Nothing to redo.");
                    self.history.redo();
                }
                self.preview(self.history.book.page()).inspect_err(|_| {
                    if undo {
                        self.history.redo()
                    } else {
                        self.history.undo()
                    }
                })?
            }
            _ => {
                let next = changed(
                    &self.history.book,
                    serde_json::from_value(request.clone())?,
                    &self.recognition,
                )?;
                let image = self.preview(next.page())?;
                self.history.change(None, |book| *book = next);
                image
            }
        };
        self.recognition.retain(&self.history.book);
        self.view(image)
    }
}

fn selected_path(request: &Value) -> Result<&Path> {
    let path = Path::new(request["path"].as_str().context("Choose a file.")?);
    ensure!(crate::store::local(path), "Choose a local file.");
    Ok(path)
}

impl Engine {
    pub fn handle(&mut self, request: &Value) -> Result<Value> {
        if self.document.as_ref().is_some_and(|d| d.task.is_some()) {
            ensure!(
                matches!(request["op"].as_str(), Some("progress" | "cancel")),
                "Finish or cancel the active task first."
            );
        }
        match request["op"].as_str() {
            Some("open") => {
                let path = if let Some(paths) = request.get("paths") {
                    let paths = paths.as_array().context("Choose one PDF.")?;
                    ensure!(paths.len() == 1, "Open one local PDF at a time.");
                    let path = Path::new(paths[0].as_str().context("Choose one PDF.")?);
                    ensure!(crate::store::local(path), "Choose a local PDF.");
                    path
                } else {
                    selected_path(request)?
                };
                let document = Document::open(path)?;
                let view = document.view(document.preview(document.history.book.page())?)?;
                self.document = Some(document);
                Ok(view)
            }
            Some("close") => {
                self.document = None;
                Ok(Value::Null)
            }
            _ => self
                .document
                .as_mut()
                .context("Open a PDF first.")?
                .handle(request),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use paper_pdf::forms::Field;

    fn blank() -> Book {
        Book::new(vec![Arc::new(Page::blank(vec2(200., 300.)))])
    }

    fn edit(book: &Book, action: Change) -> Result<Book> {
        changed(book, action, &Readings::default())
    }

    #[test]
    fn linked_fields_obey_limits_and_reset_on_duplicates() -> Result<()> {
        let mut book = blank();
        book.page_mut().fields = Arc::from([Field {
            id: (1, 0),
            widget: (2, 0),
            name: "Order".into(),
            required: false,
            value: "A".into(),
            kind: FieldKind::Text {
                multiline: false,
                limit: 2,
            },
            rect: rectangle([10., 20., 30., 10.]),
            turn: 0,
            font_size: 12.,
        }]);
        let duplicate = edit(&book, Change::Duplicate)?;
        let set = |value| Change::Field { index: 0, value };
        assert!(edit(&duplicate, set(Some("ABC".into()))).is_err());
        let edited = edit(&duplicate, set(Some("BC".into())))?;
        for page in &edited.pages {
            assert_eq!(page.value(&page.fields[0]), "BC");
        }
        assert_eq!(field_index(&edited)[0]["edited"], true);
        assert_eq!(field_index(&edited)[1]["edited"], true);
        let reset = edit(&edited, set(None))?;
        assert!(reset.pages.iter().all(|p| p.updates.is_empty()));
        assert_eq!(field_index(&reset)[0]["edited"], false);
        Ok(())
    }

    #[test]
    fn multiline_value_survives_rotation_and_reordered_field_navigation() -> Result<()> {
        let mut book = blank();
        book.page_mut().fields = Arc::from([Field {
            id: (5, 0),
            widget: (6, 0),
            name: "Address".into(),
            required: false,
            value: String::new(),
            kind: FieldKind::Text {
                multiline: true,
                limit: 32,
            },
            rect: rectangle([10., 25., 140., 32.]),
            turn: 0,
            font_size: 12.,
        }]);
        let value = "Line one\nLine two";
        let entered = edit(
            &book,
            Change::Field {
                index: 0,
                value: Some(value.into()),
            },
        )?;
        let turned = edit(&entered, Change::Rotate { clockwise: true })?;
        let with_blank = edit(&turned, Change::Blank { paper: None })?;
        let reordered = edit(&with_blank, Change::Reverse)?;
        let field = &field_index(&reordered)[0];
        assert_eq!(field["kind"], "Multiline text");
        assert_eq!(field["page"], 1);
        assert_eq!(field["edited"], true);
        let page = &reordered.pages[1];
        assert_eq!(page.value(&page.fields[0]), value);
        Ok(())
    }

    #[test]
    fn mask_rotates_with_sheet_and_prevents_interactive_export() -> Result<()> {
        let mut book = blank();
        book.page_mut().source = Some(0);
        book.page_mut().updates.insert((3, 0), "X".into());
        assert!(book.form_export(1, false).is_ok());
        let change = serde_json::from_value(json!({"op":"place","kind":"redact",
            "area":[5,10,50,20],"size":12,"body":"","bold":false,"color":0}))?;
        let masked = edit(&book, change)?;
        assert!(masked.form_export(1, false).is_err());
        let rotated = edit(&masked, Change::Rotate { clockwise: true })?;
        assert_eq!(
            coordinates(rotated.page().marks[0].rect),
            [270., 5., 20., 50.]
        );
        let invalid = Change::Resize {
            index: 0,
            area: [0., 0., 301., 200.],
        };
        assert!(edit(&rotated, invalid).is_err());
        assert_eq!(rotated.redactions(), 1);
        assert_eq!(book.redactions(), 0);
        Ok(())
    }

    fn read(text: &str) -> ocr::Readout {
        ocr::Readout {
            language: "en".to_owned(),
            lines: vec![ocr::Line {
                text: text.into(),
                words: vec![ocr::Word {
                    text: text.into(),
                    bounds: rectangle([0., 30., 80., 16.]),
                }],
            }],
        }
    }

    #[test]
    fn ocr_masks_whole_words_then_requires_fresh_results() -> Result<()> {
        let book = blank();
        let mut readings = Readings::default();
        readings.add(vec![(book.page().clone(), read("Invoice"))]);
        let mask = || Change::RedactMatches {
            query: "voic".into(),
            hit: None,
            expected: Some(1),
            replacement: None,
        };
        let result = changed(&book, mask(), &readings)?;
        assert_eq!(
            coordinates(result.page().marks[0].rect),
            [0., 28., 82., 20.]
        );
        readings.retain(&result);
        assert!(changed(&result, mask(), &readings).is_err());
        assert!(readings.document(&book).is_empty());
        Ok(())
    }

    #[test]
    fn ordered_ocr_reuses_only_unmodified_revisions_and_masks_all_atomically() -> Result<()> {
        let mut book = edit(
            &blank(),
            Change::Blank {
                paper: Some("US Letter".into()),
            },
        )?;
        let mut readings = Readings::default();
        readings.add(vec![
            (book.pages[0].clone(), read("invoice")),
            (book.pages[1].clone(), read("Invoice")),
        ]);
        book.move_to(0);
        assert_eq!(readings.document(&book), "Invoice\r\n\u{c}\r\ninvoice");
        let action = |hit, expected, replacement| Change::RedactMatches {
            query: "VOIC".into(),
            hit,
            expected: Some(expected),
            replacement,
        };
        assert!(changed(&book, action(None, 1, None), &readings).is_err());
        let corrected = changed(&book, action(Some(1), 2, Some("Order".into())), &readings)?;
        assert_eq!(corrected.index, 1);
        assert_eq!(readings.document(&corrected), "Invoice");
        assert!(
            matches!(&corrected.page().marks[0].content,Content::Text(t) if t.opaque && t.body=="Order")
        );
        let masked = changed(&book, action(None, 2, None), &readings)?;
        assert_eq!(masked.redactions(), 2);
        assert_eq!(book.redactions(), 0);
        assert!(readings.document(&masked).is_empty());
        Ok(())
    }

    #[test]
    fn signature_is_one_reusable_mark_fitted_to_the_page() -> Result<()> {
        let sign = |x| Change::Sign {
            strokes: vec![vec![[0., 20.], [60., 4.]], vec![[x, 1.], [72., 24.]]],
            area: [199., 299., 0., 0.],
            color: 1,
            width: 2.,
        };
        assert!(edit(&blank(), sign(500.)).is_err());
        let signed = edit(&blank(), sign(66.))?;
        let mark = &signed.page().marks[0];
        assert!(matches!(&mark.content,Content::Ink(d) if d.signature && d.paths.len()==2));
        assert!((mark.rect.aspect_ratio() - 76. / 27.).abs() < 0.001);
        let twice = edit(&signed, Change::DuplicateMark { index: 0 })?;
        assert_eq!(twice.page().marks.len(), 2);
        let styled = edit(
            &twice,
            Change::EditMark {
                index: 1,
                area: [0., 0., 80., 30.],
                color: 2,
                body: String::new(),
                bold: false,
                opaque: false,
                size: 3.,
            },
        )?;
        assert_eq!(styled.page().marks[0].color, INKS[1].1);
        assert_eq!(styled.page().marks[1].color, INKS[2].1);
        Ok(())
    }
}

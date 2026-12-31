use crate::model::{MAX_PAGES, MAX_TEXT, Page, turned, turned_size};
use crate::render::Renderer;
use anyhow::{Context, Result, bail, ensure};
use lopdf::{Dictionary, Document, LoadOptions, Object, ObjectId, decode_text_string};
use pulse_ui::egui::{Rect, Vec2, pos2};
use std::sync::Arc;

pub enum FieldKind {
    Text { multiline: bool, limit: usize },
    Button { on: String, radio: bool },
    Choice(Vec<(String, String)>),
}

pub struct Field {
    pub id: ObjectId,
    pub widget: ObjectId,
    pub name: String,
    pub kind: FieldKind,
    pub value: String,
    pub required: bool,
    pub rect: Rect,
    pub turn: u8,
    pub font_size: f32,
}

impl Field {
    pub fn label<'a>(&'a self, value: &'a str) -> &'a str {
        match &self.kind {
            FieldKind::Button { on, .. } => {
                if value == on {
                    "Selected"
                } else {
                    "Off"
                }
            }
            FieldKind::Choice(options) => options
                .iter()
                .find(|(key, _)| key == value)
                .map_or(value, |(_, name)| name),
            _ => value,
        }
    }
}

pub struct Index {
    pub pages: Vec<Arc<Page>>,
    pub skipped: usize,
    pub protected: bool,
}

pub fn parse(bytes: &[u8]) -> Result<Document> {
    let options = LoadOptions::with_max_decompressed_size(64 << 20);
    let doc = Document::load_mem_with_options(bytes, options)
        .context("Could not read the PDF. Try exporting it from the source app first")?;
    ensure!(
        !doc.trailer.has(b"Encrypt") && !doc.is_encrypted() && !doc.was_encrypted(),
        "Open an unencrypted PDF."
    );
    Ok(doc)
}

pub fn protected(doc: &Document) -> bool {
    doc.catalog()
        .and_then(|d| d.get_deref(b"AcroForm", doc))
        .and_then(Object::as_dict)
        .is_ok_and(|d| d.has(b"XFA"))
        || doc.objects.values().any(|o| {
            o.as_dict()
                .is_ok_and(|d| d.has(b"ByteRange") && d.has(b"Contents"))
        })
}

fn inherited<'a>(doc: &'a Document, mut id: ObjectId, key: &[u8]) -> Option<&'a Object> {
    for _ in 0..64 {
        let dict = doc.get_dictionary(id).ok()?;
        if let Ok(value) = dict.get_deref(key, doc) {
            return Some(value);
        }
        id = dict.get(b"Parent").ok()?.as_reference().ok()?;
    }
    None
}

fn bounds(doc: &Document, object: &Object) -> Result<Rect> {
    let items = object.as_array()?;
    ensure!(items.len() == 4, "Invalid PDF rectangle");
    let mut v = [0.; 4];
    for (n, item) in v.iter_mut().zip(items) {
        *n = doc.dereference(item)?.1.as_float()?;
        ensure!(n.is_finite(), "Invalid coordinate");
    }
    Ok(Rect::from_two_pos(pos2(v[0], v[1]), pos2(v[2], v[3])))
}

fn string(obj: &Object) -> Result<String> {
    let text = match obj {
        Object::Name(bytes) => std::str::from_utf8(bytes)?.to_owned(),
        _ => decode_text_string(obj)?,
    };
    ensure!(text.chars().count() <= MAX_TEXT, "Field too large");
    Ok(text.replace("\r\n", "\n").replace('\r', "\n"))
}

struct Projection {
    crop: Rect,
    size: Vec2,
    turn: u8,
}

impl Projection {
    fn new(doc: &Document, page: ObjectId, display: Vec2) -> Result<Self> {
        let media = bounds(
            doc,
            inherited(doc, page, b"MediaBox").context("No media box")?,
        )?;
        let crop = match inherited(doc, page, b"CropBox") {
            Some(crop) => bounds(doc, crop)?.intersect(media),
            None => media,
        };
        ensure!(crop.is_positive(), "Invalid crop box");
        let rotation = inherited(doc, page, b"Rotate")
            .map(Object::as_i64)
            .transpose()?
            .unwrap_or_default();
        ensure!(rotation % 90 == 0, "Unsupported rotation");
        let turn = (rotation.rem_euclid(360) / 90) as u8;
        let size = turned_size(display, turn);
        Ok(Self { crop, size, turn })
    }

    fn map(&self, rect: Rect) -> Result<Rect> {
        let clipped = rect.intersect(self.crop);
        ensure!(clipped.is_positive(), "Widget outside crop box");
        let scale = self.size / self.crop.size();
        let to_page = |p: pulse_ui::egui::Pos2| {
            pos2(
                (p.x - self.crop.min.x) * scale.x,
                (self.crop.max.y - p.y) * scale.y,
            )
        };
        Ok(turned(
            Rect::from_two_pos(to_page(clipped.min), to_page(clipped.max)),
            self.size,
            self.turn,
        ))
    }
}

fn read_field(
    doc: &Document,
    widget: ObjectId,
    dict: &Dictionary,
    projection: &Projection,
) -> Result<Field> {
    let get = |key: &[u8]| inherited(doc, widget, key);
    let flags = get(b"Ff").and_then(|o| o.as_i64().ok()).unwrap_or(0);
    ensure!(flags & 1 == 0, "Read-only field");
    let id = if dict.has(b"T") || !dict.has(b"Parent") {
        widget
    } else {
        dict.get(b"Parent")?.as_reference()?
    };
    let name = get(b"TU")
        .or_else(|| get(b"T"))
        .map(string)
        .transpose()?
        .filter(|name| !name.trim().is_empty())
        .unwrap_or_else(|| format!("Field {}", widget.0));
    let kind = match get(b"FT").context("Missing field type")?.as_name()? {
        b"Tx" if flags & ((1 << 13) | (1 << 20)) == 0 => FieldKind::Text {
            multiline: flags & (1 << 12) != 0,
            limit: get(b"MaxLen")
                .and_then(|o| o.as_i64().ok())
                .filter(|n| *n > 0)
                .map_or(MAX_TEXT, |n| (n as usize).min(MAX_TEXT)),
        },
        b"Btn" if flags & (1 << 16) == 0 => {
            let radio = flags & (1 << 15) != 0;
            let on = dict
                .get_deref(b"AP", doc)
                .and_then(Object::as_dict)
                .and_then(|d| d.get_deref(b"N", doc))
                .and_then(Object::as_dict)
                .ok()
                .and_then(|states| states.iter().find(|(k, _)| *k != b"Off"))
                .map(|(k, _)| std::str::from_utf8(k))
                .transpose()?;
            ensure!(!radio || on.is_some(), "Missing radio button state");
            FieldKind::Button {
                on: on.unwrap_or("Yes").to_owned(),
                radio,
            }
        }
        b"Ch" if flags & (1 << 21) == 0 => {
            let entries = get(b"Opt").context("Missing choices")?.as_array()?;
            ensure!((1..=512).contains(&entries.len()), "Unsupported choices");
            let mut choices = Vec::new();
            for entry in entries {
                let entry = doc.dereference(entry)?.1;
                choices.push(match entry {
                    Object::Array(pair) if pair.len() == 2 => {
                        (string(&pair[0])?, string(&pair[1])?)
                    }
                    _ => {
                        let text = string(entry)?;
                        (text.clone(), text)
                    }
                });
            }
            FieldKind::Choice(choices)
        }
        _ => bail!("Unsupported form field"),
    };
    let value = get(b"V")
        .or_else(|| dict.get(b"AS").ok())
        .map(string)
        .transpose()?
        .unwrap_or_default();
    let rect = projection.map(bounds(doc, dict.get_deref(b"Rect", doc)?)?)?;
    let font_size = get(b"DA")
        .and_then(|o| o.as_str().ok())
        .and_then(|data| std::str::from_utf8(data).ok())
        .and_then(|desc| desc.split_once("Tf"))
        .and_then(|(before, _)| before.split_whitespace().next_back())
        .and_then(|size| size.parse::<f32>().ok())
        .filter(|size| (4.0..=96.).contains(size))
        .unwrap_or(13.);
    Ok(Field {
        id,
        widget,
        name,
        kind,
        value,
        required: flags & 2 != 0,
        rect,
        turn: projection.turn,
        font_size,
    })
}

pub fn inspect(doc: &Document, pdf: &Renderer) -> Result<Index> {
    let ids: Vec<_> = doc.page_iter().take(MAX_PAGES + 1).collect();
    ensure!(
        (1..=MAX_PAGES).contains(&ids.len()),
        "Choose a PDF with 1–{MAX_PAGES} pages."
    );
    ensure!(
        ids.len() == pdf.count()?,
        "Inconsistent PDF page counts. Re-export this PDF first."
    );
    let mut pages = Vec::with_capacity(ids.len());
    let mut skipped = 0;
    let mut total = 0;
    for (index, id) in ids.into_iter().enumerate() {
        let size = pdf.points(index)?;
        let mut page = Page::blank(size);
        page.source = Some(index);
        let projection = Projection::new(doc, id, size);
        let mut fields = Vec::new();
        if let Ok(annotations) = doc
            .get_dictionary(id)?
            .get_deref(b"Annots", doc)
            .and_then(Object::as_array)
        {
            for item in annotations {
                let Ok((widget, obj)) = doc.dereference(item) else {
                    continue;
                };
                let Ok(dict) = obj.as_dict() else { continue };
                if dict.get(b"Subtype").and_then(Object::as_name).ok() != Some(b"Widget")
                    || dict.get(b"F").and_then(Object::as_i64).unwrap_or(0) & 35 != 0
                {
                    continue;
                }
                total += 1;
                ensure!(total <= 5_000, "This PDF exceeds the 5,000 widget limit.");
                if let (Some(widget), Ok(projection)) = (widget, &projection)
                    && let Ok(field) = read_field(doc, widget, dict, projection)
                {
                    fields.push(field);
                } else {
                    skipped += 1;
                }
            }
        }
        page.fields = fields.into();
        pages.push(Arc::new(page));
    }
    Ok(Index {
        pages,
        skipped,
        protected: protected(doc),
    })
}

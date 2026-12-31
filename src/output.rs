use crate::{
    forms::{self, Field, FieldKind},
    model::{Book, turned_size},
    paint::{self, Fonts},
    render::Renderer,
};
use anyhow::{Context, Result, ensure};
use flate2::{Compression, write::ZlibEncoder};
use image::RgbImage;
use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use std::{
    io::{BufWriter, Write},
    path::Path,
};
use tempfile::NamedTempFile;

#[derive(Clone, Copy, PartialEq)]
pub enum Format {
    Flat(u32),
    Form,
}

fn picture(doc: &mut Document, image: &RgbImage, budget: &mut usize) -> Result<ObjectId> {
    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(image.as_raw())?;
    let bytes = encoder.finish()?;
    *budget = budget
        .checked_sub(bytes.len())
        .context("Output exceeds 384 MiB. Try fewer pages or lower resolution.")?;
    let dict = dictionary! {
        "Type"=>"XObject", "Subtype"=>"Image", "Width"=>image.width(), "Height"=>image.height(),
        "BitsPerComponent"=>8, "ColorSpace"=>"DeviceRGB", "Filter"=>"FlateDecode",
        "Interpolate"=>false,
    };
    Ok(doc.add_object(Stream::new(dict, bytes)))
}

fn commands(w: f32, h: f32) -> Vec<u8> {
    format!("q {w:.6} 0 0 {h:.6} 0 0 cm /Picture Do Q\n").into_bytes()
}

fn rect(w: f32, h: f32) -> Vec<Object> {
    vec![0.into(), 0.into(), w.into(), h.into()]
}

// This writer has no access to source PDF bytes or OCR. Every output object is
// created from scratch; the only page payload is the final, masked RGB image.
pub fn flat(
    pdf: &Renderer,
    fonts: &Fonts,
    book: &Book,
    dpi: u32,
    mut progress: impl FnMut(usize) -> Result<()>,
) -> Result<Document> {
    book.validate()?;
    ensure!((72..=300).contains(&dpi), "Unsupported resolution");
    let mut doc = Document::with_version("1.7");
    let parent = doc.new_object_id();
    let mut kids: Vec<Object> = Vec::new();
    let mut budget = 384 << 20;
    for (i, page) in book.pages.iter().enumerate() {
        progress(i)?;
        let size = page.size;
        let edge = (size.max_elem() * dpi as f32 / 72.)
            .round()
            .clamp(64., 4096.) as u32;
        let base = pdf
            .base(page.source, turned_size(size, page.turn), edge)
            .with_context(|| format!("Cannot render page {}", i + 1))?;
        let image = paint::composite(fonts, page, base)?;
        let image = picture(&mut doc, &image, &mut budget)?;
        let content = doc.add_object(Stream::new(dictionary! {}, commands(size.x, size.y)));
        kids.push(
            doc.add_object(dictionary! {
                "Type"=>"Page", "Parent"=>parent, "MediaBox"=>rect(size.x, size.y),
                "Resources"=>dictionary! { "XObject"=>dictionary! { "Picture"=>image } },
                "Contents"=>content,
            })
            .into(),
        );
    }
    doc.set_object(
        parent,
        dictionary! {
            "Type"=>"Pages", "Count"=>kids.len() as i64, "Kids"=>kids,
        },
    );
    let root = doc.add_object(dictionary! { "Type"=>"Catalog", "Pages"=>parent });
    doc.trailer.set("Root", root);
    Ok(doc)
}

fn appearance(
    doc: &mut Document,
    fonts: &Fonts,
    field: &Field,
    value: &str,
    budget: &mut usize,
) -> Result<ObjectId> {
    let image = picture(doc, &paint::appearance(fonts, field, value)?, budget)?;
    let size = turned_size(field.rect.size(), field.turn);
    let dict = dictionary! {
        "Type"=>"XObject", "Subtype"=>"Form", "FormType"=>1, "BBox"=>rect(size.x, size.y),
        "Resources"=>dictionary! { "XObject"=>dictionary! { "Picture"=>image } },
    };
    Ok(doc.add_object(Stream::new(dict, commands(size.x, size.y))))
}

pub fn interactive(
    source: &[u8],
    fonts: &Fonts,
    book: &Book,
    mut progress: impl FnMut(usize) -> Result<()>,
) -> Result<Document> {
    book.validate()?;
    let mut doc = forms::parse(source)?;
    book.form_export(doc.page_iter().count(), forms::protected(&doc))?;
    let mut budget = 384 << 20;
    for (i, page) in book.pages.iter().enumerate() {
        progress(i)?;
        for field in page.fields.iter() {
            let Some(value) = page.updates.get(&field.id) else {
                continue;
            };
            let mut normal = |v: &str| appearance(&mut doc, fonts, field, v, &mut budget);
            let (appearance, typed) = match &field.kind {
                FieldKind::Button { on, .. } => {
                    let mut states = Dictionary::new();
                    states.set("Off", normal("Off")?);
                    states.set(on.as_bytes(), normal(on)?);
                    let state = if value == on { on.as_str() } else { "Off" };
                    doc.get_dictionary_mut(field.widget)?
                        .set("AS", Object::Name(state.as_bytes().to_vec()));
                    (
                        Object::Dictionary(states),
                        Object::Name(value.as_bytes().to_vec()),
                    )
                }
                _ => (Object::Reference(normal(value)?), lopdf::text_string(value)),
            };
            doc.get_dictionary_mut(field.widget)?
                .set("AP", dictionary! { "N"=>appearance });
            let parent = doc.get_dictionary_mut(field.id)?;
            parent.set("V", typed);
            parent.remove(b"RV");
            if let FieldKind::Choice(options) = &field.kind {
                parent.remove(b"I");
                if let Some(index) = options.iter().position(|(key, _)| key == value) {
                    parent.set("I", vec![Object::Integer(index as i64)]);
                }
            }
        }
    }
    Ok(doc)
}

pub fn write_new(
    path: &Path,
    extension: &str,
    write: impl FnOnce(&mut BufWriter<&mut std::fs::File>) -> Result<()>,
    check: impl FnOnce() -> Result<()>,
) -> Result<()> {
    ensure!(
        path.extension()
            .is_some_and(|s| s.eq_ignore_ascii_case(extension)),
        "Choose a .{extension} file."
    );
    ensure!(
        !path.try_exists()?,
        "Choose a new name. Paper never overwrites files."
    );
    let mut file = NamedTempFile::new_in(path.parent().context("Select an output folder")?)?;
    {
        let mut buffer = BufWriter::new(file.as_file_mut());
        write(&mut buffer)?;
        buffer.flush()?;
    }
    file.as_file().sync_all()?;
    check()?;
    file.persist_noclobber(path)
        .map_err(|e| e.error)
        .with_context(|| {
            format!(
                "Cannot create {}. Choose a new name or folder.",
                path.display()
            )
        })?;
    Ok(())
}

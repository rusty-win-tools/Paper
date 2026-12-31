use crate::{
    forms,
    model::{Book, Content, Drawing, Edit, History, Mark, Page, Text, turned},
    ocr, output,
    paint::{self, Fonts},
    render::{Apartment, Renderer},
};
use anyhow::{Result, bail};
use image::{Rgb, RgbImage};
use lopdf::{Document, Object, Stream, dictionary};
use pulse_ui::egui::{Pos2, Rect, pos2, vec2};
use std::{fs, io::Write, path::PathBuf, sync::Arc};

fn coordinates(values: [i32; 4]) -> Vec<Object> {
    values.map(Object::from).to_vec()
}

fn serialize(mut doc: Document) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    doc.save_to(&mut data)?;
    Ok(data)
}

// Deliberately include material that should never cross the flat export boundary:
// text operators, a hidden annotation, metadata, an attachment and repeated widgets.
pub(super) fn fixture() -> Result<Vec<u8>> {
    let mut pdf = Document::with_version("1.7");
    let tree = pdf.new_object_id();
    let font = pdf.add_object(dictionary! {
        "Type"=>"Font", "Subtype"=>"Type1", "BaseFont"=>"Helvetica",
    });
    let resources = dictionary! { "Font"=>dictionary! { "F1"=>font } };
    let text = pdf.new_object_id();
    let w1 = pdf.add_object(dictionary! {
        "Type"=>"Annot", "Subtype"=>"Widget", "Parent"=>text,
        "Rect"=>coordinates([30,260,230,290]),
    });
    let w2 = pdf.add_object(dictionary! {
        "Type"=>"Annot", "Subtype"=>"Widget", "Parent"=>text,
        "Rect"=>coordinates([30,260,230,290]),
    });
    pdf.set_object(text, dictionary! {
        "FT"=>"Tx", "T"=>lopdf::text_string("Customer"), "V"=>lopdf::text_string("ORIGINAL_VALUE"),
        "Kids"=>vec![Object::Reference(w1), w2.into()], "MaxLen"=>44, "Ff"=>2,
        "DA"=>Object::string_literal("/F1 12 Tf 0 g"),
    });
    let button_appearance = pdf.add_object(Stream::new(
        dictionary! {
            "Type"=>"XObject", "Subtype"=>"Form", "BBox"=>coordinates([0,0,15,15]),
        },
        Vec::new(),
    ));
    let button = pdf.add_object(dictionary! {
        "Type"=>"Annot", "Subtype"=>"Widget", "FT"=>"Btn",
        "T"=>lopdf::text_string("Accept"), "V"=>"Off", "AS"=>"Off",
        "Rect"=>coordinates([32,212,47,227]),
        "AP"=>dictionary! { "N"=>dictionary! { "Off"=>button_appearance, "Accepted"=>button_appearance }},
    });
    let choice = pdf.add_object(dictionary! {
        "Type"=>"Annot", "Subtype"=>"Widget", "FT"=>"Ch", "T"=>lopdf::text_string("Language"),
        "Rect"=>coordinates([30,150,230,180]), "Ff"=>131072,
        "Opt"=>vec![
            Object::Array(vec![lopdf::text_string("FR"), lopdf::text_string("French")]),
            Object::Array(vec![lopdf::text_string("EN"), lopdf::text_string("English")]),
        ],
    });
    let note = pdf.add_object(dictionary! {
        "Type"=>"Annot", "Subtype"=>"Text", "Contents"=>Object::string_literal("PRIVATE_NOTE"),
        "Rect"=>coordinates([15,20,30,35]), "F"=>2,
    });
    let content = pdf.add_object(Stream::new(dictionary! {}, b"1 0 0 rg 30 390 150 35 re f\n0 g BT /F1 12 Tf 40 405 Td (SYNTHETIC_SECRET) Tj ET\n0 0 1 rg 260 110 40 35 re f\n".to_vec()));
    let p1 = pdf.add_object(dictionary! {
        "Type"=>"Page", "Parent"=>tree, "Contents"=>content,
        "Annots"=>vec![Object::Reference(w1), button.into(), choice.into(), note.into()],
    });
    let content = pdf.add_object(Stream::new(
        dictionary! {},
        b"0 1 0 rg 50 40 120 50 re f\n".to_vec(),
    ));
    let annotations = pdf.add_object(vec![Object::Reference(w2)]);
    let p2 = pdf.add_object(dictionary! {
        "Type"=>"Page", "Parent"=>tree, "Contents"=>content, "Annots"=>annotations, "Rotate"=>90,
    });
    pdf.set_object(
        tree,
        dictionary! {
            "Type"=>"Pages", "Kids"=>vec![Object::Reference(p1), p2.into()], "Count"=>2,
            "MediaBox"=>coordinates([0,0,360,480]), "CropBox"=>coordinates([10,20,350,460]),
            "Resources"=>resources.clone(),
        },
    );
    let acro = pdf.add_object(dictionary! {
        "Fields"=>vec![Object::Reference(text), button.into(), choice.into()],
        "DR"=>resources, "DA"=>Object::string_literal("/F1 12 Tf 0 g"),
    });
    let attachment = pdf.add_object(Stream::new(
        dictionary! {
            "Type"=>"EmbeddedFile",
        },
        b"PRIVATE_FILE".to_vec(),
    ));
    let specification = pdf.add_object(dictionary! {
        "Type"=>"Filespec", "F"=>Object::string_literal("sample.txt"), "EF"=>dictionary!{"F"=>attachment},
    });
    let root = pdf.add_object(dictionary! {
        "Type"=>"Catalog", "Pages"=>tree, "AcroForm"=>acro,
        "Names"=>dictionary!{ "EmbeddedFiles"=>dictionary!{ "Names"=>vec![Object::string_literal("sample"), specification.into()] }},
    });
    let info =
        pdf.add_object(dictionary! { "Subject"=>Object::string_literal("PRIVATE_METADATA") });
    pdf.trailer.set("Root", root);
    pdf.trailer.set("Info", info);
    serialize(pdf)
}

pub(super) fn image(doc: &Document, n: u32) -> Result<RgbImage> {
    let page = doc.get_dictionary(doc.get_pages()[&n])?;
    let pictures = page
        .get_deref(b"Resources", doc)?
        .as_dict()?
        .get_deref(b"XObject", doc)?
        .as_dict()?;
    assert_eq!(pictures.len(), 1);
    let stream = pictures.get_deref(b"Picture", doc)?.as_stream()?;
    let width = stream.dict.get(b"Width")?.as_i64()? as u32;
    let height = stream.dict.get(b"Height")?.as_i64()? as u32;
    assert_eq!(stream.dict.get(b"Filter")?.as_name()?, b"FlateDecode");
    Ok(RgbImage::from_raw(width, height, stream.get_plain_content()?).unwrap())
}

#[test]
fn redacted_export_rebuilds_every_page_using_only_final_pixels() -> Result<()> {
    let _apartment = Apartment::start()?;
    let fonts = Fonts::load()?;
    let source = fixture()?;
    let pdf = Renderer::open(&source)?;
    let mut book = Book::new(forms::inspect(&forms::parse(&source)?, &pdf)?.pages);
    assert!((book.page().size - vec2(340., 440.)).length() < 0.5);
    assert_eq!(pdf.page(0, 440)?.get_pixel(25, 42).0, [255, 0, 0]);
    let field = book.page().fields[0].id;
    book.set_field(field, "NEW_VALUE");
    let mask = Rect::from_min_max(pos2(18.6, 33.6), pos2(173.1, 72.1));
    book.page_mut()
        .marks
        .push(Mark::new(mask, Content::Redact, [0; 3]));
    assert!(output::interactive(&source, &fonts, &book, |_| Ok(())).is_err());
    book.page_mut()
        .marks
        .push(Mark::new(mask, Content::Highlight, [255; 3]));
    book.page_mut().rotate(1);
    let mut visited = Vec::new();
    let data = serialize(output::flat(&pdf, &fonts, &book, 72, |i| {
        visited.push(i);
        Ok(())
    })?)?;
    assert_eq!(visited, vec![0, 1]);
    let doc = Document::load_mem(&data)?;
    for marker in [
        "SYNTHETIC_SECRET",
        "PRIVATE_",
        "ORIGINAL_VALUE",
        "NEW_VALUE",
    ] {
        assert!(
            !data
                .windows(marker.len())
                .any(|chunk| chunk == marker.as_bytes())
        );
    }
    assert!(!doc.trailer.has(b"Info") && !doc.trailer.has(b"Prev"));
    assert_eq!(doc.catalog()?.len(), 2);
    for id in doc.get_pages().values() {
        assert!(!doc.get_dictionary(*id)?.has(b"Annots"));
        let content = String::from_utf8(doc.get_page_content(*id))?;
        assert!(content.contains("/Picture Do") && !content.contains("BT"));
    }
    let first = image(&doc, 1)?;
    assert_eq!(first.dimensions(), (440, 340));
    for x in 367..407 {
        for y in 18..174 {
            assert_eq!(first.get_pixel(x, y).0, [0; 3], "{x},{y}");
        }
    }
    assert_eq!(first.get_pixel(100, 265).0, [0, 0, 255]);
    assert_eq!(image(&doc, 2)?.get_pixel(35, 75).0, [0, 255, 0]);
    let reopened = Renderer::open(&data)?;
    assert_eq!(reopened.count()?, 2);
    assert_eq!(reopened.page(0, 440)?.get_pixel(380, 60).0, [0; 3]);
    Ok(())
}

#[test]
fn interactive_form_roundtrip_updates_repeated_fields_buttons_and_choices() -> Result<()> {
    let _apartment = Apartment::start()?;
    let bytes = fixture()?;
    let source = forms::parse(&bytes)?;
    let renderer = Renderer::open(&bytes)?;
    let index = forms::inspect(&source, &renderer)?;
    assert_eq!(index.skipped, 0);
    let mut book = Book::new(index.pages);
    assert_eq!(book.page().fields.len(), 3);
    let fields = book.page().fields.clone();
    assert!(fields[0].required);
    assert!((fields[0].rect.min - pos2(20., 170.)).length() < 0.5);
    assert!((book.pages[1].fields[0].rect.min - pos2(240., 20.)).length() < 0.5);
    for (field, value) in fields.iter().zip(["Ana Pérez", "Accepted", "EN"]) {
        book.set_field(field.id, value);
    }
    assert_eq!(book.pages[1].value(&book.pages[1].fields[0]), "Ana Pérez");
    let fonts = Fonts::load()?;
    let bytes = serialize(output::interactive(&bytes, &fonts, &book, |_| Ok(()))?)?;
    let updated = forms::parse(&bytes)?;
    let reopened = Renderer::open(&bytes)?;
    let pages = forms::inspect(&updated, &reopened)?.pages;
    assert_eq!(pages[1].fields[0].value, "Ana Pérez");
    assert_eq!(
        updated
            .get_dictionary(fields[1].id)?
            .get(b"AS")?
            .as_name()?,
        b"Accepted"
    );
    assert_eq!(
        pages[0].fields[2].label(&pages[0].fields[2].value),
        "English"
    );
    assert_eq!(
        updated
            .get_dictionary(fields[2].id)?
            .get(b"I")?
            .as_array()?[0]
            .as_i64()?,
        1
    );
    for page in pages {
        let appearance = updated
            .get_dictionary(page.fields[0].widget)?
            .get(b"AP")?
            .as_dict()?
            .get_deref(b"N", &updated)?
            .as_stream()?;
        assert!(appearance.dict.has(b"Resources"));
    }
    assert_eq!(
        source.get_page_content(source.get_pages()[&1]),
        updated.get_page_content(updated.get_pages()[&1])
    );
    Ok(())
}

#[test]
fn page_plan_export_preserves_order_and_rejects_cancelled_or_invalid_edits() -> Result<()> {
    let _apartment = Apartment::start()?;
    let bytes = fixture()?;
    let pdf = Renderer::open(&bytes)?;
    let fonts = Fonts::load()?;
    let mut book = Book::new(forms::inspect(&forms::parse(&bytes)?, &pdf)?.pages);
    book.insert_after(Page::blank(vec2(120., 90.)));
    book.move_to(0);
    book.page_mut().rotate(3);
    book.index = 1;
    book.remove();
    assert!(
        output::flat(&pdf, &fonts, &book, 72, |i| {
            if i == 1 {
                bail!("stop")
            }
            Ok(())
        })
        .is_err()
    );
    let doc = output::flat(&pdf, &fonts, &book, 72, |_| Ok(()))?;
    assert_eq!(image(&doc, 1)?.dimensions(), (90, 120));
    assert!(image(&doc, 1)?.pixels().all(|p| p.0 == [255; 3]));
    assert_eq!(image(&doc, 2)?.get_pixel(35, 75).0, [0, 255, 0]);
    book.page_mut().marks.push(Mark::new(
        Rect::from_min_size(Pos2::ZERO, vec2(30., 10.)),
        Content::Text(Text::default()),
        [0; 3],
    ));
    assert!(output::flat(&pdf, &fonts, &book, 72, |_| Ok(())).is_err());
    Ok(())
}

#[test]
fn visual_signature_and_text_appear_on_rotated_sheet() -> Result<()> {
    let fonts = Fonts::load()?;
    let mut page = Page::blank(vec2(300., 200.));
    let strokes = vec![vec![
        pos2(4., 18.),
        pos2(78., 2.),
        pos2(63., 33.),
        pos2(120., 8.),
    ]];
    let (drawing, _) = Drawing::from_strokes(&strokes, 2., true).unwrap();
    let signature = Rect::from_min_size(pos2(20., 115.), vec2(140., 44.));
    page.marks
        .push(Mark::new(signature, Content::Ink(drawing), [20, 40, 190]));
    let text = Text {
        body: "Example\nSecond line".into(),
        size: 20.,
        ..Text::default()
    };
    page.marks.push(Mark::new(
        Rect::from_min_size(pos2(12., 12.), vec2(180., 54.)),
        Content::Text(text),
        [0; 3],
    ));
    let canvas = RgbImage::from_pixel(600, 400, Rgb([255; 3]));
    let before = paint::composite(&fonts, &page, canvas.clone())?;
    assert!(
        before
            .enumerate_pixels()
            .any(|(_, y, p)| y < 120 && p[0] < 50)
    );
    assert!(
        before
            .enumerate_pixels()
            .any(|(_, y, p)| y > 230 && p[2] > 150 && p[0] < 60)
    );
    let rect = turned(signature, page.size, 1);
    page.rotate(1);
    assert_eq!(page.hit(rect.center()), Some(0));
    assert_eq!(
        paint::composite(&fonts, &page, canvas)?,
        paint::rotate(before, 1)
    );
    Ok(())
}

#[test]
fn undo_coalesces_typing_but_not_across_a_saved_revision() {
    let page = Arc::new(Page::blank(vec2(300., 200.)));
    let mut history = History::new(Book::new(vec![page.clone()]));
    let rect = Rect::from_min_size(Pos2::ZERO, vec2(60., 24.));
    history.change(None, |book| {
        book.page_mut()
            .marks
            .push(Mark::new(rect, Content::Check, [0; 3]))
    });
    history.saved();
    for width in [70., 80., 90.] {
        history.change(Some(Edit::Mark(0, 0)), |book| {
            book.page_mut().marks[0].rect.set_width(width)
        });
    }
    history.undo();
    assert_eq!(history.book.page().marks[0].rect, rect);
    assert!(!history.dirty());
    history.undo();
    assert!(Arc::ptr_eq(history.book.page(), &page));
    history.redo();
    assert!(!history.dirty());
    history.change(None, |book| book.page_mut().rotate(1));
    assert!(history.dirty() && !history.can_redo());
}

#[test]
fn ocr_phrase_search_maps_partial_words_to_whole_word_rectangles() {
    let word = |text: &str, left| ocr::Word {
        text: text.into(),
        bounds: Rect::from_min_size(pos2(left, 20.), vec2(50., 15.)),
    };
    let read = ocr::Readout {
        language: "en".into(),
        lines: vec![ocr::Line {
            text: "Account ID Sample".into(),
            words: vec![word("Account", 0.), word("ID", 55.), word("Sample", 110.)],
        }],
    };
    assert_eq!(
        read.matches("ount   id"),
        vec![Rect::from_min_max(pos2(0., 20.), pos2(105., 35.))]
    );
    assert!(read.matches("missing").is_empty());
}

#[test]
fn windows_ocr_reads_synthetic_page_when_english_is_installed() -> Result<()> {
    let _apartment = Apartment::start()?;
    let Some(language) = ocr::languages()
        .unwrap_or_default()
        .into_iter()
        .find(|l| l.starts_with("en"))
    else {
        eprintln!("No English Windows OCR language pack; skipping native recognition.");
        return Ok(());
    };
    let reader = ocr::Reader::new(&language)?;
    let mut page = Page::blank(vec2(500., 200.));
    let rect = Rect::from_min_size(pos2(50., 50.), vec2(400., 90.));
    let text = Text {
        body: "RUSTY PAPER".into(),
        size: 55.,
        ..Text::default()
    };
    page.marks
        .push(Mark::new(rect, Content::Text(text), [0; 3]));
    let bitmap = paint::composite(
        &Fonts::load()?,
        &page,
        RgbImage::from_pixel(1000, 400, Rgb([255; 3])),
    )?;
    let result = reader.read(&bitmap, page.size)?;
    let hits = result.matches("paper");
    assert!(
        hits.iter().any(|hit| rect.contains(hit.center())),
        "{}",
        result.text()
    );
    Ok(())
}

#[test]
fn publish_protects_existing_files_and_does_not_commit_on_cancel() -> Result<()> {
    let path = PathBuf::from(format!(r".\paper-output-test-{}.pdf", std::process::id()));
    assert!(!path.try_exists()?);
    let bytes = fixture()?;
    let result = output::write_new(
        &path,
        "pdf",
        |w| Ok(w.write_all(&bytes)?),
        || bail!("cancelled"),
    );
    assert!(result.is_err() && !path.try_exists()?);
    output::write_new(&path, "pdf", |w| Ok(w.write_all(&bytes)?), || Ok(()))?;
    let overwrite = output::write_new(&path, "pdf", |w| Ok(w.write_all(b"different")?), || Ok(()));
    let contents = fs::read(&path);
    fs::remove_file(&path)?;
    assert!(overwrite.is_err());
    assert_eq!(contents?, bytes);
    Ok(())
}

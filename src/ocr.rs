use anyhow::{Context, Result, ensure};
use image::{RgbImage, imageops};
use pulse_ui::egui::{Pos2, Rect, Vec2, pos2, vec2};
use windows::{
    Globalization::Language,
    Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap},
    Media::Ocr::OcrEngine,
    Storage::Streams::DataWriter,
    core::HSTRING,
};

pub struct Word {
    pub text: String,
    pub bounds: Rect,
}

pub struct Line {
    pub text: String,
    pub words: Vec<Word>,
}

pub struct Readout {
    pub language: String,
    pub lines: Vec<Line>,
}

impl Readout {
    pub fn text(&self) -> String {
        self.lines
            .iter()
            .map(|line| line.text.as_str())
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn matches(&self, query: &str) -> Vec<Rect> {
        let query = query
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase();
        let mut hits = Vec::new();
        if query.is_empty() {
            return hits;
        }
        for line in &self.lines {
            let mut text = String::new();
            let mut ranges = Vec::new();
            for word in &line.words {
                if !text.is_empty() {
                    text.push(' ');
                }
                let start = text.len();
                text.push_str(&word.text.to_lowercase());
                ranges.push((start..text.len(), word.bounds));
            }
            // Select whole words even for partial matches, never just a few
            // characters guessed from the width of a proportional font.
            for (start, _) in text.match_indices(&query) {
                let span = start..start + query.len();
                let mut bounds = Rect::NOTHING;
                for (word, rect) in &ranges {
                    if word.end > span.start && word.start < span.end {
                        bounds = bounds.union(*rect);
                    }
                }
                if bounds.is_positive() && hits.last() != Some(&bounds) {
                    hits.push(bounds);
                }
            }
        }
        hits
    }
}

pub fn languages() -> Result<Vec<String>> {
    let mut tags = Vec::new();
    for language in OcrEngine::AvailableRecognizerLanguages()? {
        tags.push(language.LanguageTag()?.to_string());
    }
    tags.sort();
    Ok(tags)
}

pub struct Reader {
    engine: OcrEngine,
    pub edge: u32,
}

impl Reader {
    pub fn new(language: &str) -> Result<Self> {
        let engine = if language.is_empty() {
            OcrEngine::TryCreateFromUserProfileLanguages()
        } else {
            let language = Language::CreateLanguage(&HSTRING::from(language))?;
            OcrEngine::TryCreateFromLanguage(&language)
        }
        .context(
            "Windows OCR unavailable. Install a Windows OCR language pack and restart Paper",
        )?;
        let edge = OcrEngine::MaxImageDimension()?.min(2600);
        ensure!(edge >= 256, "Windows OCR image size is too small");
        Ok(Self { engine, edge })
    }

    pub fn read(&self, image: &RgbImage, page: Vec2) -> Result<Readout> {
        let bitmap = {
            let gray = imageops::grayscale(image);
            let writer = DataWriter::new()?;
            writer.WriteBytes(gray.as_raw())?;
            SoftwareBitmap::CreateCopyFromBuffer(
                &writer.DetachBuffer()?,
                BitmapPixelFormat::Gray8,
                gray.width() as i32,
                gray.height() as i32,
            )?
        };
        let result = self.engine.RecognizeAsync(&bitmap)?.get();
        bitmap.Close()?;
        let result = result.context("Windows could not recognize this page")?;
        let angle = result
            .TextAngle()
            .and_then(|a| a.Value())
            .unwrap_or_default();
        let dimensions = crate::paint::pixels(image);
        let mut lines = Vec::new();
        for line in result.Lines()? {
            let mut words = Vec::new();
            for word in line.Words()? {
                let r = word.BoundingRect()?;
                let bounds = to_page(
                    Rect::from_min_size(pos2(r.X, r.Y), vec2(r.Width, r.Height)),
                    dimensions,
                    page,
                    angle as f32,
                );
                let text = word.Text()?.to_string();
                if bounds.is_positive() && !text.trim().is_empty() {
                    words.push(Word { text, bounds });
                }
            }
            lines.push(Line {
                text: line.Text()?.to_string(),
                words,
            });
        }
        Ok(Readout {
            language: self.engine.RecognizerLanguage()?.LanguageTag()?.to_string(),
            lines,
        })
    }
}

fn to_page(word: Rect, pixels: Vec2, page: Vec2, angle: f32) -> Rect {
    // Windows reports text angle clockwise about the bitmap centre.
    let (sin, cos) = angle.to_radians().sin_cos();
    let center = pixels * 0.5;
    let mut bounds = Rect::NOTHING;
    for point in [
        word.left_top(),
        word.left_bottom(),
        word.right_top(),
        word.right_bottom(),
    ] {
        let v = point.to_vec2() - center;
        let p = center + vec2(v.x * cos - v.y * sin, v.y * cos + v.x * sin);
        bounds.extend_with((p / pixels * page).to_pos2());
    }
    bounds.intersect(Rect::from_min_size(Pos2::ZERO, page))
}

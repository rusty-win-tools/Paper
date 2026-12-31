use crate::{
    forms::{Field, FieldKind},
    model::{Content, Drawing, INKS, Mark, Page, turned_size},
};
use ab_glyph::{Font, FontArc, Glyph, ScaleFont, point};
use anyhow::{Context, Result};
use image::{Rgb, RgbImage, imageops};
use pulse_ui::egui::{Pos2, Rect, Vec2, pos2, vec2};
use std::path::PathBuf;
use tiny_skia::{LineCap, LineJoin, Paint, PathBuilder, Pixmap, Stroke, Transform};

pub struct Fonts {
    regular: FontArc,
    bold: FontArc,
}

impl Fonts {
    pub fn load() -> Result<Self> {
        let dir = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| r"C:\Windows".into()))
            .join("Fonts");
        let load = |name: &str| {
            let bytes = std::fs::read(dir.join(name)).ok()?;
            FontArc::try_from_vec(bytes).ok()
        };
        let regular = load("segoeui.ttf")
            .or_else(|| load("arial.ttf"))
            .context("Install Segoe UI or Arial to use Paper")?;
        let bold = load("segoeuib.ttf")
            .or_else(|| load("arialbd.ttf"))
            .unwrap_or_else(|| regular.clone());
        Ok(Self { regular, bold })
    }
}

pub fn rotate(image: RgbImage, turn: u8) -> RgbImage {
    match turn % 4 {
        1 => imageops::rotate90(&image),
        2 => imageops::rotate180(&image),
        3 => imageops::rotate270(&image),
        _ => image,
    }
}

pub fn pixels(image: &RgbImage) -> Vec2 {
    vec2(image.width() as f32, image.height() as f32)
}

// Convert once, rounding outward. This is also the clipping boundary for every
// glyph and stroke, so a replacement cannot spill into an adjacent form field.
struct Surface<'a> {
    image: &'a mut RgbImage,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    points: Vec2,
    scale: f32,
    turn: u8,
}

impl<'a> Surface<'a> {
    fn new(image: &'a mut RgbImage, size: Vec2, rect: Rect, turn: u8) -> Self {
        let dimensions = pixels(image);
        let ratio = dimensions / size;
        let min = (rect.min.to_vec2() * ratio)
            .floor()
            .clamp(Vec2::ZERO, dimensions);
        let max = (rect.max.to_vec2() * ratio).ceil().clamp(min, dimensions);
        let local = turned_size(max - min, turn);
        Self {
            image,
            x: min.x as u32,
            y: min.y as u32,
            w: local.x as u32,
            h: local.y as u32,
            points: turned_size(rect.size(), turn),
            scale: ratio.min_elem(),
            turn: turn % 4,
        }
    }

    fn pixel(&mut self, x: u32, y: u32) -> &mut Rgb<u8> {
        let (dx, dy) = match self.turn {
            1 => (self.h - 1 - y, x),
            2 => (self.w - 1 - x, self.h - 1 - y),
            3 => (y, self.w - 1 - x),
            _ => (x, y),
        };
        self.image.get_pixel_mut(self.x + dx, self.y + dy)
    }

    fn fill(&mut self, gray: u8) {
        let (w, h) = if self.turn.is_multiple_of(2) {
            (self.w, self.h)
        } else {
            (self.h, self.w)
        };
        let stride = self.image.width() as usize * 3;
        for y in self.y..self.y + h {
            let start = y as usize * stride + self.x as usize * 3;
            self.image.as_mut()[start..start + w as usize * 3].fill(gray);
        }
    }

    fn text(&mut self, font: &FontArc, body: &str, size: f32, color: [u8; 3], wrap: bool) {
        if body.is_empty() || self.w == 0 || self.h == 0 {
            return;
        }
        // Lay out in points, not rounded pixel widths. A change in export DPI
        // must not move a line of text outside a reviewed redaction.
        let pad = 1.4_f32.min(self.points.min_elem() * 0.12);
        let available = self.points - Vec2::splat(pad * 2.);
        let target = size.min(available.y);
        let scaled = font.as_scaled(target);
        let mut glyphs: Vec<Glyph> = Vec::new();
        let mut max_width = 0f32;
        let mut lines = 0;
        for line in body.split('\n') {
            let mut x = 0.;
            let mut last = None;
            for token in line.split_inclusive(char::is_whitespace) {
                let width: f32 = token
                    .trim_end()
                    .chars()
                    .map(|ch| scaled.h_advance(font.glyph_id(ch)))
                    .sum();
                if wrap && x > 0. && x + width > available.x && width > 0. {
                    x = 0.;
                    last = None;
                    lines += 1;
                }
                for ch in token.chars() {
                    let id = font.glyph_id(ch);
                    if let Some(prev) = last {
                        x += scaled.kern(prev, id);
                    }
                    let y = scaled.ascent() + lines as f32 * target * 1.1;
                    glyphs.push(id.with_scale_and_position(target, point(x, y)));
                    x += scaled.h_advance(id);
                    max_width = max_width.max(x);
                    last = Some(id);
                }
            }
            lines += 1;
        }
        let height = (1. + (lines - 1) as f32 * 1.1) * target;
        let fit = (available.x / max_width.max(0.1))
            .min(available.y / height)
            .min(1.);
        let dy = if lines == 1 {
            (self.points.y - height * fit) * 0.5
        } else {
            pad
        };
        for mut glyph in glyphs {
            glyph.scale = (target * fit * self.scale).into();
            glyph.position.x = (glyph.position.x * fit + pad) * self.scale;
            glyph.position.y = (glyph.position.y * fit + dy) * self.scale;
            if let Some(outline) = font.outline_glyph(glyph) {
                let origin = outline.px_bounds().min;
                outline.draw(|x, y, coverage| {
                    let x = (origin.x as i32 + x as i32) as u32;
                    let y = (origin.y as i32 + y as i32) as u32;
                    if x < self.w && y < self.h {
                        mix(self.pixel(x, y), color, coverage);
                    }
                });
            }
        }
    }

    fn stroke(&mut self, paths: &[Vec<Pos2>], width: f32, color: [u8; 3]) -> Result<()> {
        if self.h == 0 || self.w == 0 {
            return Ok(());
        }
        let mut path = PathBuilder::new();
        for line in paths {
            for (i, p) in line.iter().enumerate() {
                let (x, y) = (p.x * self.w as f32, p.y * self.h as f32);
                if i == 0 {
                    path.move_to(x, y);
                } else {
                    path.line_to(x, y);
                }
            }
        }
        let path = path.finish().context("The stroke is empty")?;
        let mut mask = Pixmap::new(self.w, self.h).context("Mark is too large")?;
        let pen = Stroke {
            width: width.max(0.8),
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Default::default()
        };
        mask.stroke_path(&path, &Paint::default(), &pen, Transform::identity(), None);
        for (i, pixel) in mask.pixels().iter().enumerate() {
            if pixel.alpha() > 0 {
                let (x, y) = (i as u32 % self.w, i as u32 / self.w);
                mix(self.pixel(x, y), color, pixel.alpha() as f32 / 255.);
            }
        }
        Ok(())
    }

    fn tick(&mut self, cross: bool, color: [u8; 3]) -> Result<()> {
        let paths = if cross {
            vec![
                vec![pos2(0.16, 0.16), pos2(0.84, 0.84)],
                vec![pos2(0.16, 0.84), pos2(0.84, 0.16)],
            ]
        } else {
            vec![vec![pos2(0.1, 0.53), pos2(0.38, 0.83), pos2(0.9, 0.14)]]
        };
        self.stroke(&paths, self.w.min(self.h) as f32 * 0.115, color)
    }

    fn mark(&mut self, fonts: &Fonts, mark: &Mark) -> Result<()> {
        match &mark.content {
            Content::Text(text) => {
                if text.opaque {
                    self.fill(255);
                }
                let font = if text.bold {
                    &fonts.bold
                } else {
                    &fonts.regular
                };
                let wrap = self.points.y > 1.8 * text.size;
                self.text(font, &text.body, text.size, mark.color, wrap);
            }
            Content::Check => self.tick(false, mark.color)?,
            Content::Cross => self.tick(true, mark.color)?,
            Content::Highlight => {
                for y in 0..self.h {
                    for x in 0..self.w {
                        mix(self.pixel(x, y), [255, 219, 39], 0.45);
                    }
                }
            }
            Content::Ink(Drawing { paths, width, .. }) => {
                self.stroke(paths, width * self.scale, mark.color)?;
            }
            Content::Redact => self.fill(0),
        }
        Ok(())
    }

    fn field(&mut self, fonts: &Fonts, field: &Field, value: &str) -> Result<()> {
        self.fill(255);
        let color = INKS[0].1;
        match &field.kind {
            FieldKind::Button { on, .. } => {
                let edge = (0.7 * self.scale).round().max(1.) as u32;
                for y in 0..self.h {
                    for x in 0..self.w {
                        if x.min(y).min(self.w - x - 1).min(self.h - y - 1) < edge {
                            *self.pixel(x, y) = Rgb([95; 3]);
                        }
                    }
                }
                if value == on {
                    self.tick(false, color)?;
                }
            }
            _ => {
                let wrap = matches!(
                    field.kind,
                    FieldKind::Text {
                        multiline: true,
                        ..
                    }
                );
                self.text(
                    &fonts.regular,
                    field.label(value),
                    field.font_size,
                    color,
                    wrap,
                );
            }
        }
        Ok(())
    }
}

fn mix(pixel: &mut Rgb<u8>, color: [u8; 3], coverage: f32) {
    for (component, value) in pixel.0.iter_mut().zip(color) {
        let before = *component as f32;
        *component = (before + (value as f32 - before) * coverage).round() as u8;
    }
}

pub fn appearance(fonts: &Fonts, field: &Field, value: &str) -> Result<RgbImage> {
    let size = turned_size(field.rect.size(), field.turn);
    let factor = (1_024. / size.max_elem()).min(4.);
    let pixel = |n: f32| (n * factor).ceil().max(1.) as u32;
    let mut image = RgbImage::new(pixel(size.x), pixel(size.y));
    let mut surface = Surface::new(&mut image, size, Rect::from_min_size(Pos2::ZERO, size), 0);
    surface.field(fonts, field, value)?;
    Ok(image)
}

pub fn composite(fonts: &Fonts, page: &Page, base: RgbImage) -> Result<RgbImage> {
    let mut image = rotate(base, page.turn);
    for field in page.fields.iter() {
        let value = page.value(field);
        if page.updates.contains_key(&field.id) || !value.is_empty() {
            let rect = page.field_rect(field);
            Surface::new(&mut image, page.size, rect, page.turn + field.turn)
                .field(fonts, field, value)?;
        }
    }
    // Never composite anything over a redaction, even marks added afterwards.
    for redact in [false, true] {
        for mark in page.marks.iter().filter(|m| m.redaction() == redact) {
            Surface::new(&mut image, page.size, mark.rect, mark.turn).mark(fonts, mark)?;
        }
    }
    Ok(image)
}

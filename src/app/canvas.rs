use super::*;

enum Drag {
    Pan,
    Box(Pos2, Pos2),
    Pen(Vec<Pos2>),
    Transform {
        index: usize,
        handle: bool,
        start: Pos2,
        next: Rect,
    },
}

pub(super) struct Canvas {
    zoom: f32,
    pan: Vec2,
    drag: Option<Drag>,
    focus: Option<Rect>,
}

impl Default for Canvas {
    fn default() -> Self {
        Self {
            zoom: 1.,
            pan: Vec2::ZERO,
            drag: None,
            focus: None,
        }
    }
}

struct View {
    paper: Rect,
    scale: f32,
}

impl View {
    fn screen(&self, p: Pos2) -> Pos2 {
        self.paper.min + p.to_vec2() * self.scale
    }

    fn rect(&self, r: Rect) -> Rect {
        Rect::from_min_max(self.screen(r.min), self.screen(r.max))
    }

    fn page(&self, p: Pos2) -> Pos2 {
        ((self.paper.clamp(p) - self.paper.min) / self.scale).to_pos2()
    }
}

impl Canvas {
    pub fn cancel(&mut self) {
        self.drag = None;
        self.focus = None;
    }

    pub fn focus(&mut self, rect: Rect) {
        self.focus = Some(rect);
    }

    fn zoom(&mut self, factor: f32, anchor: Vec2) {
        let next = (self.zoom * factor).clamp(1., 8.);
        self.pan = anchor + (self.pan - anchor) * (next / self.zoom);
        self.zoom = next;
    }

    fn view(&mut self, response: &Response, size: Vec2) -> View {
        let frame = response.rect.shrink(14.);
        let fit = (frame.size() / size).min_elem().max(0.001);
        if let Some(target) = self.focus.take() {
            self.zoom = (frame.width() * 0.78 / (target.width() * fit)).clamp(1.4, 4.);
            self.pan = (size * 0.5 - target.center().to_vec2()) * (fit * self.zoom);
        }
        if let Some(pointer) = response.hover_pos()
            && self.drag.is_none()
        {
            let wheel = response.ctx.input(|i| i.smooth_scroll_delta.y);
            if wheel.abs() > 0.01 {
                self.zoom((wheel / 300.).exp(), pointer - frame.center());
            }
        }
        if matches!(self.drag, Some(Drag::Pan)) {
            self.pan += response.drag_delta();
        }
        let scale = fit * self.zoom;
        let display = size * scale;
        let limit = ((display - frame.size()) * 0.5).max(Vec2::ZERO);
        self.pan = self.pan.clamp(-limit, limit);
        View {
            paper: Rect::from_center_size(frame.center() + self.pan, display),
            scale,
        }
    }
}

impl Editor {
    fn page_controls(&mut self, ui: &mut Ui) {
        let count = self.book().pages.len();
        let mut number = self.book().index + 1;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            if ui
                .add_enabled_ui(number > 1, |ui| {
                    glyph_button(ui, "\u{e76b}", "Previous page (Page Up)")
                })
                .inner
                .clicked()
            {
                number -= 1;
            }
            ui.add(DragValue::new(&mut number).range(1..=count))
                .on_hover_text("Drag to turn pages or type a page number");
            ui.label(format!("/ {count}"));
            if ui
                .add_enabled_ui(number < count, |ui| {
                    glyph_button(ui, "\u{e76c}", "Next page (Page Down)")
                })
                .inner
                .clicked()
            {
                number += 1;
            }
            self.go(number - 1);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if glyph_button(ui, "\u{e8a3}", "Fit whole page").clicked() {
                    self.canvas = Canvas::default();
                }
                if glyph_button(ui, "\u{e710}", "Zoom in").clicked() {
                    self.canvas.zoom(1.3, Vec2::ZERO);
                }
                ui.label(format!("{:.0}%", self.canvas.zoom * 100.))
                    .on_hover_text("Zoom relative to fit");
                if glyph_button(ui, "\u{e738}", "Zoom out").clicked() {
                    self.canvas.zoom(1. / 1.3, Vec2::ZERO);
                }
            });
        });
    }

    pub(super) fn show_canvas(&mut self, ui: &mut Ui, t: Palette) {
        self.page_controls(ui);
        let (response, paint) = ui.allocate_painter(
            ui.available_size().max(Vec2::splat(4.)),
            Sense::click_and_drag(),
        );
        let page = self.page().clone();
        let view = self.canvas.view(&response, page.size);
        let paper = view.paper;
        paint.rect_filled(response.rect, 8, t.surface);
        paint.rect_filled(
            paper.translate(vec2(1., 3.)),
            1,
            Color32::from_black_alpha(38),
        );
        paint.rect_filled(paper, 0, Color32::WHITE);
        let current = self.ready();
        let image = self
            .preview
            .as_ref()
            .filter(|(p, _)| p.source == page.source && p.turn == page.turn && p.size == page.size)
            .map(|(_, tex)| tex.id())
            .or_else(|| self.thumbnail(&page));
        if let Some(texture) = image {
            paint.image(
                texture,
                paper,
                Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                Color32::WHITE,
            );
        } else {
            paint.text(
                paper.center(),
                Align2::CENTER_CENTER,
                if self
                    .preview_error
                    .as_ref()
                    .is_some_and(|p| Arc::ptr_eq(p, &page))
                {
                    "Preview unavailable"
                } else {
                    "Rendering page…"
                },
                bold(15.),
                Color32::DARK_GRAY,
            );
        }
        if !current {
            for mark in page.marks.iter().filter(|m| m.redaction()) {
                paint.rect_filled(view.rect(mark.rect), 0, Color32::BLACK);
            }
            if image.is_some() {
                let label = Rect::from_min_size(response.rect.min + vec2(6., 6.), vec2(118., 25.));
                paint.rect_filled(label, 5, t.panel);
                paint.text(
                    label.center(),
                    Align2::CENTER_CENTER,
                    if self
                        .preview_error
                        .as_ref()
                        .is_some_and(|p| Arc::ptr_eq(p, &page))
                    {
                        "Preview failed"
                    } else {
                        "Updating…"
                    },
                    bold(13.),
                    t.accent,
                );
            }
        }
        if matches!(self.tab, EDIT | FIELDS) && self.tool == Tool::Select {
            for (i, field) in page.fields.iter().enumerate() {
                let r = view.rect(page.field_rect(field));
                let selected = self.selected == Some(Selection::Field(i));
                let hover = response.hover_pos().is_some_and(|p| r.contains(p));
                if hover {
                    response.clone().on_hover_text(&field.name);
                }
                let color = if selected {
                    Color32::from_rgb(118, 62, 210)
                } else {
                    Color32::from_rgb(0, 114, 177)
                };
                paint.rect_filled(r, 1, color.gamma_multiply(if hover { 0.18 } else { 0.06 }));
                paint.rect_stroke(
                    r,
                    1,
                    Stroke::new(if selected { 2_f32 } else { 1_f32 }, color),
                    StrokeKind::Outside,
                );
            }
        }
        if self.tab == OCR {
            let (hits, active) = self.read.page_hits(self.book());
            for (i, &r) in hits.iter().enumerate() {
                let r = view.rect(r);
                paint.rect_filled(r, 1, Color32::from_rgba_unmultiplied(255, 170, 0, 100));
                if active == Some(i) {
                    paint.rect_stroke(
                        r,
                        1,
                        Stroke::new(2_f32, Color32::DARK_RED),
                        StrokeKind::Outside,
                    );
                }
            }
        }
        if image.is_some() && response.enabled() {
            self.interact(&view, &response);
        }
        if let Some(Selection::Mark(i)) = self.selected
            && let Some(mark) = page.marks.get(i)
        {
            let rect = view.rect(mark.rect);
            let color = if mark.redaction() {
                Color32::from_rgb(213, 45, 65)
            } else {
                Color32::from_rgb(107, 55, 193)
            };
            paint.rect_stroke(
                rect.expand(1.),
                1,
                Stroke::new(1.8_f32, color),
                StrokeKind::Outside,
            );
            let handle = Rect::from_center_size(rect.max, Vec2::splat(9.));
            paint.rect_filled(handle, 2, color);
            paint.rect_stroke(
                handle,
                2,
                Stroke::new(1_f32, Color32::WHITE),
                StrokeKind::Inside,
            );
        }
        match &self.canvas.drag {
            Some(Drag::Pen(path)) => {
                let [r, g, b] = self.color;
                let points = path.iter().map(|&p| view.screen(p)).collect();
                paint.add(Shape::line(
                    points,
                    Stroke::new(self.width * view.scale, Color32::from_rgb(r, g, b)),
                ));
            }
            Some(Drag::Box(start, end)) => {
                let rect = view.rect(Rect::from_two_pos(*start, *end));
                let fill = match self.tool {
                    Tool::Redaction => Color32::BLACK,
                    Tool::Highlight => Color32::from_rgba_unmultiplied(255, 219, 39, 110),
                    _ => Color32::from_rgba_unmultiplied(110, 47, 200, 36),
                };
                paint.rect_filled(rect, 0, fill);
                paint.rect_stroke(rect, 0, Stroke::new(1_f32, t.accent), StrokeKind::Outside);
            }
            Some(Drag::Transform { next, .. }) => {
                let rect = view.rect(*next);
                paint.rect_filled(rect, 0, Color32::from_rgba_unmultiplied(110, 47, 200, 36));
                paint.rect_stroke(
                    rect,
                    0,
                    Stroke::new(2_f32, Color32::from_rgb(107, 55, 193)),
                    StrokeKind::Outside,
                );
            }
            _ => {}
        }
    }

    fn mark_at(&self, p: Pos2) -> Option<usize> {
        self.page().hit(p).filter(|&i| match self.tab {
            EDIT => true,
            REDACT => self.page().marks[i].redaction(),
            SIGN => matches!(&self.page().marks[i].content, Content::Ink(d) if d.signature),
            _ => false,
        })
    }

    fn handle(&self, point: Pos2, view: &View) -> Option<usize> {
        let Selection::Mark(i) = self.selected? else {
            return None;
        };
        (view.screen(self.page().marks[i].rect.max).distance(point) <= 11.).then_some(i)
    }

    fn interact(&mut self, view: &View, response: &Response) {
        if response.secondary_clicked() {
            self.select(None);
            self.tool = Tool::Select;
        }
        let pointer = response.interact_pointer_pos();
        if let Some(p) = response.hover_pos().filter(|&p| view.paper.contains(p)) {
            let cursor = if self.handle(p, view).is_some() {
                CursorIcon::ResizeNwSe
            } else if self.tool != Tool::Select {
                CursorIcon::Crosshair
            } else if self.mark_at(view.page(p)).is_some() {
                CursorIcon::Move
            } else if self.canvas.zoom > 1. {
                CursorIcon::Grab
            } else {
                CursorIcon::Default
            };
            response.ctx.set_cursor_icon(cursor);
        }
        if response.clicked()
            && let Some(p) = pointer.filter(|&p| view.paper.contains(p))
        {
            let at = view.page(p);
            if self.tool != Tool::Select {
                self.place(at, None);
            } else if let Some(i) = self.mark_at(at) {
                self.select(Some(Selection::Mark(i)));
            } else if matches!(self.tab, EDIT | FIELDS)
                && let Some(i) = self
                    .page()
                    .fields
                    .iter()
                    .position(|f| self.page().field_rect(f).contains(at))
            {
                self.select(Some(Selection::Field(i)));
            } else {
                self.select(None);
            }
        }
        if response.drag_started()
            && let Some(p) = response.ctx.input(|i| i.pointer.press_origin()).or(pointer)
        {
            let start = view.page(p);
            let handle = self.handle(p, view);
            let pan = !response.dragged_by(PointerButton::Primary)
                || response.ctx.input(|i| i.key_down(Key::Space));
            self.canvas.drag = Some(if pan {
                Drag::Pan
            } else if let Some(index) = handle.or_else(|| {
                (self.tool == Tool::Select && view.paper.contains(p))
                    .then(|| self.mark_at(start))
                    .flatten()
            }) {
                self.select(Some(Selection::Mark(index)));
                Drag::Transform {
                    index,
                    handle: handle.is_some(),
                    start,
                    next: self.page().marks[index].rect,
                }
            } else if !view.paper.contains(p) || self.tool == Tool::Select {
                Drag::Pan
            } else if self.tool == Tool::Pen {
                Drag::Pen(vec![start])
            } else {
                Drag::Box(start, start)
            });
        }
        if let Some(p) = pointer {
            let at = view.page(p);
            let page = self.history.book.page();
            match &mut self.canvas.drag {
                Some(Drag::Box(_, end)) => *end = at,
                Some(Drag::Pen(path))
                    if path.len() < 16_000 && path.last().is_none_or(|p| p.distance(at) > 0.2) =>
                {
                    path.push(at)
                }
                Some(Drag::Transform {
                    index,
                    handle,
                    start,
                    next,
                }) => {
                    let old = page.marks[*index].rect;
                    *next = if *handle {
                        let end = at.max(old.min + vec2(2., 2.)).min(page.size.to_pos2());
                        Rect::from_min_max(old.min, end)
                    } else {
                        model::contain(old.translate(at - *start), page.size)
                    };
                }
                _ => {}
            }
        }
        if response.drag_stopped() {
            match self.canvas.drag.take() {
                Some(Drag::Box(start, end)) => {
                    self.place(start, Some(Rect::from_two_pos(start, end)))
                }
                Some(Drag::Pen(path)) => {
                    if let Some((drawing, bounds)) =
                        Drawing::from_strokes(&[path], self.width, false)
                    {
                        let rect = model::contain(bounds, self.page().size);
                        self.add_mark(Mark::new(rect, Content::Ink(drawing), self.color));
                    }
                }
                Some(Drag::Transform { index, next, .. })
                    if self.page().marks[index].rect != next =>
                {
                    self.history
                        .change(None, |book| book.page_mut().marks[index].rect = next);
                }
                _ => {}
            }
        }
    }

    fn place(&mut self, at: Pos2, drag: Option<Rect>) {
        let drag = drag.filter(|r| r.size().min_elem() >= 1.);
        let (content, rect) = match self.tool {
            Tool::Text | Tool::Replace => {
                let text = Text {
                    size: self.size,
                    opaque: self.tool == Tool::Replace,
                    ..Text::default()
                };
                let rect =
                    drag.unwrap_or_else(|| Rect::from_min_size(at, vec2(164., self.size * 1.6)));
                (Content::Text(text), rect)
            }
            Tool::Check | Tool::Cross => {
                let rect =
                    drag.unwrap_or_else(|| Rect::from_center_size(at, Vec2::splat(self.size)));
                (
                    if self.tool == Tool::Check {
                        Content::Check
                    } else {
                        Content::Cross
                    },
                    rect,
                )
            }
            Tool::Signature => {
                let Some((drawing, bounds)) = Drawing::from_strokes(&self.pad, self.width, true)
                else {
                    self.action = Some(Action::Notice(
                        "Draw your signature on the pad first.".into(),
                    ));
                    return;
                };
                let (center, limit) =
                    drag.map_or((at, vec2(155., 62.)), |r| (r.center(), r.size()));
                let size = bounds.size() * (limit / bounds.size()).min_elem();
                (Content::Ink(drawing), Rect::from_center_size(center, size))
            }
            Tool::Highlight | Tool::Redaction => {
                let Some(rect) = drag else {
                    self.action = Some(Action::Notice(
                        "Drag a rectangle over the area, including its edges.".into(),
                    ));
                    return;
                };
                (
                    if self.tool == Tool::Redaction {
                        Content::Redact
                    } else {
                        Content::Highlight
                    },
                    rect,
                )
            }
            _ => return,
        };
        let rect = model::contain(rect, self.page().size);
        self.add_mark(Mark::new(rect, content, self.color));
    }
}

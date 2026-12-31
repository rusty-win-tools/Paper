use super::*;
use model::MAX_MARKS;

fn colors(ui: &mut Ui, ink: &mut [u8; 3]) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.;
        ui.label("Ink");
        for (name, color) in INKS {
            let [r, g, b] = color;
            let mut button =
                Button::new(if *ink == color { "✓" } else { "" }).fill(Color32::from_rgb(r, g, b));
            if *ink == color {
                button = button.stroke(Stroke::new(2_f32, Color32::WHITE));
            }
            if ui
                .add_sized([34., 32.], button)
                .on_hover_text(name)
                .clicked()
            {
                *ink = color;
            }
        }
    });
}

fn size_control(ui: &mut Ui, label: &str, size: &mut f32) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add(
            DragValue::new(size)
                .range(5.0..=120.)
                .speed(0.3)
                .suffix(" pt"),
        );
    });
}

fn pen_control(ui: &mut Ui, width: &mut f32) {
    ui.horizontal(|ui| {
        ui.label("Stroke");
        ui.add(
            DragValue::new(width)
                .range(0.4..=12.)
                .speed(0.05)
                .suffix(" pt"),
        );
    });
}

impl Editor {
    pub(super) fn add_mark(&mut self, mark: Mark) {
        let index = self.page().marks.len();
        if index >= MAX_MARKS {
            self.action = Some(Action::Notice(format!("Up to {MAX_MARKS} marks per page.")));
            return;
        }
        self.history
            .change(None, |book| book.page_mut().marks.push(mark));
        self.select(
            (!matches!(self.tool, Tool::Pen | Tool::Highlight)).then_some(Selection::Mark(index)),
        );
        if !matches!(self.tool, Tool::Pen | Tool::Redaction | Tool::Highlight) {
            self.tool = Tool::Select;
        }
    }

    pub(super) fn duplicate_mark(&mut self, i: usize) {
        let mut mark = self.page().marks[i].clone();
        mark.rect = model::contain(mark.rect.translate(vec2(12., 12.)), self.page().size);
        self.add_mark(mark);
    }

    pub(super) fn remove_mark(&mut self, index: usize) {
        self.history.change(None, |book| {
            book.page_mut().marks.remove(index);
        });
        self.select(None);
        self.canvas.cancel();
    }

    fn choose(&mut self, ui: &mut Ui, tool: Tool, label: &str) {
        if ui.selectable_label(self.tool == tool, label).clicked() {
            self.select(None);
            self.canvas.cancel();
            self.tool = tool;
        }
    }

    pub(super) fn tools(&mut self, ui: &mut Ui, t: Palette) {
        ui.label(section("Page tools"));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4., 4.);
            ui.spacing_mut().button_padding.x = 9.;
            for (tool, label) in [
                (Tool::Select, "Select"),
                (Tool::Text, "Text"),
                (Tool::Replace, "Replace"),
                (Tool::Check, "Check"),
                (Tool::Cross, "Cross"),
                (Tool::Highlight, "Highlight"),
                (Tool::Pen, "Pen"),
            ] {
                self.choose(ui, tool, label);
            }
        });
        ui.label(small(
            t,
            match self.tool {
                Tool::Select => {
                    "Click a field or mark. Drag marks to move, or pull the corner to resize."
                }
                Tool::Text => {
                    "Click the page or drag a box, then type. Larger boxes allow more lines."
                }
                Tool::Replace => {
                    "Drag over the old text, then type on white. For sensitive content use Redact."
                }
                Tool::Check | Tool::Cross => "Click to stamp the mark, or drag to size it.",
                Tool::Highlight => "Drag across a line to tint it yellow. This does not hide text.",
                Tool::Pen => "Draw on the page. Each stroke is a separate mark.",
                _ => "Press Esc to select marks.",
            },
        ));
        if self.tool != Tool::Select && self.tool != Tool::Highlight {
            colors(ui, &mut self.color);
            if self.tool == Tool::Pen {
                pen_control(ui, &mut self.width);
            } else {
                size_control(ui, "Size", &mut self.size);
            }
        }
        match self.selected {
            Some(Selection::Mark(i)) => self.mark_editor(ui, t, i),
            Some(Selection::Field(i)) => self.field_editor(ui, t, i),
            None => {
                if !self.page().fields.is_empty()
                    && ui
                        .button(format!("{} fields on this page", self.page().fields.len()))
                        .clicked()
                {
                    self.action = Some(Action::Go(FIELDS));
                }
                ui.separator();
                ui.label(small(t, "Wheel to zoom. Right-drag or hold Space and drag to pan. Esc returns to Select."));
            }
        }
        self.mark_list(ui, false);
    }

    fn mark_editor(&mut self, ui: &mut Ui, t: Palette, index: usize) {
        let page = self.page().clone();
        let mut mark = page.marks[index].clone();
        ui.separator();
        ui.label(section(mark.content.label()));
        let mut stop = false;
        match &mut mark.content {
            Content::Text(text) => {
                let edit = ui.add(
                    TextEdit::multiline(&mut text.body)
                        .id_salt(("mark", self.book().index, index))
                        .desired_width(f32::INFINITY)
                        .desired_rows(2)
                        .hint_text("Type here…")
                        .char_limit(model::MAX_TEXT),
                );
                if self.focus {
                    edit.request_focus();
                    edit.scroll_to_me(Some(Align::Center));
                }
                stop = edit.lost_focus();
                size_control(ui, "Font size", &mut text.size);
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut text.bold, "Bold");
                    ui.checkbox(&mut text.opaque, "White fill");
                });
                colors(ui, &mut mark.color);
                ui.label(small(t, "Text scales down to fit the box."));
            }
            Content::Ink(d) => {
                pen_control(ui, &mut d.width);
                colors(ui, &mut mark.color);
            }
            Content::Cross | Content::Check => colors(ui, &mut mark.color),
            _ => {}
        }
        self.focus = false;
        ui.collapsing("Position & size (pt)", |ui| {
            let mut origin = mark.rect.min;
            let mut size = mark.rect.size();
            for (name, value, max) in [
                ("Left", &mut origin.x, page.size.x),
                ("Top", &mut origin.y, page.size.y),
                ("Width", &mut size.x, page.size.x),
                ("Height", &mut size.y, page.size.y),
            ] {
                ui.horizontal(|ui| {
                    ui.add_sized([55., 24.], Label::new(name).halign(Align::Min));
                    ui.add(DragValue::new(value).speed(0.25).range(0.0..=max));
                });
            }
            mark.rect = model::contain(
                Rect::from_min_size(origin, size.max(Vec2::splat(1.))),
                page.size,
            );
        });
        if mark != page.marks[index] {
            let key = Edit::Mark(self.book().index, index);
            self.history
                .change(Some(key), |book| book.page_mut().marks[index] = mark);
        }
        if stop {
            self.history.end_group();
        }
        ui.horizontal_wrapped(|ui| {
            if ui.button("Duplicate").on_hover_text("Ctrl+D").clicked() {
                self.duplicate_mark(index);
            }
            if ui
                .button(RichText::new("Delete").color(t.danger))
                .on_hover_text("Delete")
                .clicked()
            {
                self.remove_mark(index);
            }
        });
    }

    fn mark_list(&mut self, ui: &mut Ui, only_redactions: bool) {
        let marks: Vec<_> = self
            .book()
            .pages
            .iter()
            .enumerate()
            .filter(|(n, _)| only_redactions || *n == self.book().index)
            .flat_map(|(n, page)| {
                page.marks
                    .iter()
                    .enumerate()
                    .filter(move |(_, m)| !only_redactions || m.redaction())
                    .map(move |(i, m)| (n, i, m.content.label(), m.rect))
            })
            .collect();
        if marks.is_empty() {
            return;
        }
        ui.separator();
        ui.label(section(if only_redactions {
            "Review every box"
        } else {
            "Marks on this page"
        }));
        ScrollArea::vertical()
            .id_salt("marks")
            .max_height(240.)
            .show_rows(ui, 36., marks.len(), |ui, rows| {
                for j in rows {
                    let (n, i, label, rect) = marks[j];
                    let selected =
                        n == self.book().index && self.selected == Some(Selection::Mark(i));
                    let name = if only_redactions {
                        format!("Page {}  ·  box {}", n + 1, j + 1)
                    } else {
                        format!("{}  ·  {label}", i + 1)
                    };
                    if ui.selectable_label(selected, name).clicked() {
                        self.go(n);
                        self.tool = Tool::Select;
                        self.select(Some(Selection::Mark(i)));
                        self.canvas.focus(rect);
                    }
                }
            });
    }

    pub(super) fn signature(&mut self, ui: &mut Ui, t: Palette) {
        ui.label(section("Draw your signature"));
        ui.label(small(
            t,
            "A visual mark only, not a certificate or identity check.",
        ));
        let width = ui.available_width();
        let (rect, response) = ui.allocate_exact_size(vec2(width, width * 0.45), Sense::drag());
        let size = vec2(300., 135.);
        let at = |p: Pos2| ((rect.clamp(p) - rect.min) / rect.size() * size).to_pos2();
        if response.drag_started() {
            self.pad_input = self.pad.len() < 100;
            if self.pad_input {
                self.pad.push(vec![at(ui
                    .input(|i| i.pointer.press_origin())
                    .unwrap_or(rect.center()))]);
                self.tool = Tool::Signature;
            } else {
                self.action = Some(Action::Notice(
                    "The pad holds up to 100 strokes. Undo one or clear the pad.".into(),
                ));
            }
        }
        if self.pad_input
            && response.dragged()
            && let Some(p) = response.interact_pointer_pos()
            && let Some(path) = self.pad.last_mut()
            && path.len() < 4_000
            && path.last().is_none_or(|last| last.distance(at(p)) > 0.4)
        {
            path.push(at(p));
        }
        if response.drag_stopped() {
            self.pad_input = false;
            self.pad.retain(|stroke| stroke.len() > 1);
        }
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 6, Color32::WHITE);
        painter.hline(
            rect.x_range().shrink(8.),
            rect.top() + rect.height() * 0.78,
            Stroke::new(1_f32, Color32::LIGHT_GRAY),
        );
        if self.pad.is_empty() {
            painter.text(
                rect.center(),
                Align2::CENTER_CENTER,
                "Draw here",
                bold(15.),
                Color32::DARK_GRAY,
            );
        }
        let [r, g, b] = self.color;
        for line in &self.pad {
            let points = line
                .iter()
                .map(|point| rect.min + point.to_vec2() / size * rect.size())
                .collect();
            painter.add(Shape::line(
                points,
                Stroke::new(self.width, Color32::from_rgb(r, g, b)),
            ));
        }
        response.on_hover_cursor(CursorIcon::Crosshair);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Undo stroke").clicked() {
                self.pad.pop();
            }
            if ui.button("Clear").clicked() {
                self.pad.clear();
            }
        });
        colors(ui, &mut self.color);
        pen_control(ui, &mut self.width);
        ui.horizontal_wrapped(|ui| {
            self.choose(ui, Tool::Signature, "Place signature");
            self.choose(ui, Tool::Select, "Select");
        });
        ui.label(small(t, "Click the page to place, or drag a box to fit. Reuse this drawing until you open another PDF."));
        if let Some(Selection::Mark(i)) = self.selected {
            self.mark_editor(ui, t, i);
        }
    }

    pub(super) fn redact(&mut self, ui: &mut Ui, t: Palette) {
        ui.label(section("Remove sensitive areas"));
        ui.horizontal_wrapped(|ui| {
            self.choose(ui, Tool::Redaction, "Draw box");
            self.choose(ui, Tool::Select, "Select");
        });
        ui.label("Drag over the full area, leaving a margin around the text. Check every page for repeats.");
        ui.colored_label(
            t.warning,
            "Reversible here. Permanent in the new flat PDF only.",
        );
        badge(
            ui,
            t,
            &format!(
                "{} on page   ·   {} total",
                self.page().redactions(),
                self.book().redactions()
            ),
        );
        if ui.button("Find words with OCR").clicked() {
            self.action = Some(Action::Go(OCR));
        }
        if let Some(Selection::Mark(i)) = self.selected {
            self.mark_editor(ui, t, i);
        }
        self.mark_list(ui, true);
    }
}

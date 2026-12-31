use super::*;
use model::{MAX_MARKS, MAX_PAGES};

impl Editor {
    pub(super) fn move_page(&mut self, target: usize) {
        if target < self.book().pages.len() && target != self.book().index {
            self.history.change(None, |book| book.move_to(target));
            self.reset();
        }
    }

    pub(super) fn grid(&mut self, ui: &mut Ui, t: Palette) {
        ui.label(small(
            t,
            "Drag a page to its new position. Double-click to edit.",
        ));
        let count = self.book().pages.len();
        let columns = (ui.available_width() / 140.).floor().max(1.) as usize;
        ScrollArea::vertical().id_salt("thumbnails").show_rows(
            ui,
            192.,
            count.div_ceil(columns),
            |ui, rows| {
                let gap = ui.spacing().item_spacing.x;
                let width = (ui.available_width() + gap) / columns as f32 - gap;
                for row in rows {
                    ui.horizontal(|ui| {
                        for n in row * columns..((row + 1) * columns).min(count) {
                            let (r, response) =
                                ui.allocate_exact_size(vec2(width, 192.), Sense::click_and_drag());
                            if response.clicked() || response.drag_started() {
                                self.go(n);
                            }
                            if response.double_clicked() {
                                self.action = Some(Action::Go(EDIT));
                            }
                            response.dnd_set_drag_payload(n);
                            let hovered = response.dnd_hover_payload::<usize>().is_some();
                            if let Some(origin) = response.dnd_release_payload::<usize>() {
                                self.go(*origin);
                                self.move_page(n);
                            }
                            let page = &self.book().pages[n];
                            let selected = n == self.book().index;
                            response.widget_info(|| {
                                WidgetInfo::selected(
                                    WidgetType::Button,
                                    ui.is_enabled(),
                                    selected,
                                    format!("Page {}", n + 1),
                                )
                            });
                            let active = selected || hovered || response.has_focus();
                            let paint = ui.painter();
                            paint.rect_filled(r, 8, if active { t.hover } else { t.surface });
                            if active {
                                paint.rect_stroke(
                                    r,
                                    8,
                                    Stroke::new(2_f32, t.accent),
                                    StrokeKind::Inside,
                                );
                            }
                            let fit = (vec2(width - 20., 122.) / page.size).min_elem();
                            let paper = Rect::from_center_size(r.center(), page.size * fit);
                            if let Some(id) = self.thumbnail(page) {
                                paint.image(
                                    id,
                                    paper,
                                    Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
                                    Color32::WHITE,
                                );
                            } else {
                                paint.text(
                                    paper.center(),
                                    Align2::CENTER_CENTER,
                                    "Rendering…",
                                    bold(13.),
                                    t.sub,
                                );
                            }
                            paint.text(
                                pos2(r.center().x, r.top() + 17.),
                                Align2::CENTER_CENTER,
                                format!("Page {}", n + 1),
                                bold(14.),
                                t.ink,
                            );
                            let detail = if page.redactions() > 0 {
                                format!("{} redactions", page.redactions())
                            } else if !page.marks.is_empty() || !page.updates.is_empty() {
                                "Edited".to_owned()
                            } else {
                                page.source.map_or("Blank sheet".to_owned(), |i| {
                                    format!("Original {}", i + 1)
                                })
                            };
                            paint.text(
                                pos2(r.center().x, r.bottom() - 17.),
                                Align2::CENTER_CENTER,
                                detail,
                                bold(13.),
                                t.sub,
                            );
                            response.on_hover_cursor(CursorIcon::Grab);
                        }
                    });
                }
            },
        );
    }

    pub(super) fn organize(&mut self, ui: &mut Ui, t: Palette) {
        let count = self.book().pages.len();
        let n = self.book().index;
        let page = self.page().clone();
        ui.label(section(format!("Page {} of {count}", n + 1)));
        ui.label(small(
            t,
            format!(
                "{:.0} × {:.0} pt   ·   {}° added",
                page.size.x,
                page.size.y,
                page.turn as u16 * 90
            ),
        ));
        ui.horizontal_wrapped(|ui| {
            if ui.button("Edit page").clicked() {
                self.action = Some(Action::Go(EDIT));
            }
            if ui
                .add_enabled(
                    count > 1,
                    Button::new(RichText::new("Delete").color(t.danger)),
                )
                .clicked()
            {
                self.history.change(None, Book::remove);
                self.reset();
            }
        });
        ui.horizontal_wrapped(|ui| {
            for (label, turns) in [("Rotate left", 3), ("Rotate right", 1)] {
                if ui.button(label).clicked() {
                    self.history
                        .change(None, |book| book.page_mut().rotate(turns));
                    self.reset();
                }
            }
        });
        ui.separator();
        ui.label(section("Change order"));
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(n > 0, Button::new("Earlier"))
                .on_hover_text("Ctrl+Left")
                .clicked()
            {
                self.move_page(n - 1);
            }
            if ui
                .add_enabled(n + 1 < count, Button::new("Later"))
                .on_hover_text("Ctrl+Right")
                .clicked()
            {
                self.move_page(n + 1);
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.add(
                DragValue::new(&mut self.target)
                    .range(1..=count)
                    .prefix("Page "),
            );
            if ui
                .add_enabled(self.target != n + 1, Button::new("Move here"))
                .clicked()
            {
                self.move_page(self.target - 1);
            }
        });
        if ui
            .add_enabled(count > 1, Button::new("Reverse order"))
            .clicked()
        {
            self.history.change(None, |book| {
                book.pages.reverse();
                book.index = count - n - 1;
            });
            self.reset();
        }
        ui.separator();
        ui.label(section("Insert after page"));
        ui.add_enabled_ui(count < MAX_PAGES, |ui| {
            let options = ["Same size", "A4", "US Letter"];
            ComboBox::from_id_salt("blank")
                .selected_text(options[self.insert])
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for (id, label) in options.iter().enumerate() {
                        ui.selectable_value(&mut self.insert, id, *label);
                    }
                });
            ui.horizontal_wrapped(|ui| {
                if ui.button("Add blank").clicked() {
                    let size = [page.size, vec2(595.28, 841.89), vec2(612., 792.)][self.insert];
                    self.history
                        .change(None, |book| book.insert_after(Page::blank(size)));
                    self.reset();
                }
                if ui.button("Duplicate").clicked() {
                    self.history
                        .change(None, |book| book.insert_after((*page).clone()));
                    self.reset();
                }
            });
        });
        if count == MAX_PAGES {
            ui.label(small(t, format!("Limit: {MAX_PAGES} pages.")));
        }
        ui.separator();
        if ui
            .add_enabled(
                self.book().pages.iter().all(|p| p.marks.len() < MAX_MARKS),
                Button::new("Stamp page numbers"),
            )
            .clicked()
        {
            self.history.change(None, |book| {
                for (i, page) in book.pages.iter_mut().enumerate() {
                    let page = Arc::make_mut(page);
                    let size = page.size.min(vec2(60., 16.));
                    let rect = model::contain(
                        Rect::from_min_size(pos2(page.size.x * 0.5 - 12., page.size.y - 30.), size),
                        page.size,
                    );
                    let text = Text {
                        body: format!("{} / {count}", i + 1),
                        size: 11.,
                        ..Text::default()
                    };
                    page.marks
                        .push(Mark::new(rect, Content::Text(text), INKS[0].1));
                }
            });
        }
        ui.label(small(
            t,
            "Numbers are editable text marks. Add them after arranging pages.",
        ));
    }

    pub(super) fn export(&mut self, ui: &mut Ui, t: Palette) {
        let availability = self.book().form_export(self.original_count, self.protected);
        if availability.is_err() {
            self.format = Format::Flat(self.dpi);
        }
        let masks = self.book().redactions();
        let marks: usize = self.book().pages.iter().map(|p| p.marks.len()).sum();
        let fields: usize = self.book().pages.iter().map(|p| p.updates.len()).sum();
        ui.label(section("Review output"));
        ui.label(small(
            t,
            format!("{marks} marks   ·   {fields} field changes"),
        ));
        if masks > 0 {
            ui.colored_label(
                t.warning,
                format!(
                    "{masks} redactions · Check every black box, including on duplicate pages."
                ),
            );
        }
        if self.protected {
            ui.colored_label(
                t.warning,
                "Signed or XFA PDF. A copy does not retain certificates or dynamic form behavior.",
            );
        }
        ui.separator();
        ui.radio_value(&mut self.format, Format::Flat(self.dpi), "Flat PDF");
        if matches!(self.format, Format::Flat(_)) {
            ui.label(small(t, "Lossless page images only. No source objects, text layer, form controls, links, attachments or original metadata."));
            ComboBox::from_id_salt("dpi")
                .selected_text(format!("{} dpi", self.dpi))
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for value in [120, 180, 240, 300] {
                        ui.selectable_value(&mut self.dpi, value, format!("{value} dpi"));
                    }
                });
            self.format = Format::Flat(self.dpi);
            ui.label(small(
                t,
                "Up to 4,096 px per side. Higher resolutions produce larger files.",
            ));
        }
        ui.add_enabled_ui(availability.is_ok(), |ui| {
            ui.radio_value(&mut self.format, Format::Form, "Interactive form");
        });
        match availability {
            Err(reason) => {
                ui.label(small(t, reason.to_string()));
            }
            Ok(()) => {
                ui.label(small(t, "Keeps original form controls, searchable content, metadata and hidden data. Not sanitized."));
            }
        }
        ui.separator();
        match self.book().validate() {
            Ok(()) if !self.ready() => {
                if self
                    .preview_error
                    .as_ref()
                    .is_some_and(|p| Arc::ptr_eq(p, self.page()))
                {
                    ui.colored_label(
                        t.warning,
                        "Review unavailable. Retry rendering this page before saving.",
                    );
                    if ui.button("Retry preview").clicked() {
                        self.preview_error = None;
                    }
                } else {
                    ui.label(small(t, "Updating page preview…"));
                }
            }
            Ok(()) => {
                if primary(ui, t, "Choose new PDF…").clicked() {
                    self.action = Some(Action::Save);
                }
            }
            Err(error) => {
                ui.colored_label(t.warning, error.to_string());
            }
        }
        ui.label(small(
            t,
            "Use a new name. Source and existing files are protected.",
        ));
        if let Some(saved) = &self.saved {
            ui.separator();
            ui.label("Last saved PDF");
            ui.add(Label::new(small(t, file_name(saved))).truncate())
                .on_hover_text(saved.display().to_string());
            if ui.button("Copy path").clicked() {
                ui.ctx().copy_text(saved.display().to_string());
            }
        }
    }
}

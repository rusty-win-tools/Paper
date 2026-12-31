use super::*;
use crate::forms::FieldKind;

impl Editor {
    fn jump_to_field(&mut self, page: usize, i: usize) {
        self.go(page);
        self.select(Some(Selection::Field(i)));
        let rect = self.page().field_rect(&self.page().fields[i]);
        self.canvas.focus(rect);
    }

    pub(super) fn field_editor(&mut self, ui: &mut Ui, t: Palette, index: usize) {
        let page = self.page().clone();
        let field = &page.fields[index];
        let mut value = page.value(field).to_owned();
        ui.separator();
        ui.add(Label::new(section(&field.name)).wrap());
        if field.required {
            ui.colored_label(t.warning, "Marked required by the form");
        }
        let mut end_group = true;
        let mut next = false;
        ui.push_id(
            ("field", self.book().index, field.widget),
            |ui| match &field.kind {
                FieldKind::Text { multiline, limit } => {
                    let editor = if *multiline {
                        TextEdit::multiline(&mut value).desired_rows(3)
                    } else {
                        TextEdit::singleline(&mut value)
                    };
                    let response = ui.add(
                        editor
                            .hint_text("Enter a value…")
                            .desired_width(f32::INFINITY)
                            .char_limit(*limit),
                    );
                    if self.focus {
                        response.request_focus();
                        response.scroll_to_me(Some(Align::Center));
                    }
                    end_group = response.lost_focus();
                    next = end_group && !multiline && ui.input(|i| i.key_pressed(Key::Enter));
                    ui.label(small(
                        t,
                        format!("{} / {limit} characters", value.chars().count()),
                    ));
                }
                FieldKind::Button { on, radio } => {
                    if *radio {
                        if ui.radio(value == *on, format!("Choose {on}")).clicked() {
                            value.clone_from(on);
                        }
                    } else {
                        let mut selected = value == *on;
                        if ui.checkbox(&mut selected, "Checked").changed() {
                            value = if selected {
                                on.clone()
                            } else {
                                "Off".to_owned()
                            };
                        }
                    }
                }
                FieldKind::Choice(options) => {
                    ComboBox::from_id_salt("value")
                        .truncate()
                        .width(ui.available_width())
                        .selected_text(if value.is_empty() {
                            "Choose…"
                        } else {
                            field.label(&value)
                        })
                        .show_ui(ui, |ui| {
                            for (key, name) in options {
                                ui.selectable_value(&mut value, key.clone(), name);
                            }
                        });
                }
            },
        );
        self.focus = false;
        ui.horizontal_wrapped(|ui| {
            if ui
                .button("Reset")
                .on_hover_text("Restore original value")
                .clicked()
            {
                value.clone_from(&field.value);
                end_group = true;
            }
            next |= ui.button("Next field").clicked();
        });
        if value != page.value(field) {
            self.history.change(Some(Edit::Field(field.id)), |book| {
                book.set_field(field.id, &value)
            });
        }
        if end_group {
            self.history.end_group();
        }
        if next {
            let from = self.book().index;
            let count = self.book().pages.len();
            for offset in 0..=count {
                let n = (from + offset) % count;
                let i = if offset == 0 { index + 1 } else { 0 };
                if i < self.book().pages[n].fields.len() {
                    self.jump_to_field(n, i);
                    break;
                }
            }
        }
    }

    pub(super) fn fields(&mut self, ui: &mut Ui, t: Palette) {
        let count: usize = self.book().pages.iter().map(|p| p.fields.len()).sum();
        ui.label(section("PDF form fields"));
        if self.skipped > 0 {
            ui.label(small(
                t,
                format!(
                    "{} read-only or unsupported widgets. Verify the preview.",
                    self.skipped
                ),
            ));
        }
        if count == 0 {
            ui.label("No editable fields found. For scans and printed forms, use the Text, Check or Cross tools.");
            if primary(ui, t, "Fill manually").clicked() {
                self.action = Some(Action::Go(EDIT));
            }
            return;
        }
        ui.label(small(t, format!("{count} fields · Click a blue outline or choose a name below. Repeated widgets share a value.")));
        if let Some(Selection::Field(i)) = self.selected {
            self.field_editor(ui, t, i);
        }
        ui.separator();
        let width = ui.available_width() - 20.;
        pulse_ui::search(ui, &mut self.filter, "Find field name", width);
        let mut query = pulse_ui::TextFilter::new(self.filter.trim());
        let mut rows = Vec::new();
        for (n, page) in self.book().pages.iter().enumerate() {
            for (i, field) in page.fields.iter().enumerate() {
                if query.matches(&field.name) {
                    rows.push((n, i));
                }
            }
        }
        if rows.is_empty() {
            ui.label(small(t, "No matching fields."));
        }
        ScrollArea::vertical()
            .id_salt("field_list")
            .max_height(420.)
            .show_rows(ui, 62., rows.len(), |ui, range| {
                for row in range {
                    let (n, i) = rows[row];
                    let page = &self.book().pages[n];
                    let field = &page.fields[i];
                    let kind = match &field.kind {
                        FieldKind::Text { .. } => "Text".into(),
                        FieldKind::Choice(_) => "Choice".into(),
                        FieldKind::Button { on, radio: true } => format!("Option {on}"),
                        FieldKind::Button { .. } => "Check box".into(),
                    };
                    let changed = if page.updates.contains_key(&field.id) {
                        " · edited"
                    } else {
                        ""
                    };
                    let sub = format!("Page {} · {kind}{changed}", n + 1);
                    let active =
                        n == self.book().index && self.selected == Some(Selection::Field(i));
                    if pulse_ui::item(ui, t, &field.name, &sub, active).clicked() {
                        self.jump_to_field(n, i);
                    }
                }
            });
    }
}

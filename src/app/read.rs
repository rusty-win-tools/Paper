use super::*;

struct Entry {
    page: Arc<Page>,
    output: Arc<Readout>,
    text: String,
    hits: Vec<Rect>,
}

pub(super) struct Results {
    languages: Vec<String>,
    pub language: String,
    entries: Vec<Entry>,
    query: String,
    selected: usize,
}

impl Results {
    pub fn new(languages: Vec<String>) -> Self {
        Self {
            languages,
            language: String::new(),
            entries: Vec::new(),
            query: String::new(),
            selected: 0,
        }
    }

    pub fn add(&mut self, pages: Vec<(Arc<Page>, Arc<Readout>)>) {
        for (page, output) in pages {
            self.entries.retain(|e| !Arc::ptr_eq(&page, &e.page));
            self.entries.push(Entry {
                page,
                text: output.text(),
                hits: output.matches(&self.query),
                output,
            });
        }
        self.selected = 0;
    }

    pub fn retain(&mut self, book: &Book) {
        // A page is copy-on-write. Never reuse recognized text or search hits
        // for a revision that predates a redaction or another edit.
        self.entries
            .retain(|e| book.pages.iter().any(|p| Arc::ptr_eq(&e.page, p)));
    }

    fn get(&self, page: &Arc<Page>) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|item| Arc::ptr_eq(page, &item.page))
    }

    pub fn page_hits(&self, book: &Book) -> (&[Rect], Option<usize>) {
        if self.query.trim().is_empty() {
            return (&[], None);
        }
        let Some(entry) = self.get(book.page()) else {
            return (&[], None);
        };
        let previous: usize = book.pages[..book.index]
            .iter()
            .filter_map(|p| self.get(p))
            .map(|e| e.hits.len())
            .sum();
        (&entry.hits, self.selected.checked_sub(previous))
    }

    fn all_hits(&self, book: &Book) -> Vec<(usize, Rect)> {
        let mut hits = Vec::new();
        for (n, page) in book.pages.iter().enumerate() {
            if let Some(entry) = self.get(page) {
                hits.extend(entry.hits.iter().map(|&rect| (n, rect)));
            }
        }
        hits
    }

    fn document(&self, book: &Book) -> String {
        book.pages
            .iter()
            .filter_map(|page| self.get(page).map(|entry| entry.text.as_str()))
            .collect::<Vec<_>>()
            .join("\r\n\u{c}\r\n")
    }
}

impl Editor {
    pub(super) fn reader(&mut self, ui: &mut Ui, t: Palette) {
        ui.label(section("Windows OCR"));
        ComboBox::from_id_salt("language")
            .width(ui.available_width())
            .selected_text(if self.read.language.is_empty() {
                "Windows default"
            } else {
                &self.read.language
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.read.language, String::new(), "Windows default");
                for tag in &self.read.languages {
                    ui.selectable_value(&mut self.read.language, tag.clone(), tag);
                }
            });
        ui.horizontal_wrapped(|ui| {
            if primary(ui, t, "Read page").clicked() {
                self.action = Some(Action::Read(false));
            }
            if ui.button("Read all").clicked() {
                self.action = Some(Action::Read(true));
            }
        });
        let pages = self.book().pages.len();
        let read = self
            .book()
            .pages
            .iter()
            .filter(|p| self.read.get(p).is_some())
            .count();
        ui.label(small(t, format!("{read} of {pages} pages read. Changing a page clears its OCR. Always check recognition.")));
        if read == 0 {
            ui.label("Read the page to find words, copy text or add redaction boxes.");
            ui.label(small(
                t,
                "Recognition runs on this PC using installed Windows OCR languages.",
            ));
            return;
        }
        let width = ui.available_width() - 20.;
        let search = pulse_ui::search(ui, &mut self.read.query, "Find words · Ctrl+F", width);
        if search.changed() {
            self.read.selected = 0;
            for entry in &mut self.read.entries {
                entry.hits = entry.output.matches(&self.read.query);
            }
        }
        if !self.read.query.trim().is_empty() {
            self.search_results(ui, t, search.changed());
        }
        if let Some(entry) = self.read.get(self.page()) {
            ui.separator();
            ui.label(section(format!(
                "Page {} · {}",
                self.book().index + 1,
                entry.output.language
            )));
            if entry.text.trim().is_empty() {
                ui.label(small(
                    t,
                    "No words recognized. Check orientation and language.",
                ));
            } else {
                if ui.button("Copy page text").clicked() {
                    ui.ctx().copy_text(entry.text.clone());
                    self.action = Some(Action::Notice("Recognized text copied.".into()));
                }
                let mut text = entry.text.as_str();
                ScrollArea::vertical()
                    .id_salt("recognized")
                    .max_height(230.)
                    .show(ui, |ui| {
                        ui.add(
                            TextEdit::multiline(&mut text)
                                .desired_width(f32::INFINITY)
                                .desired_rows(5),
                        );
                    });
            }
        } else {
            ui.label(small(t, "Read this page to see its text."));
        }
        ui.separator();
        ui.label(small(
            t,
            format!("Text export includes only the {read} pages already read."),
        ));
        if ui.button("Save text…").clicked() {
            let text = self.read.document(self.book());
            self.action = Some(if text.trim().is_empty() {
                Action::Notice("No recognized words to save.".into())
            } else {
                Action::Text(text)
            });
        }
    }

    fn search_results(&mut self, ui: &mut Ui, t: Palette, changed: bool) {
        let hits = self.read.all_hits(self.book());
        let count = hits.len();
        if count == 0 {
            ui.label(small(t, "No matches on recognized pages."));
            return;
        }
        let mut jump = changed;
        self.read.selected %= count;
        ui.horizontal_wrapped(|ui| {
            if glyph_button(ui, "\u{e76b}", "Previous match").clicked() {
                self.read.selected = (self.read.selected + count - 1) % count;
                jump = true;
            }
            if glyph_button(ui, "\u{e76c}", "Next match").clicked() {
                self.read.selected = (self.read.selected + 1) % count;
                jump = true;
            }
            ui.label(format!("{} / {count}", self.read.selected + 1));
        });
        let (n, rect) = hits[self.read.selected];
        if ui
            .small_button(format!("Show match · page {}", n + 1))
            .clicked()
            || jump
        {
            self.go(n);
            self.canvas.focus(rect);
        }
        ui.label(small(
            t,
            "Matches cover whole words, including for partial searches.",
        ));
        ui.horizontal_wrapped(|ui| {
            if ui.button("Redact one").clicked() {
                self.action = Some(Action::Mask(vec![(n, rect)]));
            }
            if ui.button("Redact all").clicked() {
                self.action = Some(Action::Mask(hits));
            }
        });
        if ui
            .button("Replace this area")
            .on_hover_text("Place a white-backed text box; not for redaction")
            .clicked()
        {
            self.switch(EDIT);
            self.go(n);
            let page = Rect::from_min_size(Pos2::ZERO, self.page().size);
            let rect = rect.expand(1.5).intersect(page);
            let text = Text {
                opaque: true,
                size: rect.height().clamp(5., 120.),
                ..Text::default()
            };
            self.add_mark(Mark::new(rect, Content::Text(text), self.color));
            self.action = Some(Action::Go(EDIT));
        }
    }

    pub(super) fn mask_matches(&mut self, matches: Vec<(usize, Rect)>) {
        let Some(&(first, _)) = matches.first() else {
            return;
        };
        let mut counts: Vec<_> = self.book().pages.iter().map(|p| p.marks.len()).collect();
        for &(n, _) in &matches {
            counts[n] += 1;
            if counts[n] > model::MAX_MARKS {
                self.action = Some(Action::Notice(
                    "Too many marks on a page. Narrow the search.".into(),
                ));
                return;
            }
        }
        self.history.change(None, |book| {
            for (n, rect) in matches {
                let page = Arc::make_mut(&mut book.pages[n]);
                let bounds = Rect::from_min_size(Pos2::ZERO, page.size);
                let mask = rect.expand(2.).intersect(bounds);
                page.marks.push(Mark::new(mask, Content::Redact, [0; 3]));
            }
            book.index = first;
        });
        self.reset();
        self.read.query.clear();
        self.read.retain(&self.history.book);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ocr::Line;

    #[test]
    fn ocr_export_follows_order_and_never_keeps_prior_text_of_a_masked_page() {
        let mut book = Book::new(vec![
            Arc::new(Page::blank(vec2(300., 400.))),
            Arc::new(Page::blank(vec2(300., 400.))),
        ]);
        let mut read = Results::new(Vec::new());
        let result = |text: &str| {
            Arc::new(Readout {
                language: "en".into(),
                lines: vec![Line {
                    text: text.into(),
                    words: Vec::new(),
                }],
            })
        };
        read.add(vec![
            (book.pages[0].clone(), result("Synthetic")),
            (book.pages[1].clone(), result("Public")),
        ]);
        book.move_to(1);
        assert!(read.document(&book).starts_with("Public"));
        book.page_mut().marks.push(Mark::new(
            Rect::from_min_size(Pos2::ZERO, vec2(300., 200.)),
            Content::Redact,
            [0; 3],
        ));
        assert_eq!(read.document(&book), "Public");
        read.retain(&book);
        assert_eq!(read.entries.len(), 1);
    }
}

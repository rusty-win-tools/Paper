use super::{Book, Content, Mark, Page, Rect, Text, add_mark, ocr};
use anyhow::{Context, Result, ensure};
use emath::Pos2;
use paper_pdf::model::MAX_TEXT;
use serde_json::{Value, json};
use std::sync::Arc;

// Page revisions are copy-on-write. Bind words to the exact rendered revision,
// never to a page number that can change or a source page shared by duplicates.
#[derive(Default)]
pub(super) struct Readings(Vec<(Arc<Page>, ocr::Readout)>);

impl Readings {
    pub(super) fn get(&self, page: &Arc<Page>) -> Option<&ocr::Readout> {
        self.0
            .iter()
            .find(|(p, _)| Arc::ptr_eq(p, page))
            .map(|(_, r)| r)
    }

    pub(super) fn add(&mut self, entries: Vec<(Arc<Page>, ocr::Readout)>) {
        self.0
            .retain(|(p, _)| !entries.iter().any(|(q, _)| Arc::ptr_eq(p, q)));
        self.0.extend(entries);
    }

    pub(super) fn retain(&mut self, book: &Book) {
        self.0
            .retain(|(p, _)| book.pages.iter().any(|q| Arc::ptr_eq(p, q)));
    }

    pub(super) fn summary(&self, book: &Book) -> Value {
        let active = self.get(book.page());
        json!({"count":self.0.len(), "text":active.map(ocr::Readout::text),
            "language":active.map(|r| &r.language)})
    }

    pub(super) fn document(&self, book: &Book) -> String {
        book.pages
            .iter()
            .filter_map(|p| self.get(p).map(ocr::Readout::text))
            .collect::<Vec<_>>()
            .join("\r\n\u{c}\r\n")
    }

    pub(super) fn matches(&self, book: &Book, query: &str) -> Result<Vec<(usize, Rect)>> {
        ensure!(
            !query.trim().is_empty() && query.chars().count() <= 256,
            "Enter a search phrase up to 256 characters."
        );
        let mut hits = Vec::new();
        for (i, page) in book.pages.iter().enumerate() {
            if let Some(output) = self.get(page) {
                hits.extend(output.matches(query).into_iter().map(|rect| (i, rect)));
                ensure!(hits.len() <= 50_000, "Too many matches. Narrow the search.");
            }
        }
        Ok(hits)
    }

    pub(super) fn apply(
        &self,
        book: &mut Book,
        query: &str,
        hit: Option<usize>,
        expected: Option<usize>,
        replacement: Option<String>,
    ) -> Result<()> {
        let mut hits = self.matches(book, query)?;
        ensure!(!hits.is_empty(), "No matches on recognized pages.");
        ensure!(
            expected.is_none_or(|n| n == hits.len()),
            "Results changed. Find the words again."
        );
        if let Some(index) = hit {
            hits = vec![*hits.get(index).context("Choose a current match.")?];
        }
        book.index = hits[0].0;
        if let Some(body) = replacement {
            ensure!(
                hit.is_some() && body.chars().count() <= MAX_TEXT,
                "Select one area and enter at most {MAX_TEXT} characters."
            );
            let page = book.page_mut();
            let rect = hits[0]
                .1
                .expand(1.5)
                .intersect(Rect::from_min_size(Pos2::ZERO, page.size));
            let text = Text {
                body,
                opaque: true,
                size: rect.height().clamp(5., 120.),
                bold: false,
            };
            add_mark(page, Mark::new(rect, Content::Text(text), [0; 3]))?;
        } else {
            for (index, hit) in hits {
                let page = Arc::make_mut(&mut book.pages[index]);
                let sheet = Rect::from_min_size(Pos2::ZERO, page.size);
                add_mark(
                    page,
                    Mark::new(hit.expand(2.).intersect(sheet), Content::Redact, [0; 3]),
                )?;
            }
        }
        Ok(())
    }
}

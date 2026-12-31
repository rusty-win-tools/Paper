use super::{Apartment, Document, Page, Renderer, ocr, output, paint, turned_size};
use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
};

pub(super) enum Outcome {
    Read(Vec<(Arc<Page>, ocr::Readout)>),
    Saved,
    Cancelled,
}

struct Control {
    stop: AtomicBool,
    page: AtomicUsize,
    total: usize,
}

impl Control {
    fn check(&self) -> Result<()> {
        ensure!(!self.stop.load(Ordering::Relaxed), "Cancelled");
        Ok(())
    }

    fn page(&self, index: usize) -> Result<()> {
        self.page.store(index, Ordering::Relaxed);
        self.check()
    }
}

pub(super) struct Task {
    control: Arc<Control>,
    worker: Option<thread::JoinHandle<Result<Outcome>>>,
}

impl Task {
    fn start(
        total: usize,
        work: impl FnOnce(&Control) -> Result<Outcome> + Send + 'static,
    ) -> Result<Self> {
        let control = Arc::new(Control {
            stop: AtomicBool::new(false),
            page: AtomicUsize::new(0),
            total,
        });
        let ctl = control.clone();
        let worker = thread::Builder::new()
            .name("Paper document task".into())
            .stack_size(8 << 20)
            .spawn(move || work(&ctl))?;
        Ok(Self {
            control,
            worker: Some(worker),
        })
    }

    pub(super) fn read(doc: &Document, all: bool, language: String) -> Result<Self> {
        let book = &doc.history.book;
        let pages = if all {
            book.pages.clone()
        } else {
            vec![book.page().clone()]
        };
        let (bytes, fonts) = (doc.bytes.clone(), doc.fonts.clone());
        Self::start(pages.len(), move |ctl| {
            let _apartment = Apartment::start()?;
            let reader = ocr::Reader::new(&language)?;
            let pdf = Renderer::open(&bytes)?;
            let mut results = Vec::with_capacity(pages.len());
            for (i, page) in pages.into_iter().enumerate() {
                ctl.page(i)?;
                let base = pdf.base(page.source, turned_size(page.size, page.turn), reader.edge)?;
                let image = paint::composite(&fonts, &page, base)?;
                ctl.check()?;
                let output = reader
                    .read(&image, page.size)
                    .with_context(|| format!("Reading page {}", i + 1))?;
                results.push((page, output));
            }
            ctl.check()?;
            Ok(Outcome::Read(results))
        })
    }

    pub(super) fn save(doc: &Document, path: PathBuf, format: output::Format) -> Result<Self> {
        let book = doc.history.book.clone();
        let (bytes, fonts) = (doc.bytes.clone(), doc.fonts.clone());
        Self::start(book.pages.len(), move |ctl| {
            let _apartment = Apartment::start()?;
            let mut pdf = match format {
                output::Format::Flat(dpi) => {
                    output::flat(&Renderer::open(&bytes)?, &fonts, &book, dpi, |i| {
                        ctl.page(i)
                    })?
                }
                output::Format::Form => {
                    output::interactive(&bytes, &fonts, &book, |i| ctl.page(i))?
                }
            };
            ctl.check()?;
            output::write_new(&path, "pdf", |w| Ok(pdf.save_to(w)?), || ctl.check())?;
            Ok(Outcome::Saved)
        })
    }

    pub(super) fn done(&self) -> bool {
        self.worker
            .as_ref()
            .is_none_or(thread::JoinHandle::is_finished)
    }

    pub(super) fn progress(&self) -> Value {
        json!({"busy":true,"page":self.control.page.load(Ordering::Relaxed)+1,"count":self.control.total})
    }

    pub(super) fn cancel(&self) {
        self.control.stop.store(true, Ordering::Relaxed);
    }

    pub(super) fn finish(mut self) -> Result<Outcome> {
        let result = self
            .worker
            .take()
            .context("No task running.")?
            .join()
            .map_err(|_| anyhow::anyhow!("Processing stopped unexpectedly."))?;
        match result {
            Err(_) if self.control.stop.load(Ordering::Relaxed) => Ok(Outcome::Cancelled),
            other => other,
        }
    }
}

impl Drop for Task {
    fn drop(&mut self) {
        if let Some(worker) = self.worker.take() {
            self.cancel();
            let _ = worker.join();
        }
    }
}

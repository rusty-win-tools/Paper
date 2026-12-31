use crate::{
    forms,
    model::{Book, Page, turned_size},
    ocr::{self, Reader, Readout},
    output::{self, Format},
    paint::{self, Fonts},
    render::{Apartment, Renderer},
};
use anyhow::{Context, Result, ensure};
use image::RgbImage;
use pulse_ui::egui::{self, ColorImage};
use std::{
    fs::File,
    io::{Read, Write},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, Sender},
    },
    thread,
};

const MAX_BYTES: usize = 128 << 20;
const PREVIEW: u32 = 2048;
const THUMB: u32 = 180;

pub enum Job {
    Open(PathBuf),
    Close,
    Preview(Arc<Page>, bool),
    Read(Vec<Arc<Page>>, String),
    Save(PathBuf, Book, Format),
    Text(PathBuf, String),
}

pub struct Loaded {
    pub path: PathBuf,
    pub bytes: u64,
    pub index: forms::Index,
    pub thumbnails: Vec<ColorImage>,
    pub languages: Vec<String>,
}

pub struct Images {
    pub preview: Option<ColorImage>,
    pub thumbnail: ColorImage,
}

pub enum Event {
    Progress(String, f32),
    Loaded(Loaded),
    Closed,
    Preview(Arc<Page>, Result<Images, String>),
    Read(Vec<(Arc<Page>, Arc<Readout>)>),
    Saved(PathBuf, bool),
    Cancelled,
    Failed(String),
}

pub struct Worker {
    jobs: Sender<Job>,
    events: Receiver<Event>,
    stop: Arc<AtomicBool>,
}

struct Notice {
    tx: Sender<Event>,
    stop: Arc<AtomicBool>,
    ctx: egui::Context,
}

impl Notice {
    fn post(&self, event: Event) {
        let _ = self.tx.send(event);
        self.ctx.request_repaint();
    }

    fn check(&self) -> Result<()> {
        ensure!(!self.stop.load(Ordering::Relaxed), "Cancelled");
        Ok(())
    }

    fn progress(&self, label: impl Into<String>, fraction: f32) -> Result<()> {
        self.check()?;
        self.post(Event::Progress(label.into(), fraction));
        Ok(())
    }
}

impl Worker {
    pub fn start(ctx: &egui::Context) -> Self {
        let (jobs, rx) = mpsc::channel();
        let (tx, events) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let notice = Notice {
            tx: tx.clone(),
            stop: stop.clone(),
            ctx: ctx.clone(),
        };
        let start = thread::Builder::new()
            .name("Paper document worker".into())
            .stack_size(8 << 20)
            .spawn(move || {
                if let Err(e) = run(rx, &notice) {
                    notice.post(Event::Failed(format!(
                        "Cannot start document processing: {e:#}"
                    )));
                }
            });
        if let Err(e) = start {
            let _ = tx.send(Event::Failed(format!("Cannot start worker: {e}")));
        }
        Self { jobs, events, stop }
    }

    pub fn send(&self, job: Job) -> bool {
        self.stop.store(false, Ordering::Relaxed);
        self.jobs.send(job).is_ok()
    }

    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }

    pub fn events(&self) -> impl Iterator<Item = Event> + '_ {
        self.events.try_iter()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn run(rx: Receiver<Job>, notice: &Notice) -> Result<()> {
    let _apartment = Apartment::start()?;
    let fonts = Fonts::load()?;
    let mut source = None;
    for job in rx {
        let preview = match &job {
            Job::Preview(page, _) => Some(page.clone()),
            _ => None,
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            perform(&mut source, &fonts, job, notice)
        }));
        let event = match result {
            Ok(Ok(event)) => event,
            failure => {
                let message = match failure {
                    Ok(Err(e)) => format!("{e:#}"),
                    _ => "Could not process the document. Try a fresh PDF export.".into(),
                };
                match preview {
                    Some(page) => Event::Preview(page, Err(message)),
                    None if notice.stop.load(Ordering::Relaxed) => Event::Cancelled,
                    None => Event::Failed(message),
                }
            }
        };
        notice.post(event);
    }
    Ok(())
}

struct Source {
    path: PathBuf,
    bytes: Vec<u8>,
    pdf: Renderer,
    cache: Option<(usize, RgbImage)>,
}

fn color(image: &RgbImage) -> ColorImage {
    ColorImage::from_rgb(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    )
}

impl Source {
    fn preview(&mut self, fonts: &Fonts, page: &Page, full: bool) -> Result<Images> {
        let base = if let (true, Some(index)) = (full, page.source) {
            if self.cache.as_ref().is_none_or(|(id, _)| *id != index) {
                self.cache = Some((index, self.pdf.page(index, PREVIEW)?));
            }
            self.cache.as_ref().unwrap().1.clone()
        } else {
            self.pdf.base(
                page.source,
                turned_size(page.size, page.turn),
                if full { PREVIEW } else { THUMB },
            )?
        };
        let image = paint::composite(fonts, page, base)?;
        let thumbnail = if full {
            let size = paint::pixels(&image) * (THUMB as f32 / PREVIEW as f32);
            color(&image::imageops::thumbnail(
                &image,
                size.x.round() as u32,
                size.y.round() as u32,
            ))
        } else {
            color(&image)
        };
        Ok(Images {
            preview: full.then(|| color(&image)),
            thumbnail,
        })
    }
}

fn open(path: PathBuf, fonts: &Fonts, notice: &Notice) -> Result<(Source, Loaded)> {
    notice.progress("Reading the original PDF", 0.)?;
    let file = File::open(&path).with_context(|| format!("Cannot open {}", path.display()))?;
    ensure!(file.metadata()?.is_file(), "Choose a regular PDF file.");
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() <= MAX_BYTES, "Choose a PDF up to 128 MiB.");
    notice.progress("Inspecting PDF fields and page sizes", 0.03)?;
    let doc = forms::parse(&bytes)?;
    let pdf = Renderer::open(&bytes)?;
    let index = forms::inspect(&doc, &pdf)?;
    drop(doc);
    let count = index.pages.len();
    let mut source = Source {
        path: std::path::absolute(&path)?,
        bytes,
        pdf,
        cache: None,
    };
    let mut thumbnails = Vec::with_capacity(count);
    for (i, page) in index.pages.iter().enumerate() {
        notice.progress(
            format!("Preparing page {} of {count}", i + 1),
            0.08 + 0.92 * i as f32 / count as f32,
        )?;
        thumbnails.push(
            source
                .preview(fonts, page, false)
                .with_context(|| format!("Cannot render page {}", i + 1))?
                .thumbnail,
        );
    }
    let loaded = Loaded {
        path,
        bytes: source.bytes.len() as u64,
        index,
        thumbnails,
        languages: ocr::languages().unwrap_or_default(),
    };
    notice.check()?;
    Ok((source, loaded))
}

fn perform(source: &mut Option<Source>, fonts: &Fonts, job: Job, notice: &Notice) -> Result<Event> {
    if let Job::Open(path) = job {
        let (next, loaded) = open(path, fonts, notice)?;
        *source = Some(next);
        return Ok(Event::Loaded(loaded));
    }
    if let Job::Close = job {
        *source = None;
        return Ok(Event::Closed);
    }
    let source = source.as_mut().context("Open a PDF first")?;
    match job {
        Job::Open(_) | Job::Close => unreachable!(),
        Job::Preview(page, full) => {
            let images = source.preview(fonts, &page, full)?;
            Ok(Event::Preview(page, Ok(images)))
        }
        Job::Read(pages, language) => {
            notice.progress("Starting Windows OCR", 0.)?;
            let reader = Reader::new(&language)?;
            let count = pages.len();
            let mut results = Vec::with_capacity(count);
            for (i, page) in pages.into_iter().enumerate() {
                notice.progress(
                    format!("Reading text · {} of {count}", i + 1),
                    i as f32 / count as f32,
                )?;
                let base =
                    source
                        .pdf
                        .base(page.source, turned_size(page.size, page.turn), reader.edge)?;
                let image = paint::composite(fonts, &page, base)?;
                notice.check()?;
                let result = reader.read(&image, page.size)?;
                results.push((page, Arc::new(result)));
            }
            notice.check()?;
            Ok(Event::Read(results))
        }
        Job::Save(path, book, format) => {
            ensure!(
                !path.try_exists()?
                    && !std::path::absolute(&path)?
                        .as_os_str()
                        .eq_ignore_ascii_case(source.path.as_os_str()),
                "Choose a new name separate from the original. Paper never overwrites files."
            );
            let count = book.pages.len();
            let progress = |i| {
                notice.progress(
                    format!("Building page {} of {count}", i + 1),
                    0.96 * i as f32 / count as f32,
                )
            };
            let mut document = match format {
                Format::Flat(dpi) => output::flat(&source.pdf, fonts, &book, dpi, progress)?,
                Format::Form => output::interactive(&source.bytes, fonts, &book, progress)?,
            };
            notice.progress("Writing the new PDF", 0.97)?;
            output::write_new(
                &path,
                "pdf",
                |w| Ok(document.save_to(w)?),
                || notice.check(),
            )?;
            Ok(Event::Saved(path, true))
        }
        Job::Text(path, text) => {
            notice.progress("Writing recognized text", 0.5)?;
            output::write_new(
                &path,
                "txt",
                |w| Ok(w.write_all(text.as_bytes())?),
                || notice.check(),
            )?;
            Ok(Event::Saved(path, false))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        model::{Content, Mark},
        tests::{fixture, image},
    };
    use pulse_ui::egui::{Rect, pos2};
    use std::time::Duration;

    #[test]
    fn worker_saves_open_snapshot_to_separate_path_after_source_disappears() -> Result<()> {
        let mut file = tempfile::Builder::new()
            .prefix("paper-workflow-")
            .suffix(".pdf")
            .tempfile_in(".")?;
        file.write_all(&fixture()?)?;
        let source = file.into_temp_path();
        let path = source.to_path_buf();
        let output = path.with_added_extension("copy.pdf");
        let worker = Worker::start(&egui::Context::default());
        let submit = |job| -> Result<Event> {
            ensure!(worker.send(job), "Worker stopped");
            loop {
                match worker.events.recv_timeout(Duration::from_secs(30))? {
                    Event::Progress(_, fraction) => assert!((0.0..=1.).contains(&fraction)),
                    other => return Ok(other),
                }
            }
        };
        let Event::Loaded(loaded) = submit(Job::Open(path.clone()))? else {
            anyhow::bail!("Could not load the synthetic PDF");
        };
        assert_eq!(loaded.thumbnails.len(), 2);
        source.close()?;
        let mut book = Book::new(loaded.index.pages);
        let mask = Rect::from_min_max(pos2(10., 30.), pos2(180., 80.));
        book.page_mut()
            .marks
            .push(Mark::new(mask, Content::Redact, [0; 3]));
        let format = Format::Flat(72);
        assert!(matches!(
            submit(Job::Save(path.clone(), book.clone(), format))?,
            Event::Failed(_)
        ));
        assert!(!path.try_exists()?);
        let Event::Saved(saved, true) = submit(Job::Save(output.clone(), book, format))? else {
            anyhow::bail!("The document worker did not save a PDF");
        };
        assert_eq!(saved, output);
        let copy = tempfile::TempPath::try_from_path(saved)?;
        let doc = lopdf::Document::load(&copy)?;
        let sheet = image(&doc, 1)?;
        assert_eq!(sheet.get_pixel(30, 40).0, [0; 3]);
        assert_eq!(sheet.get_pixel(265, 330).0, [0, 0, 255]);
        assert!(matches!(submit(Job::Close)?, Event::Closed));
        Ok(())
    }
}

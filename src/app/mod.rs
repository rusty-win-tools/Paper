mod canvas;
mod fields;
mod pages;
mod read;
mod tools;

#[cfg(test)]
mod tests;

use crate::{
    model::{self, Book, Content, Drawing, Edit, History, INKS, Mark, Page, Text},
    ocr::Readout,
    output::Format,
    worker::{Event, Job, Loaded, Worker},
};
use canvas::Canvas;
use pulse_ui::{
    Palette, Shell, badge, bold, card, eframe, egui::*, glyph_button, primary, section, small,
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

const EDIT: usize = 0;
const FIELDS: usize = 1;
const SIGN: usize = 2;
const REDACT: usize = 3;
const OCR: usize = 4;
const PAGES: usize = 5;
const EXPORT: usize = 6;
const TABS: &[(&str, &str)] = &[
    ("\u{e70f}", "Fill & edit"),
    ("\u{e9d5}", "Form fields"),
    ("\u{edfb}", "Sign"),
    ("\u{e72e}", "Redact"),
    ("\u{e8c1}", "Read text"),
    ("\u{e8a9}", "Pages"),
    ("\u{e74e}", "Save a copy"),
];

enum Action {
    Open,
    Close,
    Go(usize),
    Save,
    Text(String),
    Read(bool),
    Mask(Vec<(usize, Rect)>),
    Notice(String),
}

enum Confirm {
    Replace(PathBuf),
    Close,
    Quit,
    Redacted,
    Mask(Vec<(usize, Rect)>),
}

struct Progress {
    message: String,
    fraction: f32,
    stopping: bool,
}

pub struct Paper {
    shell: Shell,
    worker: Worker,
    editor: Option<Editor>,
    tab: usize,
    busy: Option<Progress>,
    preview_pending: bool,
    error: Option<String>,
    confirm: Option<Confirm>,
    quitting: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Tool {
    Select,
    Text,
    Replace,
    Check,
    Cross,
    Highlight,
    Pen,
    Signature,
    Redaction,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Selection {
    Mark(usize),
    Field(usize),
}

struct Editor {
    session: u64,
    path: PathBuf,
    bytes: u64,
    original_count: usize,
    skipped: usize,
    protected: bool,
    history: History,
    thumbnails: Vec<(Arc<Page>, TextureHandle)>,
    preview: Option<(Arc<Page>, TextureHandle)>,
    preview_error: Option<Arc<Page>>,
    canvas: Canvas,
    tab: usize,
    action: Option<Action>,
    tool: Tool,
    selected: Option<Selection>,
    focus: bool,
    color: [u8; 3],
    size: f32,
    width: f32,
    pad: Vec<Vec<Pos2>>,
    pad_input: bool,
    target: usize,
    insert: usize,
    filter: String,
    read: read::Results,
    format: Format,
    dpi: u32,
    saved: Option<PathBuf>,
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn texture(ctx: &Context, image: ColorImage) -> TextureHandle {
    ctx.load_texture("Paper page", image, TextureOptions::LINEAR)
}

impl Editor {
    fn new(ctx: &Context, loaded: Loaded) -> Self {
        let pages = loaded.index.pages;
        let thumbnails = pages
            .iter()
            .cloned()
            .zip(
                loaded
                    .thumbnails
                    .into_iter()
                    .map(|image| texture(ctx, image)),
            )
            .collect();
        Self {
            session: ctx.cumulative_frame_nr(),
            path: loaded.path,
            bytes: loaded.bytes,
            original_count: pages.len(),
            skipped: loaded.index.skipped,
            protected: loaded.index.protected,
            history: History::new(Book::new(pages)),
            thumbnails,
            preview: None,
            preview_error: None,
            canvas: Canvas::default(),
            tab: EDIT,
            action: None,
            tool: Tool::Select,
            selected: None,
            focus: false,
            color: INKS[0].1,
            size: 14.,
            width: 1.8,
            pad: Vec::new(),
            pad_input: false,
            target: 1,
            insert: 0,
            filter: String::new(),
            read: read::Results::new(loaded.languages),
            format: Format::Flat(180),
            dpi: 180,
            saved: None,
        }
    }

    fn book(&self) -> &Book {
        &self.history.book
    }

    fn page(&self) -> &Arc<Page> {
        self.book().page()
    }

    fn ready(&self) -> bool {
        self.preview
            .as_ref()
            .is_some_and(|(p, _)| Arc::ptr_eq(p, self.page()))
    }

    fn reset(&mut self) {
        self.select(None);
        self.canvas = Canvas::default();
        self.preview = None;
        self.preview_error = None;
        self.target = self.book().index + 1;
    }

    fn switch(&mut self, tab: usize) {
        if self.tab != tab {
            self.tab = tab;
            self.select(None);
            self.canvas.cancel();
            self.tool = match tab {
                REDACT => Tool::Redaction,
                SIGN => Tool::Signature,
                _ => Tool::Select,
            };
            self.target = self.book().index + 1;
        }
    }

    fn select(&mut self, selection: Option<Selection>) {
        self.selected = selection;
        self.history.end_group();
        self.focus = selection.is_some();
    }

    fn go(&mut self, index: usize) {
        if index < self.book().pages.len() && index != self.book().index {
            self.history.book.index = index;
            self.reset();
        }
    }

    fn thumbnail(&self, page: &Arc<Page>) -> Option<TextureId> {
        self.thumbnails
            .iter()
            .find(|(p, _)| Arc::ptr_eq(p, page))
            .map(|(_, t)| t.id())
    }

    fn next_preview(&mut self) -> Option<Job> {
        let pages = &self.history.book.pages;
        let live = |p: &Arc<Page>| pages.iter().any(|other| Arc::ptr_eq(p, other));
        self.thumbnails.retain(|(page, _)| live(page));
        self.read.retain(&self.history.book);
        let full = self.tab != PAGES;
        let page = if full {
            let current = self.page();
            if self
                .preview
                .as_ref()
                .is_some_and(|(p, _)| Arc::ptr_eq(p, current))
            {
                return None;
            }
            current
        } else {
            pages.iter().find(|p| self.thumbnail(p).is_none())?
        };
        if self
            .preview_error
            .as_ref()
            .is_some_and(|p| Arc::ptr_eq(p, page))
        {
            return None;
        }
        Some(Job::Preview(page.clone(), full))
    }

    fn undo(&mut self, redo: bool) {
        if redo {
            self.history.redo();
        } else {
            self.history.undo();
        }
        self.reset();
    }

    fn keyboard(&mut self, ctx: &Context) {
        let ctrl = |key| ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, key));
        let key = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        if ctrl(Key::Z) && self.history.can_undo() {
            self.undo(false);
        } else if (ctrl(Key::Y)
            || ctx.input_mut(|i| i.consume_key(Modifiers::CTRL | Modifiers::SHIFT, Key::Z)))
            && self.history.can_redo()
        {
            self.undo(true);
        }
        if key(Key::PageUp) {
            self.go(self.book().index.saturating_sub(1));
        }
        if key(Key::PageDown) {
            self.go(self.book().index + 1);
        }
        if key(Key::Escape) {
            self.select(None);
            self.canvas.cancel();
            self.tool = Tool::Select;
        }
        if self.tab == PAGES {
            if key(Key::Enter) {
                self.action = Some(Action::Go(EDIT));
            }
            if ctrl(Key::ArrowLeft) {
                self.move_page(self.book().index.saturating_sub(1));
            }
            if ctrl(Key::ArrowRight) {
                self.move_page(self.book().index + 1);
            }
        }
        if let Some(Selection::Mark(i)) = self.selected {
            if key(Key::Delete) {
                self.remove_mark(i);
            } else if ctrl(Key::D) {
                self.duplicate_mark(i);
            } else {
                for (arrow, delta) in [
                    (Key::ArrowLeft, -Vec2::X),
                    (Key::ArrowRight, Vec2::X),
                    (Key::ArrowUp, -Vec2::Y),
                    (Key::ArrowDown, Vec2::Y),
                ] {
                    if key(arrow) {
                        let rect = model::contain(
                            self.page().marks[i].rect.translate(delta),
                            self.page().size,
                        );
                        self.history
                            .change(None, |book| book.page_mut().marks[i].rect = rect);
                    }
                }
            }
        }
    }

    fn workspace(&mut self, ui: &mut Ui, t: Palette) {
        let (bounds, _) =
            ui.allocate_exact_size(ui.available_size().max(Vec2::splat(1.)), Sense::hover());
        let side = (bounds.width() * 0.34).clamp(264., 344.);
        let mut stage = bounds;
        stage.max.x -= side + 12.;
        let mut inspector = bounds;
        inspector.min.x = inspector.max.x - side;
        let mut region = |id, rect| {
            let mut child =
                ui.new_child(UiBuilder::new().id_salt((self.session, id)).max_rect(rect));
            child.set_clip_rect(rect.intersect(ui.clip_rect()));
            child
        };
        let mut left = region("stage", stage);
        let mut right = region("inspector", inspector);
        card(t)
            .inner_margin(Margin::same(10))
            .show(&mut left, |ui| {
                ui.set_min_size(ui.available_size());
                if self.tab == PAGES {
                    self.grid(ui, t);
                } else {
                    self.show_canvas(ui, t);
                }
            });
        card(t).show(&mut right, |ui| {
            ui.set_min_size(ui.available_size());
            ScrollArea::vertical()
                .id_salt(("inspector", self.tab))
                .auto_shrink([false; 2])
                .show(ui, |ui| match self.tab {
                    EDIT => self.tools(ui, t),
                    FIELDS => self.fields(ui, t),
                    SIGN => self.signature(ui, t),
                    REDACT => self.redact(ui, t),
                    OCR => self.reader(ui, t),
                    PAGES => self.organize(ui, t),
                    _ => self.export(ui, t),
                });
        });
    }
}

impl Paper {
    pub fn new(cc: &eframe::CreationContext<'_>, shell: Shell) -> Self {
        Self {
            shell,
            worker: Worker::start(&cc.egui_ctx),
            editor: None,
            tab: EDIT,
            busy: None,
            preview_pending: false,
            error: None,
            confirm: None,
            quitting: false,
        }
    }

    fn start(&mut self, job: Job) {
        if self.busy.is_some() {
            return;
        }
        self.error = None;
        if self.worker.send(job) {
            self.busy = Some(Progress {
                message: "Starting…".into(),
                fraction: 0.,
                stopping: false,
            });
        } else {
            self.error = Some("The document worker stopped. Restart Paper.".into());
        }
    }

    fn receive(&mut self, ctx: &Context) {
        for event in self.worker.events() {
            match event {
                Event::Progress(message, fraction) => {
                    if let Some(p) = &mut self.busy {
                        p.message = message;
                        p.fraction = fraction;
                    }
                    continue;
                }
                Event::Preview(page, images) => {
                    self.preview_pending = false;
                    if let Some(editor) = &mut self.editor {
                        match images {
                            Ok(images) => {
                                if let Some(image) = images.preview
                                    && Arc::ptr_eq(editor.page(), &page)
                                {
                                    editor.preview = Some((page.clone(), texture(ctx, image)));
                                }
                                if editor.thumbnail(&page).is_none() {
                                    editor
                                        .thumbnails
                                        .push((page, texture(ctx, images.thumbnail)));
                                }
                            }
                            Err(error) => {
                                self.error = Some(format!("Page preview: {error}"));
                                editor.preview_error = Some(page);
                            }
                        }
                    }
                    continue;
                }
                Event::Loaded(loaded) => {
                    self.editor = Some(Editor::new(ctx, loaded));
                    self.error = None;
                }
                Event::Closed => {
                    self.editor = None;
                    self.tab = EDIT;
                }
                Event::Read(results) => {
                    if let Some(editor) = &mut self.editor {
                        self.shell
                            .notice(format!("OCR finished · {} page(s)", results.len()));
                        editor.read.add(results);
                    }
                }
                Event::Saved(path, pdf) => {
                    if pdf && let Some(editor) = &mut self.editor {
                        editor.history.saved();
                        editor.saved = Some(path.clone());
                    }
                    self.shell.notice(format!("Saved {}", path.display()));
                }
                Event::Cancelled => self.shell.notice("Cancelled. No new file was saved."),
                Event::Failed(error) => self.error = Some(error),
            }
            self.busy = None;
        }
    }

    fn dirty(&self) -> bool {
        self.editor
            .as_ref()
            .is_some_and(|editor| editor.history.dirty())
    }

    fn open(&mut self, mut paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        if self.busy.is_some() || self.confirm.is_some() {
            self.shell
                .notice("Finish the current task, then drop the PDF again.");
            return;
        }
        if paths.len() != 1
            || !paths[0]
                .extension()
                .is_some_and(|s| s.eq_ignore_ascii_case("pdf"))
        {
            self.shell.notice("Open exactly one PDF file at a time.");
            return;
        }
        let path = paths.remove(0);
        if self.dirty() {
            self.confirm = Some(Confirm::Replace(path));
        } else {
            self.start(Job::Open(path));
        }
    }

    fn save(&mut self, frame: &eframe::Frame, text: Option<String>) {
        let Some(editor) = &self.editor else { return };
        let (ext, kind, suffix) = if text.is_some() {
            ("txt", "UTF-8 text", "OCR")
        } else {
            let suffix = if editor.book().redactions() > 0 {
                "redacted"
            } else if editor.format == Format::Form {
                "filled"
            } else {
                "copy"
            };
            ("pdf", "PDF", suffix)
        };
        let stem = editor
            .path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy();
        let mut picker = rfd::FileDialog::new()
            .set_parent(frame)
            .set_title("Save a new file · existing files are protected")
            .set_file_name(format!("{stem} - {suffix}.{ext}"))
            .add_filter(kind, &[ext]);
        if let Some(parent) = editor.path.parent() {
            picker = picker.set_directory(parent);
        }
        if let Some(mut path) = picker.save_file() {
            if path.extension().is_none() {
                path.set_extension(ext);
            }
            let job = match text {
                Some(text) => Job::Text(path, text),
                None => Job::Save(path, editor.book().clone(), editor.format),
            };
            self.start(job);
        }
    }

    fn act(&mut self, frame: &eframe::Frame, action: Action) {
        match action {
            Action::Open => {
                if let Some(path) = rfd::FileDialog::new()
                    .set_parent(frame)
                    .set_title("Open one PDF")
                    .add_filter("PDF", &["pdf"])
                    .pick_file()
                {
                    self.open(vec![path]);
                }
            }
            Action::Close => {
                if self.dirty() {
                    self.confirm = Some(Confirm::Close);
                } else {
                    self.start(Job::Close);
                }
            }
            Action::Go(tab) => self.tab = tab,
            Action::Read(all) => {
                if let Some(editor) = &self.editor {
                    let pages = if all {
                        editor.book().pages.clone()
                    } else {
                        vec![editor.page().clone()]
                    };
                    self.start(Job::Read(pages, editor.read.language.clone()));
                }
            }
            Action::Mask(rects) => self.confirm = Some(Confirm::Mask(rects)),
            Action::Save => {
                if self
                    .editor
                    .as_ref()
                    .is_some_and(|e| e.book().redactions() > 0)
                {
                    self.confirm = Some(Confirm::Redacted);
                } else {
                    self.save(frame, None);
                }
            }
            Action::Text(text) => self.save(frame, Some(text)),
            Action::Notice(message) => self.shell.notice(message),
        }
    }

    fn confirmation(&mut self, ctx: &Context, frame: &eframe::Frame) {
        let Some(prompt) = &self.confirm else { return };
        let (title, message, label) = match prompt {
            Confirm::Replace(path) => ("Discard edits?", format!("Open {} instead? Your unsaved changes will be lost.", file_name(path)), "Discard & open"),
            Confirm::Close => ("Close this PDF?", "Closing the document discards unsaved changes, the signature pad and OCR results.".to_owned(), "Discard & close PDF"),
            Confirm::Quit => ("Close Paper?", "Your edits have not been saved to a PDF copy.".to_owned(), "Discard & close"),
            Confirm::Redacted => ("Save redacted copy?", "Every page will be flattened. The black regions cannot be undone in the new PDF. Verify every occurrence, including other pages. The original is unchanged.".to_owned(), "Choose new file"),
            Confirm::Mask(matches) => ("Redact OCR matches?", format!("Add {} black boxes? OCR can miss or misplace words. Review each box before saving.", matches.len()), "Add boxes"),
        };
        let t = self.shell.t;
        let mut accept = false;
        if pulse_ui::dialog(ctx, t, title, |ui| {
            ui.label(message);
            ui.horizontal(|ui| {
                accept = primary(ui, t, label).clicked();
                ui.button("Cancel").clicked() || accept
            })
            .inner
        }) {
            let prompt = self.confirm.take().unwrap();
            if accept {
                match prompt {
                    Confirm::Replace(path) => self.start(Job::Open(path)),
                    Confirm::Close => self.start(Job::Close),
                    Confirm::Quit => {
                        self.quitting = true;
                        ctx.send_viewport_cmd(ViewportCommand::Close);
                    }
                    Confirm::Redacted => self.save(frame, None),
                    Confirm::Mask(rects) => {
                        if let Some(e) = &mut self.editor {
                            e.mask_matches(rects);
                            self.tab = REDACT;
                        }
                    }
                }
            }
        }
    }

    fn welcome(&self, ui: &mut Ui) -> Option<Action> {
        let t = self.shell.t;
        let mut action = None;
        ScrollArea::vertical().show(ui, |ui| {
            let pad = ((ui.available_height() - 328.) / 2.).max(16.);
            pulse_ui::panel(ui, t, |ui| {
                ui.vertical_centered(|ui| {
                    ui.add_space(pad);
                    ui.label(
                        RichText::new(TABS[self.tab].0)
                            .font(pulse_ui::symbol(48.))
                            .color(t.accent),
                    );
                    ui.heading("Open a PDF to get started");
                    ui.label(
                        [
                            "Fill in a form, correct text or draw directly on a page.",
                            "Enter values in standard PDF fields, or place your own text.",
                            "Draw a signature and place it on one or more pages.",
                            "Remove sensitive areas from a new, image-only PDF.",
                            "Use offline Windows OCR to copy, find and redact words.",
                            "Arrange thumbnails, rotate pages or insert blank sheets.",
                            "Review your changes before writing a separate file.",
                        ][self.tab],
                    );
                    ui.add_space(8.);
                    if primary(ui, t, "Open PDF…").clicked() {
                        action = Some(Action::Open);
                    }
                    ui.label(small(
                        t,
                        "Or drop a single PDF here   ·   Up to 128 MiB and 500 pages",
                    ));
                    ui.add_space(12.);
                    badge(
                        ui,
                        t,
                        "Local processing   ·   Originals are never overwritten",
                    );
                    ui.add_space(pad);
                });
            });
        });
        action
    }

    fn header(&mut self, ui: &mut Ui, action: &mut Option<Action>) {
        let t = self.shell.t;
        if let Some(editor) = &mut self.editor {
            pulse_ui::header(ui, TABS[self.tab].1, |ui| {
                ui.add_enabled_ui(self.busy.is_none(), |ui| {
                    if self.tab != EXPORT
                        && primary(ui, t, "Save copy…")
                            .on_hover_text("Review PDF export (Ctrl+S)")
                            .clicked()
                    {
                        *action = Some(Action::Go(EXPORT));
                    }
                    if ui
                        .button("Open…")
                        .on_hover_text("Open another PDF (Ctrl+O)")
                        .clicked()
                    {
                        *action = Some(Action::Open);
                    }
                    if glyph_button(ui, "\u{e711}", "Close document (Ctrl+W)").clicked() {
                        *action = Some(Action::Close);
                    }
                    if ui
                        .add_enabled_ui(editor.history.can_redo(), |ui| {
                            glyph_button(ui, "\u{e7a6}", "Redo (Ctrl+Y)")
                        })
                        .inner
                        .clicked()
                    {
                        editor.undo(true);
                    }
                    if ui
                        .add_enabled_ui(editor.history.can_undo(), |ui| {
                            glyph_button(ui, "\u{e7a7}", "Undo (Ctrl+Z)")
                        })
                        .inner
                        .clicked()
                    {
                        editor.undo(false);
                    }
                });
            });
            ui.horizontal(|ui| {
                if editor.history.dirty() {
                    badge(ui, t, "Unsaved");
                }
                ui.label(small(
                    t,
                    format!(
                        "{} pages   ·   {}",
                        editor.book().pages.len(),
                        pulse_ui::bytes(editor.bytes)
                    ),
                ));
                ui.add(Label::new(small(t, file_name(&editor.path))).truncate())
                    .on_hover_text(editor.path.display().to_string());
            });
        }
        if let Some(progress) = &mut self.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                if ui
                    .add_enabled(
                        !progress.stopping,
                        Button::new(if progress.stopping {
                            "Stopping…"
                        } else {
                            "Cancel"
                        }),
                    )
                    .clicked()
                {
                    self.worker.cancel();
                    progress.stopping = true;
                }
                ui.add(Label::new(&progress.message).truncate());
            });
            pulse_ui::meter(ui, t, progress.fraction, t.accent);
        }
        if let Some(error) = &self.error {
            let dismiss = ui
                .horizontal(|ui| {
                    let dismiss = ui.small_button("Dismiss").clicked();
                    ui.add(Label::new(RichText::new(error).color(t.danger)).truncate())
                        .on_hover_text(error);
                    dismiss
                })
                .inner;
            if dismiss {
                self.error = None;
            }
        }
    }
}

impl eframe::App for Paper {
    fn update(&mut self, ctx: &Context, frame: &mut eframe::Frame) {
        self.receive(ctx);
        if !self.quitting && ctx.input(|i| i.viewport().close_requested()) {
            if self.busy.is_some() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.shell
                    .notice("Wait for the current task or cancel it first.");
            } else if self.dirty() {
                ctx.send_viewport_cmd(ViewportCommand::CancelClose);
                self.confirm = Some(Confirm::Quit);
            }
        }
        self.shell.nav(
            ctx,
            &mut self.tab,
            TABS,
            "Ctrl+O   Open PDF\nCtrl+S    Save a copy",
        );
        self.open(pulse_ui::dropped(ctx));
        let mut action = None;
        if let Some(e) = &mut self.editor {
            e.switch(self.tab);
        }
        if self.confirm.is_none()
            && self.busy.is_none()
            && ctx.memory(|m| m.top_modal_layer().is_none())
        {
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::O)) {
                action = Some(Action::Open);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::S)) && self.editor.is_some() {
                action = Some(Action::Go(EXPORT));
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::W)) && self.editor.is_some() {
                action = Some(Action::Close);
            }
            if !ctx.wants_keyboard_input()
                && let Some(e) = &mut self.editor
            {
                e.keyboard(ctx);
            }
        }
        let t = self.shell.t;
        pulse_ui::body(t).show(ctx, |ui| {
            self.header(ui, &mut action);
            if self.busy.is_some() {
                ui.disable();
            }
            if let Some(editor) = &mut self.editor {
                editor.workspace(ui, t);
                action = action.take().or(editor.action.take());
            } else {
                action = action.take().or_else(|| self.welcome(ui));
            }
        });
        if let Some(action) = action
            && self.busy.is_none()
            && self.confirm.is_none()
        {
            self.act(frame, action);
            ctx.request_repaint();
        }
        self.confirmation(ctx, frame);
        if self.busy.is_none()
            && !self.preview_pending
            && let Some(editor) = &mut self.editor
            && let Some(job) = editor.next_preview()
        {
            self.preview_pending = self.worker.send(job);
            if !self.preview_pending {
                self.error = Some("The document worker stopped. Restart Paper.".into());
            }
        }
        self.shell.finish(ctx);
    }
}

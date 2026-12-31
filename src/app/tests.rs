use super::*;
use crate::forms;
use pulse_ui::egui::Event as Input;

struct Harness {
    ctx: Context,
    editor: Editor,
    colors: Palette,
}

impl Harness {
    fn new() -> Self {
        let ctx = Context::default();
        pulse_ui::fonts(&ctx);
        let colors = Palette::new(false, "Paper");
        colors.apply(&ctx, false);
        let page = Arc::new(Page::blank(vec2(300., 400.)));
        let mut editor = Editor::new(
            &ctx,
            Loaded {
                path: PathBuf::from("synthetic.pdf"),
                bytes: 0,
                index: forms::Index {
                    pages: vec![page.clone()],
                    skipped: 0,
                    protected: false,
                },
                thumbnails: vec![ColorImage::filled([75, 100], Color32::WHITE)],
                languages: Vec::new(),
            },
        );
        editor.preview = Some((page, editor.thumbnails[0].1.clone()));
        Self {
            ctx,
            editor,
            colors,
        }
    }

    fn frame(&mut self, events: Vec<Input>) -> Rect {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(698., 450.))),
            events,
            ..Default::default()
        };
        let rendered = self.ctx.run(input, |ctx| {
            pulse_ui::body(self.colors).show(ctx, |ui| self.editor.workspace(ui, self.colors));
        });
        let texture = self.editor.thumbnails[0].1.id();
        rendered
            .shapes
            .iter()
            .find_map(|clipped| match &clipped.shape {
                Shape::Mesh(m) if m.texture_id == texture => Some(m.calc_bounds()),
                _ => None,
            })
            .expect("Page image must be visible at compact window sizes")
    }

    fn press(&mut self, pos: Pos2, pressed: bool) {
        self.frame(vec![
            Input::PointerMoved(pos),
            Input::PointerButton {
                pos,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            },
        ]);
    }
}

#[test]
fn drag_in_canvas_marks_exact_page_coordinates_and_invalidates_export_preview() {
    let mut ui = Harness::new();
    ui.editor.switch(REDACT);
    let page = ui.frame(Vec::new());
    let start = page.min + page.size() * vec2(0.7, 0.4);
    let end = page.min + page.size() * vec2(0.2, 0.3);
    ui.press(start, true);
    ui.frame(vec![Input::PointerMoved(end)]);
    ui.press(end, false);
    assert_eq!(ui.editor.book().redactions(), 1);
    let mask = ui.editor.page().marks[0].rect;
    assert!(mask.min.distance(pos2(60., 120.)) < 0.2);
    assert!(mask.max.distance(pos2(210., 160.)) < 0.2);
    assert!(!ui.editor.ready());
    ui.editor.undo(false);
    assert_eq!(ui.editor.book().redactions(), 0);
}

#[test]
fn clicking_page_with_text_tool_focuses_new_text_and_accepts_typing() {
    let mut ui = Harness::new();
    ui.editor.tool = Tool::Text;
    let page = ui.frame(Vec::new());
    ui.press(page.center(), true);
    ui.press(page.center(), false);
    ui.frame(vec![Input::Text("Synthetic entry".to_owned())]);
    let Content::Text(text) = &ui.editor.page().marks[0].content else {
        panic!("Expected text mark");
    };
    assert_eq!(text.body, "Synthetic entry");
    assert!(ui.editor.book().validate().is_ok());
}

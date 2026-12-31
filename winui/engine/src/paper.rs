// The shared PDF modules only need the geometry types, not the classic UI.
extern crate self as pulse_ui;
pub use emath as egui;

#[path = r"..\..\..\src\forms.rs"]
pub mod forms;
#[path = r"..\..\..\src\model.rs"]
pub mod model;
#[path = r"..\..\..\src\ocr.rs"]
pub mod ocr;
#[path = r"..\..\..\src\output.rs"]
pub mod output;
#[path = r"..\..\..\src\paint.rs"]
pub mod paint;
#[path = r"..\..\..\src\render.rs"]
pub mod render;

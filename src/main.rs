#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod forms;
mod model;
mod ocr;
mod output;
mod paint;
mod render;
mod worker;

#[cfg(test)]
mod tests;

fn main() {
    pulse_ui::run("Paper", app::Paper::new);
}

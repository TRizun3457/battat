use crate::ui::app::app;

pub mod adaptive;
pub mod comms;
pub mod error;
pub mod geodata;
pub mod import;
pub mod preprocess;
pub mod storage;
pub mod ui;
pub mod xray_dl;

pub const TITLE_NAME: &str = "Battat";

fn main() {
    pretty_env_logger::formatted_builder()
        .filter_level(log::LevelFilter::Info)
        .parse_default_env()
        .init();

    let app = app().expect("app should be built successfully");
    app.run().expect("app should run successfully");
}

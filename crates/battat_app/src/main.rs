use std::process;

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

    let app = match app() {
        Ok(app) => app,
        Err(err) => {
            log::error!("unable to start application: {err}");
            process::exit(1);
        }
    };

    if let Err(err) = app.run() {
        log::error!("application error: {err}");
        process::exit(1);
    }
}

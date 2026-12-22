use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use battat_ipc::core::IpcResponse;
use iced::{Application, Element, Program, Subscription, Task, Theme, keyboard, widget::button};

use crate::{
    TITLE_NAME,
    comms::{start_server, stop_daemon, toggle_connection, wait_for_daemon},
    error::AppError,
    geodata,
    import::parse_clipboard,
    storage::{
        file::{export_data, export_settings, import_data, resolve_config_path},
        model::PersistentDataInternal,
        theme::theme_from_str,
    },
    ui::{
        main_page::main_page,
        message::BattatMessage,
        state::{BattatState, ImportStatus, XrayStatus},
    },
    xray_dl::{XrayEvent, install_task},
};

pub type ButtonStyle = fn(&Theme, button::Status) -> button::Style;

pub fn app() -> Result<
    Application<impl Program<State = BattatState, Message = BattatMessage, Theme = Theme>>,
    AppError,
> {
    let data = import_data()?;

    let app = iced::application(boot, update, view)
        .subscription(subscription)
        .theme(theme_from_str(&data.settings.theme))
        .title(TITLE_NAME);

    Ok(app)
}

#[expect(clippy::absolute_paths, reason = "would reduce readability")]
fn subscription(state: &BattatState) -> Subscription<BattatMessage> {
    let paste = keyboard::listen().filter_map(|event| match event {
        keyboard::Event::KeyPressed { key, modifiers, .. }
            if modifiers.command()
                && matches!(key.as_ref(), keyboard::Key::Character("v" | "V")) =>
        {
            Some(BattatMessage::ImportClipboard)
        }
        _ => None,
    });

    let tick = if state.connected_at.is_some() {
        iced::time::every(Duration::from_secs(1)).map(|_| BattatMessage::Tick)
    } else {
        Subscription::none()
    };

    Subscription::batch([paste, tick])
}

pub fn boot() -> (BattatState, Task<BattatMessage>) {
    let (persistance, load_error) = match import_data() {
        Ok(data) => (data, None),
        Err(err) => {
            log::error!("unable to load saved data: {err}");
            (
                PersistentDataInternal::default(),
                Some(format!("Failed to load saved data: {err}")),
            )
        }
    };
    let configured_xray = configured_xray_path(&persistance);
    let selected_server = persistance.selected_server_index();

    let state = BattatState {
        persistance,
        selected_server,
        last_error: load_error,
        ..Default::default()
    };

    let tasks = [
        Task::perform(wait_for_daemon(), |resp| {
            BattatMessage::DaemonReady(resp.map_err(|err| err.to_string()))
        }),
        install_task(configured_xray),
    ];

    (state, Task::batch(tasks))
}

fn sync_selected_server(state: &mut BattatState) {
    state.persistance.settings.selected_server_hash = state
        .selected_server
        .and_then(|index| state.persistance.servers.get(index))
        .map(|server| server.json_hash.clone());
}

fn save_selection(state: &mut BattatState) {
    sync_selected_server(state);

    if let Err(err) = export_settings(&state.persistance.settings) {
        log::error!("unable to save selected server: {err}");
        state.last_error = Some(format!("Failed to save selected server: {err}"));
    }
}

fn delete_selected_server(state: &mut BattatState, index: usize) {
    if index >= state.persistance.servers.len() {
        state.selected_server = state.persistance.selected_server_index();
        return;
    }

    state.persistance.servers.remove(index);

    state.selected_server = if state.persistance.servers.is_empty() {
        None
    } else {
        Some(index.min(state.persistance.servers.len() - 1))
    };

    sync_selected_server(state);

    if let Err(err) = export_data(&state.persistance) {
        log::error!("unable to save deleted server: {err}");
        state.last_error = Some(format!("Failed to save deleted server: {err}"));
    }
}

fn request_delete(state: &mut BattatState) -> Task<BattatMessage> {
    if state.pending_delete.is_some() {
        return Task::none();
    }

    let Some(index) = state.selected_server else {
        state.last_error = Some("No server selected".to_string());
        return Task::none();
    };

    if state.connected_at.is_none() {
        delete_selected_server(state, index);
        return Task::none();
    }

    state.pending_delete = Some(index);
    state.is_synced = false;
    state.last_error = None;

    Task::perform(stop_daemon(), |result| {
        BattatMessage::DeleteSelectedServerStopped(result.map_err(|err| err.to_string()))
    })
}

fn finish_delete(state: &mut BattatState, result: Result<IpcResponse, String>) {
    let Some(index) = state.pending_delete.take() else {
        return;
    };

    state.is_synced = true;

    match result {
        Ok(IpcResponse::Stopped) => {
            state.connected_at = None;
            state.last_error = None;
            delete_selected_server(state, index);
        }
        Ok(IpcResponse::Error(err)) | Err(err) => {
            log::error!("unable to stop daemon before deleting server: {err}");
            state.last_error = Some(err);
        }
        Ok(IpcResponse::Running { .. }) => {
            state.last_error = Some("Daemon is still running; server was not deleted".to_string());
        }
    }
}

fn configured_xray_path(persistance: &PersistentDataInternal) -> Option<PathBuf> {
    persistance.settings.xray_path.as_deref().map(|path| {
        resolve_config_path(path).unwrap_or_else(|err| {
            log::error!("unable to resolve xray path {path:?}: {err}");
            PathBuf::from(path)
        })
    })
}

fn current_xray_path(state: &BattatState) -> Option<PathBuf> {
    state.xray_path.clone()
}

fn prepare_asset_dir(state: &BattatState, xray_path: &Path) -> Result<Option<String>, AppError> {
    geodata::resolve_asset_dir(&state.persistance.settings, xray_path)
        .map(|dir| dir.map(|path| path.to_string_lossy().into_owned()))
}

#[expect(
    clippy::cast_precision_loss,
    reason = "progress is displayed as a percentage and does not need full precision"
)]
fn on_xray_event(state: &mut BattatState, event: XrayEvent) {
    match event {
        XrayEvent::Downloading { downloaded, total } => {
            let progress = total
                .filter(|total| *total > 0)
                .map_or(0.0, |total| downloaded as f32 / total as f32)
                .clamp(0.0, 1.0);

            state.xray_status = XrayStatus::Downloading { progress };
        }
        XrayEvent::Verifying | XrayEvent::Extracting => {
            state.xray_status = XrayStatus::Installing;
        }
        XrayEvent::Ready(path) => {
            state.xray_status = XrayStatus::Ready;
            state.xray_path = Some(path);
            state.last_error = None;
        }
        XrayEvent::Failed(err) => {
            log::error!("xray installation failed: {err}");
            state.xray_status = XrayStatus::Failed(err);
            state.xray_path = None;
        }
    }
}

fn import_clipboard(state: &mut BattatState, text: &str) {
    let result = match parse_clipboard(text) {
        Ok(result) => result,
        Err(err) => {
            let errors = err.to_string().lines().map(str::to_string).collect();

            state.import_status = Some(ImportStatus::Error(errors));
            return;
        }
    };

    let mut imported = 0_usize;
    let mut duplicates = 0_usize;
    let mut errors = result.errors;

    for server in result.servers {
        match state.persistance.import_server(server) {
            Ok(true) => imported += 1,
            Ok(false) => duplicates += 1,
            Err(err) => errors.push(err.to_string()),
        }
    }

    if imported > 0 {
        if state.selected_server.is_none() {
            state.selected_server = Some(0);
        }

        sync_selected_server(state);

        if let Err(err) = export_data(&state.persistance) {
            log::error!("unable to save imported servers: {err}");
            errors.push(format!("Failed to save imported servers: {err}"));
        }
    }

    state.import_status = Some(if !errors.is_empty() {
        if imported > 0 || duplicates > 0 {
            ImportStatus::Partial {
                imported,
                duplicates,
                errors,
            }
        } else {
            ImportStatus::Error(errors)
        }
    } else if imported > 0 {
        ImportStatus::Success(if duplicates > 0 {
            format!("Imported {imported} server(s), skipped {duplicates} duplicate(s)")
        } else {
            format!("Imported {imported} server(s)")
        })
    } else if duplicates > 0 {
        ImportStatus::Partial {
            imported: 0,
            duplicates,
            errors: Vec::new(),
        }
    } else {
        ImportStatus::Success("Nothing to import".to_string())
    });
}

#[expect(
    clippy::too_many_lines,
    clippy::absolute_paths,
    reason = "all messages are handled together so state transitions stay easy to follow"
)]
pub fn update(state: &mut BattatState, message: BattatMessage) -> Task<BattatMessage> {
    match message {
        BattatMessage::SetProxyMode(proxy_mode) => state.proxy_mode = proxy_mode,
        BattatMessage::Dummy | BattatMessage::Tick => {}
        BattatMessage::XrayEvent(event) => on_xray_event(state, event),
        BattatMessage::ImportClipboard => {
            state.import_status = None;

            return iced::clipboard::read().map(BattatMessage::ClipboardContents);
        }
        BattatMessage::ClipboardContents(None) => {
            state.import_status = Some(ImportStatus::EmptyClipboard);
        }
        BattatMessage::ClipboardContents(Some(text)) => {
            if text.trim().is_empty() {
                state.import_status = Some(ImportStatus::EmptyClipboard);
            } else {
                import_clipboard(state, &text);
            }
        }
        BattatMessage::DismissImportStatus => state.import_status = None,
        BattatMessage::DeleteSelectedServer => return request_delete(state),
        BattatMessage::DeleteSelectedServerStopped(result) => finish_delete(state, result),
        BattatMessage::RetryXrayDownload => {
            state.xray_status = XrayStatus::Checking;
            state.last_error = None;

            let configured_xray = configured_xray_path(&state.persistance);

            return install_task(configured_xray);
        }
        BattatMessage::ToggleConnection => {
            if !state.xray_ready() {
                return Task::none();
            }

            let Some(index) = state.selected_server else {
                state.last_error = Some("No server selected".to_string());
                return Task::none();
            };

            let Some(server) = state.persistance.servers.get(index) else {
                state.selected_server = None;
                sync_selected_server(state);
                state.last_error = Some("No server selected".to_string());
                return Task::none();
            };

            let xray_config = server.serialized_json.clone();

            let Some(xray_path) = current_xray_path(state) else {
                state.last_error = Some("xray path is not initialized".to_string());
                return Task::none();
            };

            let asset_dir = match prepare_asset_dir(state, &xray_path) {
                Ok(asset_dir) => asset_dir,
                Err(err) => {
                    state.last_error = Some(err.to_string());
                    return Task::none();
                }
            };

            let xray_path = xray_path.to_string_lossy().into_owned();

            state.last_error = None;
            state.is_synced = false;

            return Task::perform(
                toggle_connection(state.connected_at, xray_path, xray_config, asset_dir),
                |resp| BattatMessage::DaemonReady(resp.map_err(|err| err.to_string())),
            );
        }
        BattatMessage::SwitchServer(index) => {
            if !state.xray_ready() {
                return Task::none();
            }

            let Some(server) = state.persistance.servers.get(index) else {
                state.last_error = Some("Selected server no longer exists".to_string());
                return Task::none();
            };

            let xray_config = server.serialized_json.clone();

            state.selected_server = Some(index);
            save_selection(state);

            if state.connected_at.is_some() {
                let Some(xray_path) = current_xray_path(state) else {
                    state.last_error = Some("xray path is not initialized".to_string());
                    return Task::none();
                };

                let asset_dir = match prepare_asset_dir(state, &xray_path) {
                    Ok(asset_dir) => asset_dir,
                    Err(err) => {
                        state.last_error = Some(err.to_string());
                        return Task::none();
                    }
                };

                let xray_path = xray_path.to_string_lossy().into_owned();

                state.last_error = None;
                state.is_synced = false;

                return Task::perform(start_server(xray_path, xray_config, asset_dir), |resp| {
                    BattatMessage::DaemonReady(resp.map_err(|err| err.to_string()))
                });
            }
        }
        BattatMessage::DaemonReady(result) => {
            state.is_synced = true;

            let resp = match result {
                Ok(resp) => resp,
                Err(err) => {
                    log::error!("daemon request failed: {err}");
                    state.last_error = Some(err);
                    return Task::none();
                }
            };

            match resp {
                IpcResponse::Error(err) => {
                    log::error!("daemon returned an error: {err}");
                    state.last_error = Some(err);
                }
                IpcResponse::Stopped => {
                    state.connected_at = None;
                    state.last_error = None;
                }
                IpcResponse::Running {
                    started_at,
                    pid,
                    config_hash_b64,
                } => {
                    if let Some(index) = state.persistance.server_index_by_hash(&config_hash_b64) {
                        state.selected_server = Some(index);
                        save_selection(state);
                    }

                    log::info!("daemon running: pid={pid}");
                    state.connected_at = Some(started_at);
                    state.last_error = None;
                }
            }
        }
    }

    Task::none()
}

pub fn view(state: &BattatState) -> Element<'_, BattatMessage> {
    main_page(state)
}

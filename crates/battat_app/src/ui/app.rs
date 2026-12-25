use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use battat_ipc::core::IpcResponse;
use iced::{Application, Element, Program, Subscription, Task, Theme, keyboard, widget::button};

use crate::{
    TITLE_NAME,
    comms::{ping_daemon, start_server, stop_daemon, toggle_connection, wait_for_daemon},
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
        sync_generation: 1,
        ..Default::default()
    };
    let generation = state.sync_generation;

    let tasks = [
        Task::perform(wait_for_daemon(), move |resp| BattatMessage::DaemonReady {
            generation,
            result: resp.map_err(|err| err.to_string()),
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

fn next_sync_generation(state: &mut BattatState) -> u64 {
    state.sync_generation = state.sync_generation.wrapping_add(1);
    if state.sync_generation == 0 {
        state.sync_generation = 1;
    }
    state.sync_generation
}

fn delete_selected_server(state: &mut BattatState, index: usize) -> Result<(), AppError> {
    delete_selected_server_with(state, index, export_data)
}

fn delete_selected_server_with<S>(
    state: &mut BattatState,
    index: usize,
    save: S,
) -> Result<(), AppError>
where
    S: FnOnce(&PersistentDataInternal) -> Result<(), AppError>,
{
    if index >= state.persistance.servers.len() {
        return Err(AppError::InvalidStateError(
            "selected server no longer exists",
        ));
    }

    let previous_selection = state.selected_server;
    let previous_hash = state.persistance.settings.selected_server_hash.clone();
    let removed = state.persistance.servers.remove(index);

    state.selected_server = if state.persistance.servers.is_empty() {
        None
    } else {
        Some(index.min(state.persistance.servers.len() - 1))
    };
    sync_selected_server(state);

    if let Err(err) = save(&state.persistance) {
        state.persistance.servers.insert(index, removed);
        state.selected_server = previous_selection;
        state.persistance.settings.selected_server_hash = previous_hash;
        return Err(err);
    }

    Ok(())
}

fn refuse_unsynced(state: &mut BattatState, action: &str) -> Task<BattatMessage> {
    state.is_synced = false;
    state.last_error = Some(format!(
        "Daemon state is not synchronized; verify it before {action}"
    ));
    Task::none()
}

fn request_delete(state: &mut BattatState) -> Task<BattatMessage> {
    request_delete_with(state, delete_selected_server)
}

fn request_delete_with<D>(state: &mut BattatState, delete: D) -> Task<BattatMessage>
where
    D: FnOnce(&mut BattatState, usize) -> Result<(), AppError>,
{
    if !state.is_synced {
        return refuse_unsynced(state, "deleting a server");
    }

    if state.pending_delete.is_some() {
        return Task::none();
    }

    let Some(index) = state.selected_server else {
        state.last_error = Some("No server selected".to_string());
        return Task::none();
    };

    if state.connected_at.is_none() {
        if let Err(err) = delete(state, index) {
            log::error!("unable to save deleted server: {err}");
            state.last_error = Some(format!("Failed to save deleted server: {err}"));
        }
        return Task::none();
    }

    let generation = next_sync_generation(state);
    state.pending_delete = Some(index);
    state.is_synced = false;
    state.last_error = None;

    Task::perform(stop_daemon(), move |result| {
        BattatMessage::DeleteSelectedServerStopped {
            generation,
            result: result.map_err(|err| err.to_string()),
        }
    })
}

fn daemon_status_task(state: &mut BattatState) -> Task<BattatMessage> {
    let generation = next_sync_generation(state);
    Task::perform(ping_daemon(), move |resp| BattatMessage::DaemonStatus {
        generation,
        result: resp.map_err(|err| err.to_string()),
    })
}

fn finish_delete(
    state: &mut BattatState,
    result: Result<IpcResponse, String>,
) -> Task<BattatMessage> {
    finish_delete_with(state, result, export_data)
}

fn finish_delete_with<S>(
    state: &mut BattatState,
    result: Result<IpcResponse, String>,
    save: S,
) -> Task<BattatMessage>
where
    S: FnOnce(&PersistentDataInternal) -> Result<(), AppError>,
{
    let Some(index) = state.pending_delete else {
        return Task::none();
    };

    match result {
        Ok(IpcResponse::Stopped) => {
            state.pending_delete = None;
            state.connected_at = None;
            match delete_selected_server_with(state, index, save) {
                Ok(()) => {
                    state.last_error = None;
                    state.is_synced = true;
                    Task::none()
                }
                Err(err) => {
                    log::error!("unable to save deleted server: {err}");
                    state.is_synced = false;
                    state.last_error = Some(format!("Failed to save deleted server: {err}"));
                    Task::none()
                }
            }
        }
        Ok(IpcResponse::Error(err)) | Err(err) => {
            state.pending_delete = None;
            state.is_synced = false;
            log::error!("unable to stop daemon before deleting server: {err}");
            state.last_error = Some(err);
            daemon_status_task(state)
        }
        Ok(IpcResponse::Running { .. }) => {
            state.pending_delete = None;
            state.is_synced = false;
            state.last_error = Some("Daemon is still running; server was not deleted".to_string());
            daemon_status_task(state)
        }
    }
}

fn apply_daemon_result(
    state: &mut BattatState,
    generation: u64,
    result: Result<IpcResponse, String>,
    reconcile_on_failure: bool,
    clear_error_on_success: bool,
) -> Task<BattatMessage> {
    if generation != state.sync_generation {
        log::debug!("ignoring stale daemon response from generation {generation}");
        return Task::none();
    }

    let resp = match result {
        Ok(resp) => resp,
        Err(err) => {
            log::error!("daemon request failed: {err}");
            state.is_synced = false;
            state.last_error = Some(err);
            return if reconcile_on_failure {
                daemon_status_task(state)
            } else {
                Task::none()
            };
        }
    };

    match resp {
        IpcResponse::Error(err) => {
            log::error!("daemon returned an error: {err}");
            state.is_synced = false;
            state.last_error = Some(err);
            if reconcile_on_failure {
                daemon_status_task(state)
            } else {
                Task::none()
            }
        }
        IpcResponse::Stopped => {
            state.connected_at = None;
            if clear_error_on_success {
                state.last_error = None;
            }
            state.is_synced = true;
            Task::none()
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
            if clear_error_on_success {
                state.last_error = None;
            }
            state.is_synced = true;
            Task::none()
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
            if !state.is_synced {
                return refuse_unsynced(state, "importing servers");
            }

            state.import_status = None;

            return iced::clipboard::read().map(BattatMessage::ClipboardContents);
        }
        BattatMessage::ClipboardContents(None) => {
            state.import_status = Some(ImportStatus::EmptyClipboard);
        }
        BattatMessage::ClipboardContents(Some(text)) => {
            if !state.is_synced {
                return refuse_unsynced(state, "importing servers");
            }

            if text.trim().is_empty() {
                state.import_status = Some(ImportStatus::EmptyClipboard);
            } else {
                import_clipboard(state, &text);
            }
        }
        BattatMessage::DismissImportStatus => state.import_status = None,
        BattatMessage::DeleteSelectedServer => return request_delete(state),
        BattatMessage::DeleteSelectedServerStopped { generation, result } => {
            if generation != state.sync_generation {
                log::debug!("ignoring stale delete response from generation {generation}");
                return Task::none();
            }
            return finish_delete(state, result);
        }
        BattatMessage::RetryXrayDownload => {
            state.xray_status = XrayStatus::Checking;
            state.last_error = None;

            let configured_xray = configured_xray_path(&state.persistance);

            return install_task(configured_xray);
        }
        BattatMessage::ToggleConnection => {
            if !state.is_synced {
                return refuse_unsynced(state, "changing the connection");
            }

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
            let generation = next_sync_generation(state);

            state.last_error = None;
            state.is_synced = false;

            return Task::perform(
                toggle_connection(state.connected_at, xray_path, xray_config, asset_dir),
                move |resp| BattatMessage::DaemonReady {
                    generation,
                    result: resp.map_err(|err| err.to_string()),
                },
            );
        }
        BattatMessage::SwitchServer(index) => {
            if !state.is_synced {
                return refuse_unsynced(state, "switching servers");
            }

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
                let generation = next_sync_generation(state);

                state.last_error = None;
                state.is_synced = false;

                return Task::perform(
                    start_server(xray_path, xray_config, asset_dir),
                    move |resp| BattatMessage::DaemonReady {
                        generation,
                        result: resp.map_err(|err| err.to_string()),
                    },
                );
            }

            let _ = next_sync_generation(state);
        }
        BattatMessage::DaemonReady { generation, result } => {
            return apply_daemon_result(state, generation, result, true, true);
        }
        BattatMessage::DaemonStatus { generation, result } => {
            return apply_daemon_result(state, generation, result, false, false);
        }
        BattatMessage::ReconcileDaemon => {
            state.pending_delete = None;
            state.is_synced = false;
            state.last_error = None;
            return daemon_status_task(state);
        }
    }

    Task::none()
}

pub fn view(state: &BattatState) -> Element<'_, BattatMessage> {
    main_page(state)
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;
    use crate::storage::model::ServerInternal;

    fn synced_state() -> BattatState {
        BattatState {
            is_synced: true,
            sync_generation: 1,
            ..Default::default()
        }
    }

    #[test]
    fn daemon_ready_failures_keep_controls_gated_and_report_error() {
        let cases = [
            Err("daemon request timed out".to_string()),
            Ok(IpcResponse::Error("unable to start xray".to_string())),
        ];

        for result in cases {
            let mut state = BattatState {
                connected_at: Some(42),
                sync_generation: 1,
                ..Default::default()
            };
            let generation = state.sync_generation;

            let _task = update(
                &mut state,
                BattatMessage::DaemonReady { generation, result },
            );

            assert!(!state.is_synced);
            assert_eq!(state.connected_at, Some(42));
            assert!(state.last_error.is_some());
            assert!(
                state.sync_generation > generation,
                "failure should schedule a fresh reconciliation generation"
            );
        }
    }

    #[test]
    fn daemon_status_failure_stays_gated_without_scheduling_loop() {
        let mut state = BattatState {
            last_error: Some("previous error".to_string()),
            sync_generation: 1,
            ..Default::default()
        };
        let generation = state.sync_generation;

        let _task = update(
            &mut state,
            BattatMessage::DaemonStatus {
                generation,
                result: Err("still unreachable".to_string()),
            },
        );

        assert!(!state.is_synced);
        assert_eq!(state.last_error.as_deref(), Some("still unreachable"));
        assert_eq!(
            state.sync_generation, generation,
            "failed status reconciliation must not schedule another request"
        );
    }

    #[test]
    fn daemon_ready_success_updates_state_before_marking_synced() {
        let mut state = BattatState {
            connected_at: Some(42),
            last_error: Some("old error".to_string()),
            sync_generation: 1,
            ..Default::default()
        };
        let generation = state.sync_generation;

        let _task = update(
            &mut state,
            BattatMessage::DaemonReady {
                generation,
                result: Ok(IpcResponse::Stopped),
            },
        );
        assert_eq!(state.connected_at, None);
        assert_eq!(state.last_error, None);
        assert!(state.is_synced);

        state.is_synced = false;
        let generation = next_sync_generation(&mut state);
        let _task = update(
            &mut state,
            BattatMessage::DaemonReady {
                generation,
                result: Ok(IpcResponse::Running {
                    started_at: 123,
                    pid: 7,
                    config_hash_b64: "unknown-hash".to_string(),
                }),
            },
        );
        assert_eq!(state.connected_at, Some(123));
        assert_eq!(state.last_error, None);
        assert!(state.is_synced);
    }

    #[test]
    fn failed_delete_does_not_sync_or_delete_and_can_be_retried() {
        let cases = [
            Err("stop request failed".to_string()),
            Ok(IpcResponse::Error("stop failed".to_string())),
            Ok(IpcResponse::Running {
                started_at: 100,
                pid: 9,
                config_hash_b64: String::new(),
            }),
        ];

        for result in cases {
            let mut state = BattatState {
                pending_delete: Some(0),
                connected_at: Some(100),
                is_synced: true,
                sync_generation: 1,
                ..Default::default()
            };
            let generation = state.sync_generation;

            let _task = update(
                &mut state,
                BattatMessage::DeleteSelectedServerStopped { generation, result },
            );

            assert_eq!(state.pending_delete, None);
            assert_eq!(state.connected_at, Some(100));
            assert!(!state.is_synced);
            assert!(state.last_error.is_some());
            assert!(state.persistance.servers.is_empty());
            assert!(state.sync_generation > generation);
        }

        let mut state = BattatState {
            pending_delete: Some(0),
            connected_at: Some(100),
            is_synced: true,
            sync_generation: 1,
            ..Default::default()
        };
        let generation = state.sync_generation;

        let _task = update(
            &mut state,
            BattatMessage::DeleteSelectedServerStopped {
                generation,
                result: Err("timeout".to_string()),
            },
        );
        assert!(!state.is_synced);
        assert_eq!(state.pending_delete, None);

        let generation = state.sync_generation;
        let _task = update(
            &mut state,
            BattatMessage::DaemonStatus {
                generation,
                result: Ok(IpcResponse::Stopped),
            },
        );
        assert!(state.is_synced);
        assert_eq!(state.connected_at, None);
        assert_eq!(state.pending_delete, None);
        assert!(state.last_error.is_some());
    }

    #[test]
    fn successful_delete_stops_daemon_deletes_selected_server_and_syncs() {
        let mut state = synced_state();
        state.persistance.servers.push(test_server("hash-0"));
        state.selected_server = Some(0);
        state.pending_delete = Some(0);
        state.connected_at = Some(100);
        state.is_synced = false;

        let _task = finish_delete_with(&mut state, Ok(IpcResponse::Stopped), |data| {
            assert!(
                data.servers.is_empty(),
                "persistence must see the updated server list"
            );
            Ok(())
        });

        assert_eq!(state.pending_delete, None);
        assert_eq!(state.connected_at, None);
        assert_eq!(state.last_error, None);
        assert!(state.is_synced);
        assert_eq!(state.selected_server, None);
        assert!(state.persistance.servers.is_empty());
    }

    #[test]
    fn persistence_failure_after_daemon_shutdown_keeps_unsynced_and_restores_server() {
        let mut state = synced_state();
        state.persistance.servers.push(test_server("hash-0"));
        state.selected_server = Some(0);
        state.pending_delete = Some(0);
        state.connected_at = Some(100);
        state.is_synced = false;
        state.persistance.settings.selected_server_hash = Some("old-hash".to_string());

        let _task = finish_delete_with(&mut state, Ok(IpcResponse::Stopped), |_| {
            Err(AppError::IoError(io::Error::other(
                "simulated save failure",
            )))
        });

        assert_eq!(state.pending_delete, None);
        assert_eq!(state.connected_at, None);
        assert!(!state.is_synced);
        assert_eq!(state.persistance.servers.len(), 1);
        assert_eq!(state.selected_server, Some(0));
        assert_eq!(
            state.persistance.settings.selected_server_hash.as_deref(),
            Some("old-hash")
        );
        assert!(
            state
                .last_error
                .as_deref()
                .is_some_and(|error| error.contains("simulated save failure"))
        );
    }

    #[test]
    fn disconnected_delete_persistence_failure_is_reported_and_preserves_server() {
        let mut state = synced_state();
        state.persistance.servers.push(test_server("hash-0"));
        state.selected_server = Some(0);
        state.persistance.settings.selected_server_hash = Some("hash-0".to_string());

        let _task = request_delete_with(&mut state, |_, _| {
            Err(AppError::IoError(io::Error::other(
                "simulated disconnected save failure",
            )))
        });

        assert_eq!(state.persistance.servers.len(), 1);
        assert_eq!(state.selected_server, Some(0));
        assert_eq!(
            state.persistance.settings.selected_server_hash.as_deref(),
            Some("hash-0")
        );
        assert_eq!(state.pending_delete, None);
        assert!(state.is_synced);
        assert!(
            state
                .last_error
                .as_deref()
                .is_some_and(|error| error.contains("simulated disconnected save failure"))
        );
    }

    #[test]
    fn stale_daemon_responses_cannot_overwrite_newer_state() {
        let mut state = synced_state();
        state.persistance.servers.push(test_server("hash-0"));
        state.selected_server = Some(0);
        state.connected_at = Some(5);
        state.xray_status = XrayStatus::Ready;
        state.xray_path = Some(PathBuf::from("xray"));

        let _task = update(&mut state, BattatMessage::ToggleConnection);
        let older_generation = state.sync_generation;

        let _task = update(&mut state, BattatMessage::ReconcileDaemon);
        let newer_generation = state.sync_generation;
        assert!(newer_generation > older_generation);

        let _task = update(
            &mut state,
            BattatMessage::DaemonStatus {
                generation: newer_generation,
                result: Ok(IpcResponse::Running {
                    started_at: 77,
                    pid: 3,
                    config_hash_b64: "unknown-hash".to_string(),
                }),
            },
        );
        assert!(state.is_synced);
        assert_eq!(state.connected_at, Some(77));
        assert_eq!(state.last_error, None);

        let _task = update(
            &mut state,
            BattatMessage::DaemonReady {
                generation: older_generation,
                result: Err("older request failed".to_string()),
            },
        );
        assert!(state.is_synced);
        assert_eq!(state.connected_at, Some(77));
        assert_eq!(state.last_error, None);

        let _task = update(&mut state, BattatMessage::ReconcileDaemon);
        let newest_generation = state.sync_generation;
        let _task = update(
            &mut state,
            BattatMessage::DaemonStatus {
                generation: newest_generation,
                result: Err("newer request failed".to_string()),
            },
        );
        assert!(!state.is_synced);
        assert_eq!(state.connected_at, Some(77));
        assert_eq!(state.last_error.as_deref(), Some("newer request failed"));

        let _task = update(
            &mut state,
            BattatMessage::DaemonStatus {
                generation: newer_generation,
                result: Ok(IpcResponse::Stopped),
            },
        );
        assert!(!state.is_synced);
        assert_eq!(state.connected_at, Some(77));
        assert_eq!(state.last_error.as_deref(), Some("newer request failed"));
    }

    #[test]
    fn stale_delete_response_is_ignored_and_reconcile_unblocks_retry() {
        let mut state = synced_state();
        state.persistance.servers.push(test_server("hash-0"));
        state.selected_server = Some(0);
        state.pending_delete = Some(0);
        state.connected_at = Some(100);
        state.is_synced = false;
        state.sync_generation = 5;

        let _task = update(
            &mut state,
            BattatMessage::DeleteSelectedServerStopped {
                generation: 4,
                result: Ok(IpcResponse::Stopped),
            },
        );
        assert_eq!(state.pending_delete, Some(0));
        assert_eq!(state.persistance.servers.len(), 1);
        assert!(!state.is_synced);
        assert_eq!(state.connected_at, Some(100));

        let _task = update(&mut state, BattatMessage::ReconcileDaemon);
        assert_eq!(state.pending_delete, None);
        let reconcile_generation = state.sync_generation;
        assert!(reconcile_generation > 5);

        let _task = update(
            &mut state,
            BattatMessage::DaemonStatus {
                generation: reconcile_generation,
                result: Ok(IpcResponse::Stopped),
            },
        );
        assert!(state.is_synced);
        assert_eq!(state.connected_at, None);
        assert_eq!(state.persistance.servers.len(), 1);

        let _task = request_delete_with(&mut state, |state, index| {
            delete_selected_server_with(state, index, |_| Ok(()))
        });
        assert!(state.persistance.servers.is_empty());
        assert_eq!(state.selected_server, None);
    }

    #[test]
    fn failed_daemon_ready_reconciles_with_fresh_generation() {
        let mut state = synced_state();
        state.persistance.servers.push(test_server("hash-0"));
        state.selected_server = Some(0);
        state.connected_at = Some(5);
        state.xray_status = XrayStatus::Ready;
        state.xray_path = Some(PathBuf::from("xray"));

        let _task = update(&mut state, BattatMessage::ToggleConnection);
        let toggle_generation = state.sync_generation;
        let _task = update(
            &mut state,
            BattatMessage::DaemonReady {
                generation: toggle_generation,
                result: Err("toggle failed".to_string()),
            },
        );

        assert!(!state.is_synced);
        assert_eq!(state.last_error.as_deref(), Some("toggle failed"));
        let reconcile_generation = state.sync_generation;
        assert!(reconcile_generation > toggle_generation);

        let _task = update(
            &mut state,
            BattatMessage::DaemonReady {
                generation: toggle_generation,
                result: Ok(IpcResponse::Stopped),
            },
        );
        assert!(!state.is_synced);
        assert_eq!(state.connected_at, Some(5));
        assert_eq!(state.last_error.as_deref(), Some("toggle failed"));

        let _task = update(
            &mut state,
            BattatMessage::DaemonStatus {
                generation: reconcile_generation,
                result: Ok(IpcResponse::Stopped),
            },
        );
        assert!(state.is_synced);
        assert_eq!(state.connected_at, None);
    }

    fn test_server(hash: &str) -> ServerInternal {
        use crate::storage::model::ConnectionConfigToml;
        use battat_xray::config::XrayConfig;

        ServerInternal {
            name: "test".to_string(),
            description: String::new(),
            ser_conn_config: ConnectionConfigToml::Json("{}".to_string()),
            deser_conn_config: XrayConfig::default(),
            serialized_json: "{}".to_string(),
            json_hash: hash.to_string(),
            protocol_stack: "TEST".to_string(),
        }
    }

    #[test]
    fn destructive_and_daemon_actions_require_confirmed_sync() {
        let mut state = BattatState {
            selected_server: Some(0),
            connected_at: None,
            is_synced: false,
            ..Default::default()
        };
        state.persistance.servers.push(test_server("hash-0"));

        let _task = update(&mut state, BattatMessage::DeleteSelectedServer);
        assert_eq!(state.persistance.servers.len(), 1);
        assert_eq!(state.pending_delete, None);
        assert!(!state.is_synced);
        assert!(
            state
                .last_error
                .as_deref()
                .is_some_and(|error| error.contains("not synchronized"))
        );

        state.xray_status = XrayStatus::Ready;
        state.xray_path = Some(PathBuf::from("xray"));

        let _task = update(&mut state, BattatMessage::ToggleConnection);
        assert!(
            state
                .last_error
                .as_deref()
                .is_some_and(|error| error.contains("changing the connection"))
        );

        let _task = update(&mut state, BattatMessage::SwitchServer(0));
        assert!(
            state
                .last_error
                .as_deref()
                .is_some_and(|error| error.contains("switching servers"))
        );

        let _task = update(&mut state, BattatMessage::ImportClipboard);
        assert!(
            state
                .last_error
                .as_deref()
                .is_some_and(|error| error.contains("importing servers"))
        );
    }

    #[test]
    fn failed_profile_import_reports_error_and_keeps_existing_sync_state() {
        let mut state = BattatState {
            is_synced: true,
            ..Default::default()
        };

        let _task = update(
            &mut state,
            BattatMessage::ClipboardContents(Some("not a valid server config".to_string())),
        );

        assert!(matches!(state.import_status, Some(ImportStatus::Error(_))));
        assert_eq!(state.last_error, None);
        assert!(state.is_synced);
        assert!(state.persistance.servers.is_empty());
    }

    #[test]
    fn daemon_error_on_reconcile_keeps_controls_gated_for_retry() {
        let mut state = BattatState {
            connected_at: Some(10),
            is_synced: false,
            sync_generation: 1,
            ..Default::default()
        };
        let generation = state.sync_generation;

        let _task = update(
            &mut state,
            BattatMessage::DaemonStatus {
                generation,
                result: Ok(IpcResponse::Error("daemon failure".to_string())),
            },
        );

        assert!(!state.is_synced);
        assert_eq!(state.connected_at, Some(10));
        assert_eq!(state.last_error.as_deref(), Some("daemon failure"));
    }

    #[test]
    fn manual_reconcile_clears_old_error_and_restores_sync_on_success() {
        let mut state = BattatState {
            last_error: Some("old error".to_string()),
            ..Default::default()
        };

        let _task = update(&mut state, BattatMessage::ReconcileDaemon);
        assert!(!state.is_synced);
        assert_eq!(state.last_error, None);
        let generation = state.sync_generation;

        let _task = update(
            &mut state,
            BattatMessage::DaemonStatus {
                generation,
                result: Ok(IpcResponse::Running {
                    started_at: 77,
                    pid: 3,
                    config_hash_b64: "unknown-hash".to_string(),
                }),
            },
        );
        assert!(state.is_synced);
        assert_eq!(state.connected_at, Some(77));
        assert_eq!(state.last_error, None);
    }
}

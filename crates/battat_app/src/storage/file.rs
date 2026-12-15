use std::{
    env,
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

use directories::ProjectDirs;

use crate::{
    error::AppError,
    storage::{
        crypto,
        model::{PersistentDataInternal, PersistentDataToml, ServerInternal, ServerToml},
        settings::BattatSettings,
    },
};

const CONFIG_FILE_NAME: &str = "config.toml";
const SERVERS_FILE_NAME: &str = "servers.dat";

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct SettingsToml {
    settings: BattatSettings,
}

pub fn config_dir() -> Result<PathBuf, AppError> {
    let proj_dirs = ProjectDirs::from("", "lapis", "battat").ok_or(AppError::ProjectDirsError)?;
    let config_dir = proj_dirs.config_dir();

    fs::create_dir_all(config_dir)?;

    Ok(config_dir.to_path_buf())
}

pub fn data_dir() -> Result<PathBuf, AppError> {
    let proj_dirs = ProjectDirs::from("", "lapis", "battat").ok_or(AppError::ProjectDirsError)?;
    let data_dir = proj_dirs.data_dir();

    fs::create_dir_all(data_dir)?;

    Ok(data_dir.to_path_buf())
}

fn get_config_file_path() -> Result<PathBuf, AppError> {
    Ok(config_dir()?.join(CONFIG_FILE_NAME))
}

fn get_servers_file_path() -> Result<PathBuf, AppError> {
    Ok(data_dir()?.join(SERVERS_FILE_NAME))
}

fn write_atomic(path: &Path, contents: &[u8]) -> Result<(), AppError> {
    let file_name = path.file_name().map_or_else(
        || "battat.tmp".to_string(),
        |name| format!("{}.tmp", name.to_string_lossy()),
    );
    let temp_path = path.with_file_name(file_name);

    {
        let mut file = File::create(&temp_path)?;
        file.write_all(contents)?;
        file.flush()?;
    }

    #[cfg(windows)]
    if path.exists() {
        fs::remove_file(path)?;
    }

    fs::rename(temp_path, path)?;

    Ok(())
}

/// Resolves a path from the config file.
///
/// Absolute paths are used as-is. A leading `~` is expanded to the home
/// directory and other relative paths are resolved against the config directory.
pub fn resolve_config_path(path: &str) -> Result<PathBuf, AppError> {
    let path = PathBuf::from(path);

    if path.is_absolute() {
        return Ok(path);
    }

    if let Ok(rest) = path.strip_prefix("~")
        && let Some(home) = home_dir()
    {
        return Ok(home.join(rest));
    }

    Ok(config_dir()?.join(path))
}

fn home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        env::var_os("USERPROFILE").map(PathBuf::from)
    }

    #[cfg(not(windows))]
    {
        env::var_os("HOME").map(PathBuf::from)
    }
}

fn read_server_store() -> Result<Option<Vec<ServerToml>>, AppError> {
    let path = get_servers_file_path()?;

    let bytes = match fs::read(&path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(AppError::IoError(err)),
    };

    let plaintext = crypto::decrypt(&bytes)?;
    let servers = serde_json::from_slice(&plaintext)?;

    Ok(Some(servers))
}

fn write_server_store(servers: &[ServerInternal]) -> Result<(), AppError> {
    let servers = servers
        .iter()
        .cloned()
        .map(ServerToml::try_from)
        .collect::<Result<Vec<_>, AppError>>()?;

    let plaintext = serde_json::to_vec(&servers)?;
    let encrypted = crypto::encrypt(&plaintext)?;

    write_atomic(&get_servers_file_path()?, &encrypted)
}

fn read_settings_file() -> Result<(BattatSettings, Vec<ServerToml>), AppError> {
    let config_file_path = get_config_file_path()?;

    let mut file = match File::open(&config_file_path) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::NotFound => {
            let settings = BattatSettings::default();
            export_settings(&settings)?;

            return Ok((settings, Vec::new()));
        }
        Err(err) => return Err(AppError::IoError(err)),
    };

    let mut buf = Vec::new();
    file.read_to_end(&mut buf)?;

    let settings = match toml::from_slice::<SettingsToml>(&buf) {
        Ok(data) => data.settings,
        Err(err) => {
            // TODO: do backups of old data, just in case
            log::error!("settings import error (settings overwritten): {err}");

            let settings = BattatSettings::default();
            export_settings(&settings)?;

            return Ok((settings, Vec::new()));
        }
    };

    // Older versions kept servers in the plain-text config. They are migrated
    // into the encrypted store by `import_data`.
    let legacy_servers = toml::from_slice::<PersistentDataToml>(&buf)
        .map(|data| data.servers)
        .unwrap_or_default();

    Ok((settings, legacy_servers))
}

pub fn export_settings(settings: &BattatSettings) -> Result<(), AppError> {
    let data = SettingsToml {
        settings: settings.clone(),
    };
    let data_str = toml::to_string_pretty(&data)?;

    write_atomic(&get_config_file_path()?, data_str.as_bytes())
}

pub fn export_data(data: &PersistentDataInternal) -> Result<(), AppError> {
    export_settings(&data.settings)?;
    write_server_store(&data.servers)
}

pub fn import_data() -> Result<PersistentDataInternal, AppError> {
    let (settings, legacy_servers) = read_settings_file()?;
    let stored_servers = read_server_store()?;

    if let Some(servers) = stored_servers {
        if !legacy_servers.is_empty() {
            // The encrypted store already exists, so drop plain-text servers
            // that may still be left in the config from an older version.
            export_settings(&settings)?;
        }

        return PersistentDataInternal::try_from(PersistentDataToml { servers, settings });
    }

    if legacy_servers.is_empty() {
        return Ok(PersistentDataInternal {
            servers: Vec::new(),
            settings,
        });
    }

    let data = PersistentDataInternal::try_from(PersistentDataToml {
        servers: legacy_servers,
        settings,
    })?;

    write_server_store(&data.servers)?;
    export_settings(&data.settings)?;

    Ok(data)
}

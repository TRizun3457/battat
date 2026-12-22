use std::{
    env,
    fs::{self, File, OpenOptions},
    io::{self, ErrorKind, Read, Write},
    path::{Path, PathBuf},
    process,
    time::{SystemTime, UNIX_EPOCH},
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

fn unique_suffix(attempt: u32) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    format!("{}-{nanos}-{attempt}", process::id())
}

fn write_atomic(path: &Path, contents: &[u8]) -> Result<(), AppError> {
    let file_name = path.file_name().map_or_else(
        || "battat".to_string(),
        |name| name.to_string_lossy().into_owned(),
    );

    for attempt in 0..32 {
        let temp_path = path.with_file_name(format!(".{file_name}.tmp-{}", unique_suffix(attempt)));

        let mut options = OpenOptions::new();
        options.write(true).create_new(true);

        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;

            options.mode(0o600);
        }

        let mut file = match options.open(&temp_path) {
            Ok(file) => file,
            Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
            Err(err) => return Err(AppError::IoError(err)),
        };

        let write_result = (|| -> io::Result<()> {
            file.write_all(contents)?;
            file.flush()?;
            file.sync_all()
        })();
        drop(file);

        if let Err(err) = write_result {
            let _ = fs::remove_file(&temp_path);
            return Err(AppError::IoError(err));
        }

        if let Err(err) = fs::rename(&temp_path, path) {
            let _ = fs::remove_file(&temp_path);
            return Err(AppError::IoError(err));
        }

        return Ok(());
    }

    Err(AppError::IoError(io::Error::new(
        ErrorKind::AlreadyExists,
        "unable to allocate a unique temporary settings file name",
    )))
}

fn backup_corrupt_file(path: &Path) -> io::Result<Option<PathBuf>> {
    let contents = fs::read(path)?;
    let Some(file_name) = path.file_name() else {
        return Ok(None);
    };
    let file_name = file_name.to_string_lossy();

    for attempt in 0..32 {
        let backup_path = path.with_file_name(format!(
            "{file_name}.corrupt-{}.bak",
            unique_suffix(attempt)
        ));

        let mut options = OpenOptions::new();
        options.write(true).create_new(true);

        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;

            options.mode(0o600);
        }

        match options.open(&backup_path) {
            Ok(mut backup) => {
                let result = backup.write_all(&contents).and_then(|()| backup.flush());
                drop(backup);

                if let Err(err) = result {
                    let _ = fs::remove_file(&backup_path);
                    return Err(err);
                }

                return Ok(Some(backup_path));
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
            Err(err) => return Err(err),
        }
    }

    Ok(None)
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
            let backup = match backup_corrupt_file(&config_file_path) {
                Ok(Some(path)) => Some(path),
                Ok(None) => None,
                Err(backup_err) => {
                    log::warn!("unable to create backup of corrupted settings: {backup_err}");
                    None
                }
            };

            let backup_note = backup.map_or_else(String::new, |path| {
                format!(", backup saved to {}", path.display())
            });

            log::error!(
                "unable to parse settings file {}; original preserved{backup_note}: {err}",
                config_file_path.display()
            );

            return Err(AppError::CorruptConfigError(format!(
                "failed to parse {}: {err}; original file was preserved{backup_note}",
                config_file_path.display()
            )));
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

#[cfg(test)]
mod tests {
    use super::*;

    fn unique_test_dir() -> PathBuf {
        let dir = env::temp_dir().join(format!("battat-file-test-{}", unique_suffix(0)));
        fs::create_dir_all(&dir).expect("create test temp dir");
        dir
    }

    #[test]
    fn write_atomic_replaces_file_without_leaving_temp_files() {
        let dir = unique_test_dir();
        let path = dir.join("config.toml");

        write_atomic(&path, b"first").expect("initial write");
        write_atomic(&path, b"second").expect("replacement write");

        assert_eq!(fs::read(&path).expect("read config"), b"second");
        let entries: Vec<_> = fs::read_dir(&dir)
            .expect("read test dir")
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0], "config.toml");

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn write_atomic_rename_failure_preserves_existing_target() {
        let dir = unique_test_dir();
        let target = dir.join("config.toml");
        fs::create_dir_all(&target).expect("create target directory");
        let marker = target.join("keep");
        fs::write(&marker, b"important").expect("write marker");

        let result = write_atomic(&target, b"replacement");

        assert!(result.is_err());
        assert_eq!(
            fs::read(&marker).expect("marker should remain"),
            b"important"
        );
        let temp_files: Vec<_> = fs::read_dir(&dir)
            .expect("read test dir")
            .flatten()
            .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
            .collect();
        assert!(temp_files.is_empty());

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn corrupt_backup_preserves_original_file() {
        let dir = unique_test_dir();
        let path = dir.join("config.toml");
        let contents = b"this is not valid = [toml";
        fs::write(&path, contents).expect("write corrupt file");

        let backup = backup_corrupt_file(&path)
            .expect("backup should succeed")
            .expect("backup path should be created");

        assert_eq!(fs::read(&path).expect("original preserved"), contents);
        assert_eq!(fs::read(&backup).expect("backup contents"), contents);
        assert_ne!(backup, path);

        fs::remove_dir_all(&dir).expect("remove test dir");
    }
}

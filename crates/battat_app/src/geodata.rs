#![expect(
    clippy::absolute_paths,
    reason = "fully qualified paths make external types explicit"
)]

use std::{
    fs,
    path::{Path, PathBuf},
    time::UNIX_EPOCH,
};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};

use crate::{
    error::AppError,
    storage::{file::resolve_config_path, settings::BattatSettings},
    xray_dl,
};

const GEOIP_FILE: &str = "geoip.dat";
const GEOSITE_FILE: &str = "geosite.dat";
const MANIFEST_FILE: &str = ".manifest.json";

#[derive(Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
struct Manifest {
    geoip: Option<SourceStamp>,
    geosite: Option<SourceStamp>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
struct SourceStamp {
    path: String,
    len: u64,
    modified_nanos: Option<u64>,
}

/// Resolves the directory that should be passed to Xray as `XRAY_LOCATION_ASSET`.
///
/// Returns `None` when neither geodata path is configured, in which case Xray
/// keeps its default lookup next to the executable.
pub fn resolve_asset_dir(
    settings: &BattatSettings,
    xray_binary: &Path,
) -> Result<Option<PathBuf>, AppError> {
    let configured_geoip = resolve_optional(settings.geoip_path.as_deref())?;
    let configured_geosite = resolve_optional(settings.geosite_path.as_deref())?;

    if configured_geoip.is_none() && configured_geosite.is_none() {
        return Ok(None);
    }

    for path in configured_geoip.iter().chain(configured_geosite.iter()) {
        validate_file(path)?;
    }

    if let (Some(geoip), Some(geosite)) = (&configured_geoip, &configured_geosite)
        && geoip.file_name().is_some_and(|name| name == GEOIP_FILE)
        && geosite.file_name().is_some_and(|name| name == GEOSITE_FILE)
        && geoip.parent() == geosite.parent()
    {
        return Ok(geoip.parent().map(Path::to_path_buf));
    }

    let geoip_source = configured_geoip.or_else(|| fallback_source(xray_binary, GEOIP_FILE));
    let geosite_source = configured_geosite.or_else(|| fallback_source(xray_binary, GEOSITE_FILE));

    if geoip_source.is_none() {
        log::warn!("geoip.dat was not found; Xray will not have GeoIP data");
    }

    if geosite_source.is_none() {
        log::warn!("geosite.dat was not found; Xray will not have GeoSite data");
    }

    let dir = geodata_dir()?;
    let previous = read_manifest(&dir).unwrap_or_default();
    let mut next = Manifest::default();

    sync_entry(
        &dir,
        GEOIP_FILE,
        geoip_source.as_deref(),
        previous.geoip.as_ref(),
        &mut next.geoip,
    )?;
    sync_entry(
        &dir,
        GEOSITE_FILE,
        geosite_source.as_deref(),
        previous.geosite.as_ref(),
        &mut next.geosite,
    )?;

    if next != previous
        && let Err(err) = write_manifest(&dir, &next)
    {
        log::warn!("unable to write geodata manifest: {err}");
    }

    Ok(Some(dir))
}

fn resolve_optional(path: Option<&str>) -> Result<Option<PathBuf>, AppError> {
    path.map(resolve_config_path).transpose()
}

fn validate_file(path: &Path) -> Result<(), AppError> {
    let valid = fs::metadata(path).is_ok_and(|metadata| metadata.is_file() && metadata.len() > 0);

    if !valid {
        return Err(AppError::ConfiguredGeodataNotFound(
            path.to_string_lossy().into_owned(),
        ));
    }

    Ok(())
}

fn fallback_source(xray_binary: &Path, file_name: &str) -> Option<PathBuf> {
    if let Some(parent) = xray_binary.parent() {
        let path = parent.join(file_name);

        if path.is_file() {
            return Some(path);
        }
    }

    let managed = xray_dl::xray_dir().ok()?.join(file_name);

    managed.is_file().then_some(managed)
}

fn geodata_dir() -> Result<PathBuf, AppError> {
    let dirs = ProjectDirs::from("", "lapis", "battat").ok_or(AppError::ProjectDirsError)?;
    let dir = dirs.data_dir().join("geodata");

    fs::create_dir_all(&dir)?;

    Ok(dir)
}

fn sync_entry(
    target_dir: &Path,
    file_name: &str,
    source: Option<&Path>,
    previous: Option<&SourceStamp>,
    next: &mut Option<SourceStamp>,
) -> Result<(), AppError> {
    let target = target_dir.join(file_name);

    let Some(source) = source else {
        let _ = fs::remove_file(&target);
        *next = None;

        return Ok(());
    };

    let stamp = source_stamp(source)?;
    *next = Some(stamp.clone());

    // Never remove the target when it is also the source (for example when a
    // user points directly into the managed geodata directory).
    if source == target {
        return Ok(());
    }

    let target_is_current = previous == Some(&stamp)
        && fs::metadata(&target)
            .is_ok_and(|metadata| metadata.is_file() && metadata.len() == stamp.len);

    if !target_is_current {
        let _ = fs::remove_file(&target);

        if !try_link(source, &target) {
            fs::copy(source, &target)?;
        }
    }

    Ok(())
}

fn try_link(source: &Path, target: &Path) -> bool {
    #[cfg(unix)]
    {
        if std::os::unix::fs::symlink(source, target).is_ok() {
            return true;
        }
    }

    #[cfg(windows)]
    {
        if std::os::windows::fs::symlink_file(source, target).is_ok() {
            return true;
        }
    }

    fs::hard_link(source, target).is_ok()
}

fn source_stamp(path: &Path) -> Result<SourceStamp, AppError> {
    let metadata = fs::metadata(path)?;

    let modified_nanos = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| {
            duration
                .as_secs()
                .saturating_mul(1_000_000_000)
                .saturating_add(u64::from(duration.subsec_nanos()))
        });

    Ok(SourceStamp {
        path: path.to_string_lossy().into_owned(),
        len: metadata.len(),
        modified_nanos,
    })
}

fn read_manifest(dir: &Path) -> Option<Manifest> {
    let data = fs::read(dir.join(MANIFEST_FILE)).ok()?;

    serde_json::from_slice(&data).ok()
}

fn write_manifest(dir: &Path, manifest: &Manifest) -> Result<(), AppError> {
    let data = serde_json::to_vec(manifest)?;

    fs::write(dir.join(MANIFEST_FILE), data)?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("battat-geodata-{name}-{}", std::process::id()));

        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("test dir should be created");

        dir
    }

    #[test]
    fn no_configured_paths_means_default_lookup() {
        let settings = BattatSettings::default();
        let result = resolve_asset_dir(&settings, Path::new("/nonexistent/xray"))
            .expect("resolution should not fail");

        assert_eq!(result, None);
    }

    #[test]
    fn same_directory_is_used_directly() {
        let dir = test_dir("same-dir");
        fs::write(dir.join(GEOIP_FILE), b"geoip").expect("geoip should be written");
        fs::write(dir.join(GEOSITE_FILE), b"geosite").expect("geosite should be written");

        let settings = BattatSettings {
            geoip_path: Some(dir.join(GEOIP_FILE).to_string_lossy().into_owned()),
            geosite_path: Some(dir.join(GEOSITE_FILE).to_string_lossy().into_owned()),
            ..Default::default()
        };

        let result = resolve_asset_dir(&settings, Path::new("/nonexistent/xray"))
            .expect("resolution should not fail");

        assert_eq!(result, Some(dir.clone()));

        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn missing_configured_file_is_an_error() {
        let settings = BattatSettings {
            geoip_path: Some("/definitely/missing/geoip.dat".to_string()),
            ..Default::default()
        };

        assert!(matches!(
            resolve_asset_dir(&settings, Path::new("/nonexistent/xray")),
            Err(AppError::ConfiguredGeodataNotFound(_))
        ));
    }
}

use std::{
    fs::{self, OpenOptions},
    io::{self, ErrorKind, Write as _},
    path::{Path, PathBuf},
    process::{Command as StdCommand, Stdio},
    sync::OnceLock,
};

use base64::{Engine as _, engine::general_purpose::URL_SAFE_NO_PAD as B64_URL_SAFE_NO_PAD};
use chacha20poly1305::{
    ChaCha20Poly1305, Nonce,
    aead::{Aead as _, KeyInit as _, Payload},
};

use crate::{error::AppError, storage::file::data_dir};

const KEYRING_SERVICE: &str = "battat";
const KEYRING_USER: &str = "servers-key";
const KEY_FILE_NAME: &str = "servers.key";

const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const MAGIC: &[u8] = b"BATTAT-SERVERS-V1\n";
const AAD: &[u8] = b"battat-servers-v1";

static CACHED_KEY: OnceLock<[u8; KEY_LEN]> = OnceLock::new();

fn key_file_path() -> Result<PathBuf, AppError> {
    Ok(data_dir()?.join(KEY_FILE_NAME))
}

fn random_bytes<const N: usize>() -> Result<[u8; N], AppError> {
    let mut bytes = [0_u8; N];

    getrandom::fill(&mut bytes).map_err(|err| AppError::RandomError(err.to_string()))?;

    Ok(bytes)
}

fn decode_key(value: &str) -> Option<[u8; KEY_LEN]> {
    let bytes = B64_URL_SAFE_NO_PAD.decode(value.trim()).ok()?;

    bytes.try_into().ok()
}

#[cfg(unix)]
fn restrict_file_permissions(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    fs::set_permissions(path, fs::Permissions::from_mode(0o600))
}

#[cfg(windows)]
fn restrict_file_permissions(path: &Path) -> io::Result<()> {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    use std::os::windows::process::CommandExt as _;

    let sid_output = StdCommand::new("whoami")
        .args(["/user", "/fo", "csv", "/nh"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()?;

    if !sid_output.status.success() {
        return Err(io::Error::other(
            "unable to resolve current Windows user SID",
        ));
    }

    let stdout = String::from_utf8_lossy(&sid_output.stdout);
    let line = stdout.lines().next().unwrap_or_default().trim();
    let sid = line
        .rsplit(',')
        .next()
        .map(|value| value.trim().trim_matches('"'))
        .filter(|value| value.starts_with("S-"))
        .ok_or_else(|| io::Error::other("unable to parse current Windows user SID"))?;

    let status = StdCommand::new("icacls")
        .arg(path)
        .arg("/inheritance:r")
        .arg("/grant:r")
        .arg(format!("*{sid}:(F)"))
        .arg("*S-1-5-18:(F)")
        .arg("*S-1-5-32-544:(F)")
        .arg("/Q")
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()?;

    if status.success() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "icacls failed with status {status}"
        )))
    }
}

fn read_key_file(path: &Path) -> Result<Option<[u8; KEY_LEN]>, AppError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(AppError::IoError(err)),
    };

    restrict_file_permissions(path)?;

    bytes.try_into().map(Some).map_err(|bytes: Vec<u8>| {
        AppError::CryptoError(format!(
            "key file {} has invalid length {} (expected {KEY_LEN})",
            path.display(),
            bytes.len()
        ))
    })
}

fn ensure_key_file(path: &Path, key: &[u8; KEY_LEN]) -> Result<[u8; KEY_LEN], AppError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;

        options.mode(0o600);
    }

    match options.open(path) {
        Ok(mut file) => {
            if let Err(err) = restrict_file_permissions(path) {
                drop(file);
                let _ = fs::remove_file(path);
                return Err(AppError::IoError(err));
            }

            file.write_all(key)?;
            file.flush()?;

            Ok(*key)
        }
        Err(err) if err.kind() == ErrorKind::AlreadyExists => {
            // Another instance created the key first; validate and use that one.
            read_key_file(path)?.ok_or_else(|| {
                AppError::CryptoError("key file disappeared while it was being read".to_string())
            })
        }
        Err(err) => Err(AppError::IoError(err)),
    }
}

fn read_keyring() -> Option<[u8; KEY_LEN]> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER).ok()?;

    entry
        .get_password()
        .ok()
        .and_then(|value| decode_key(&value))
}

fn store_keyring(key: &[u8; KEY_LEN]) -> bool {
    let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER) else {
        return false;
    };

    entry.set_password(&B64_URL_SAFE_NO_PAD.encode(key)).is_ok()
}

/// Loads the server-store key from the fallback file or the OS keyring.
///
/// The file is checked first so a key that was created while the keyring was
/// unavailable stays authoritative later. A new key is stored in the keyring
/// when possible and in the fallback file otherwise.
fn load_key(create: bool) -> Result<[u8; KEY_LEN], AppError> {
    if let Some(key) = CACHED_KEY.get() {
        return Ok(*key);
    }

    let path = key_file_path()?;

    let key = if let Some(key) = read_key_file(&path)? {
        key
    } else if let Some(key) = read_keyring() {
        // Persist the keyring key as a fallback so a later keyring outage does
        // not make existing encrypted data inaccessible.
        match ensure_key_file(&path, &key) {
            Ok(file_key) => {
                if file_key != key && !store_keyring(&file_key) {
                    log::warn!("unable to synchronize OS keyring with existing key file");
                }
                file_key
            }
            Err(err) => {
                log::warn!("unable to persist fallback server key file: {err}");
                key
            }
        }
    } else if create {
        let generated_key = random_bytes::<KEY_LEN>()?;

        match ensure_key_file(&path, &generated_key) {
            Ok(key) => {
                if !store_keyring(&key) {
                    log::warn!("unable to store server key in OS keyring");
                }
                key
            }
            Err(err) => {
                if store_keyring(&generated_key) {
                    log::warn!("unable to persist fallback server key file: {err}");
                    generated_key
                } else {
                    return Err(err);
                }
            }
        }
    } else {
        return Err(AppError::CryptoError(
            "server store key is unavailable (keyring is not accessible and no fallback key file exists)"
                .to_string(),
        ));
    };

    let _ = CACHED_KEY.set(key);

    Ok(key)
}

fn cipher(key: &[u8; KEY_LEN]) -> ChaCha20Poly1305 {
    ChaCha20Poly1305::new(key.into())
}

fn encrypt_with_key(key: &[u8; KEY_LEN], plaintext: &[u8]) -> Result<Vec<u8>, AppError> {
    let nonce = random_bytes::<NONCE_LEN>()?;
    let nonce = Nonce::from_slice(&nonce);

    let ciphertext = cipher(key)
        .encrypt(
            nonce,
            Payload {
                msg: plaintext,
                aad: AAD,
            },
        )
        .map_err(|_| AppError::CryptoError("unable to encrypt server store".to_string()))?;

    let mut output = Vec::with_capacity(MAGIC.len() + NONCE_LEN + ciphertext.len());
    output.extend_from_slice(MAGIC);
    output.extend_from_slice(nonce);
    output.extend_from_slice(&ciphertext);

    Ok(output)
}

fn decrypt_with_key(key: &[u8; KEY_LEN], data: &[u8]) -> Result<Vec<u8>, AppError> {
    let rest = data.strip_prefix(MAGIC).ok_or_else(|| {
        AppError::ServerStoreError("encrypted server store has an unknown format".to_string())
    })?;

    if rest.len() < NONCE_LEN {
        return Err(AppError::ServerStoreError(
            "encrypted server store is truncated".to_string(),
        ));
    }

    let (nonce, ciphertext) = rest.split_at(NONCE_LEN);
    let nonce = Nonce::from_slice(nonce);

    cipher(key)
        .decrypt(
            nonce,
            Payload {
                msg: ciphertext,
                aad: AAD,
            },
        )
        .map_err(|_| {
            AppError::ServerStoreError(
                "unable to decrypt server store (wrong key or corrupted data)".to_string(),
            )
        })
}

pub fn encrypt(plaintext: &[u8]) -> Result<Vec<u8>, AppError> {
    let key = load_key(true)?;

    encrypt_with_key(&key, plaintext)
}

pub fn decrypt(data: &[u8]) -> Result<Vec<u8>, AppError> {
    let key = load_key(false)?;

    decrypt_with_key(&key, data)
}

#[cfg(test)]
mod tests {
    use std::{
        env, process,
        time::{SystemTime, UNIX_EPOCH},
    };

    use super::*;

    const TEST_KEY: [u8; KEY_LEN] = [7_u8; KEY_LEN];

    #[test]
    fn roundtrip() {
        let plaintext = b"server list";
        let encrypted = encrypt_with_key(&TEST_KEY, plaintext).expect("encryption should work");

        assert_ne!(encrypted, plaintext);
        assert_eq!(
            decrypt_with_key(&TEST_KEY, &encrypted).expect("decryption should work"),
            plaintext
        );
    }

    #[test]
    fn corruption_is_detected() {
        let mut encrypted = encrypt_with_key(&TEST_KEY, b"server list").expect("encryption");

        *encrypted.last_mut().unwrap() ^= 0xFF;

        decrypt_with_key(&TEST_KEY, &encrypted).unwrap_err();
    }

    #[test]
    fn wrong_key_is_detected() {
        let encrypted = encrypt_with_key(&TEST_KEY, b"server list").expect("encryption");

        decrypt_with_key(&[8_u8; KEY_LEN], &encrypted).unwrap_err();
    }

    fn unique_key_path() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        env::temp_dir().join(format!("battat-crypto-test-{}-{nanos}.key", process::id()))
    }

    #[test]
    fn key_file_is_private_and_existing_key_wins() {
        let path = unique_key_path();
        let key = [9_u8; KEY_LEN];

        let created = ensure_key_file(&path, &key).expect("key file should be created");
        assert_eq!(created, key);

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;

            let mode = fs::metadata(&path)
                .expect("key metadata should be readable")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        let loaded = read_key_file(&path)
            .expect("key read should succeed")
            .expect("key should exist");
        assert_eq!(loaded, key);

        let winner =
            ensure_key_file(&path, &[1_u8; KEY_LEN]).expect("existing key should be reused");
        assert_eq!(winner, key);

        fs::remove_file(&path).expect("remove test key file");
    }
}

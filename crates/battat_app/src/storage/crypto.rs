use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write as _},
    path::{Path, PathBuf},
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

fn read_key_file(path: &Path) -> Result<Option<[u8; KEY_LEN]>, AppError> {
    let bytes = match fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(AppError::IoError(err)),
    };

    bytes.try_into().map(Some).map_err(|bytes: Vec<u8>| {
        AppError::CryptoError(format!(
            "key file {} has invalid length {} (expected {KEY_LEN})",
            path.display(),
            bytes.len()
        ))
    })
}

fn write_key_file(path: &Path, key: &[u8; KEY_LEN]) -> Result<(), AppError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;

        options.mode(0o600);
    }

    match options.open(path) {
        Ok(mut file) => {
            file.write_all(key)?;
            file.flush()?;

            Ok(())
        }
        Err(err) if err.kind() == ErrorKind::AlreadyExists => {
            // Another instance created the key first; validate and use that one.
            read_key_file(path)?;

            Ok(())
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
        key
    } else if create {
        let key = random_bytes::<KEY_LEN>()?;

        if store_keyring(&key) {
            key
        } else {
            write_key_file(&path, &key)?;

            // If the write raced with another process, use the winner's key.
            read_key_file(&path)?.unwrap_or(key)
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
}

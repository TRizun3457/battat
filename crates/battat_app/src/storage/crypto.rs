use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, ErrorKind, Read as _, Write as _},
    path::{Path, PathBuf},
    process,
    sync::OnceLock,
    time::{Duration, SystemTime, UNIX_EPOCH},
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
const KEY_TEMP_PREFIX: &str = ".servers.key.tmp-";
const KEY_TEMP_STALE_AGE: Duration = Duration::from_mins(1);

const KEY_LEN: usize = 32;
const NONCE_LEN: usize = 12;
const MAGIC: &[u8] = b"BATTAT-SERVERS-V1\n";
const AAD: &[u8] = b"battat-servers-v1";

static CACHED_KEY: OnceLock<[u8; KEY_LEN]> = OnceLock::new();

fn key_file_path() -> Result<PathBuf, AppError> {
    Ok(data_dir()?.join(KEY_FILE_NAME))
}

fn unique_suffix(attempt: u32) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());

    format!("{}-{nanos}-{attempt}", process::id())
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

#[cfg(windows)]
mod windows_security {
    use std::{
        ffi::c_void,
        fs::{File, OpenOptions},
        io,
        mem::size_of,
        os::windows::{
            fs::OpenOptionsExt as _,
            io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
        },
        path::Path,
        ptr, slice,
    };

    use windows_sys::Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, GENERIC_READ, GENERIC_WRITE, HANDLE, LocalFree},
        Security::Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            GetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT, SetSecurityInfo,
        },
        Security::{
            ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
            DACL_SECURITY_INFORMATION, GetAce, GetAclInformation, GetSecurityDescriptorControl,
            GetSecurityDescriptorDacl, GetTokenInformation, PROTECTED_DACL_SECURITY_INFORMATION,
            PSECURITY_DESCRIPTOR, PSID, SE_DACL_PROTECTED, TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ALL_ACCESS, FILE_ATTRIBUTE_REPARSE_POINT,
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle,
            READ_CONTROL, WRITE_DAC,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };

    const ACCESS_ALLOWED_ACE_TYPE: u8 = 0;
    const LOCAL_SYSTEM_SID: &str = "S-1-5-18";
    const BUILTIN_ADMINISTRATORS_SID: &str = "S-1-5-32-544";

    struct LocalSecurityDescriptor {
        ptr: PSECURITY_DESCRIPTOR,
    }

    impl Drop for LocalSecurityDescriptor {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                // SAFETY: security descriptors returned by the Win32 security
                // APIs are allocated with LocalAlloc and must be freed with
                // LocalFree.
                let _ = unsafe { LocalFree(self.ptr) };
            }
        }
    }

    fn win32_error(code: u32) -> io::Error {
        match i32::try_from(code) {
            Ok(0) | Err(_) => {
                io::Error::other(format!("Windows API failed with error code {code}"))
            }
            Ok(raw) => io::Error::from_raw_os_error(raw),
        }
    }

    fn wide_string(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(Some(0)).collect()
    }

    fn sid_to_string(sid: PSID) -> io::Result<String> {
        let mut sid_string = ptr::null_mut();
        // SAFETY: `sid` is valid and the returned string is owned by LocalAlloc.
        let ok = unsafe { ConvertSidToStringSidW(sid, &raw mut sid_string) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }

        let mut len = 0;
        // SAFETY: ConvertSidToStringSidW returns a null-terminated string.
        while unsafe { *sid_string.add(len) } != 0 {
            len += 1;
        }
        // SAFETY: `sid_string` points to `len` initialized UTF-16 elements.
        let value = String::from_utf16_lossy(unsafe { slice::from_raw_parts(sid_string, len) });
        // SAFETY: `sid_string` was allocated by ConvertSidToStringSidW.
        let _ = unsafe { LocalFree(sid_string.cast::<c_void>()) };
        Ok(value)
    }

    fn current_user_sid_string() -> io::Result<String> {
        let mut token: HANDLE = ptr::null_mut();
        // SAFETY: GetCurrentProcess returns a valid pseudo-handle.
        let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: OpenProcessToken succeeded and returned an owned handle.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };

        let mut required = 0_u32;
        // SAFETY: First query obtains the required buffer size.
        let ok = unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                ptr::null_mut(),
                0,
                &raw mut required,
            )
        };
        if ok != 0 {
            return Err(io::Error::other(
                "GetTokenInformation unexpectedly succeeded with a null buffer",
            ));
        }
        let error = io::Error::last_os_error();
        if error.raw_os_error() != i32::try_from(ERROR_INSUFFICIENT_BUFFER).ok() || required == 0 {
            return Err(error);
        }

        let word_count = usize::try_from(required)
            .map_err(|_| io::Error::other("Windows token user buffer size exceeds usize"))?
            .div_ceil(size_of::<u64>());
        let byte_len = word_count
            .checked_mul(size_of::<u64>())
            .ok_or_else(|| io::Error::other("Windows token user buffer size overflowed"))?;
        let buffer_len = u32::try_from(byte_len)
            .map_err(|_| io::Error::other("Windows token user buffer size exceeds u32"))?;
        let mut buffer = vec![0_u64; word_count];
        let mut returned = 0_u32;
        // SAFETY: `buffer` is aligned and large enough for TOKEN_USER and its SID.
        let ok = unsafe {
            GetTokenInformation(
                token.as_raw_handle(),
                TokenUser,
                buffer.as_mut_ptr().cast::<c_void>(),
                buffer_len,
                &raw mut returned,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }

        // SAFETY: GetTokenInformation populated `buffer` with a TOKEN_USER.
        let token_user = unsafe { &*buffer.as_ptr().cast::<TOKEN_USER>() };
        sid_to_string(token_user.User.Sid)
    }

    fn acl_is_private(dacl: *const ACL, user_sid: &str) -> io::Result<bool> {
        if dacl.is_null() {
            return Ok(false);
        }

        let mut info = ACL_SIZE_INFORMATION::default();
        let info_len = u32::try_from(size_of::<ACL_SIZE_INFORMATION>())
            .map_err(|_| io::Error::other("ACL information size exceeds u32"))?;
        // SAFETY: `dacl` is valid and `info` is a valid out-pointer.
        let ok = unsafe {
            GetAclInformation(
                dacl,
                ptr::addr_of_mut!(info).cast::<c_void>(),
                info_len,
                AclSizeInformation,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }

        let mut user_seen = false;
        for index in 0..info.AceCount {
            let mut ace_ptr: *mut c_void = ptr::null_mut();
            // SAFETY: `dacl` is valid and `index` is in range.
            let ok = unsafe { GetAce(dacl, index, &raw mut ace_ptr) };
            if ok == 0 {
                return Err(io::Error::last_os_error());
            }
            if ace_ptr.is_null() {
                return Ok(false);
            }

            // SAFETY: GetAce returned a pointer to an ACE with a header.
            let header = unsafe { &*ace_ptr.cast::<ACE_HEADER>() };
            if header.AceType != ACCESS_ALLOWED_ACE_TYPE {
                return Ok(false);
            }

            // SAFETY: This is an ACCESS_ALLOWED_ACE, so the header is followed
            // by the access mask and the SID.
            let ace = unsafe { &*ace_ptr.cast::<ACCESS_ALLOWED_ACE>() };
            if ace.Mask & FILE_ALL_ACCESS != FILE_ALL_ACCESS {
                return Ok(false);
            }
            let sid: PSID = ptr::addr_of!(ace.SidStart).cast_mut().cast::<c_void>();
            let sid_string = sid_to_string(sid)?;
            if sid_string == user_sid {
                user_seen = true;
            } else if sid_string != LOCAL_SYSTEM_SID && sid_string != BUILTIN_ADMINISTRATORS_SID {
                return Ok(false);
            }
        }

        Ok(user_seen)
    }

    fn handle_acl_is_private(file: &File, user_sid: &str) -> io::Result<bool> {
        let mut dacl: *mut ACL = ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: All pointers are valid for the duration of the call.
        let error = unsafe {
            GetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                &raw mut dacl,
                ptr::null_mut(),
                &raw mut descriptor,
            )
        };
        if error != 0 {
            return Err(win32_error(error));
        }
        let descriptor_guard = LocalSecurityDescriptor { ptr: descriptor };
        if descriptor_guard.ptr.is_null() {
            return Err(io::Error::other(
                "GetSecurityInfo returned a null security descriptor",
            ));
        }

        let mut control = 0_u16;
        let mut revision = 0_u32;
        // SAFETY: The descriptor is valid and the out-pointers are writable.
        let ok = unsafe {
            GetSecurityDescriptorControl(descriptor_guard.ptr, &raw mut control, &raw mut revision)
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        if control & SE_DACL_PROTECTED == 0 {
            return Ok(false);
        }

        acl_is_private(dacl, user_sid)
    }

    fn set_private_file_acl(file: &File, user_sid: &str) -> io::Result<()> {
        let sddl = format!(
            "D:P(A;;FA;;;{user_sid})(A;;FA;;;{LOCAL_SYSTEM_SID})(A;;FA;;;{BUILTIN_ADMINISTRATORS_SID})"
        );
        let sddl_wide = wide_string(&sddl);
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: `sddl_wide` is null-terminated and descriptor is valid.
        let ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl_wide.as_ptr(),
                SDDL_REVISION_1,
                &raw mut descriptor,
                ptr::null_mut(),
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let descriptor = LocalSecurityDescriptor { ptr: descriptor };
        if descriptor.ptr.is_null() {
            return Err(io::Error::other(
                "ConvertStringSecurityDescriptorToSecurityDescriptorW returned a null descriptor",
            ));
        }

        let mut present = 0;
        let mut defaulted = 0;
        let mut dacl: *mut ACL = ptr::null_mut();
        // SAFETY: The descriptor is valid and all out-pointers are writable.
        let ok = unsafe {
            GetSecurityDescriptorDacl(
                descriptor.ptr,
                &raw mut present,
                &raw mut dacl,
                &raw mut defaulted,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        if present == 0 || dacl.is_null() {
            return Err(io::Error::other(
                "converted private key security descriptor has no DACL",
            ));
        }

        // SAFETY: `file` owns a valid handle and `dacl` remains valid while the
        // descriptor guard is alive.
        let error = unsafe {
            SetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                ptr::null_mut(),
                ptr::null_mut(),
                dacl,
                ptr::null(),
            )
        };
        if error != 0 {
            return Err(win32_error(error));
        }
        Ok(())
    }

    pub(super) fn restrict_file_permissions(file: &File) -> io::Result<()> {
        let user_sid = current_user_sid_string()?;
        set_private_file_acl(file, &user_sid)
    }

    pub(super) fn ensure_existing_key_permissions(file: &File) -> io::Result<()> {
        let user_sid = current_user_sid_string()?;
        if handle_acl_is_private(file, &user_sid)? {
            return Ok(());
        }
        set_private_file_acl(file, &user_sid)
    }

    #[cfg(test)]
    pub(super) fn file_acl_is_private(path: &Path) -> io::Result<bool> {
        let file = OpenOptions::new().read(true).open(path)?;
        let user_sid = current_user_sid_string()?;
        handle_acl_is_private(&file, &user_sid)
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    struct FileIdentity {
        volume_serial: u32,
        file_index: u64,
        attributes: u32,
    }

    fn file_identity(file: &File) -> io::Result<FileIdentity> {
        let mut info = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: `file` owns a valid handle and `info` is a valid out-pointer.
        let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut info) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }

        Ok(FileIdentity {
            volume_serial: info.dwVolumeSerialNumber,
            file_index: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
            attributes: info.dwFileAttributes,
        })
    }

    pub(super) fn path_matches_open_file(path: &Path, file: &File) -> io::Result<bool> {
        let mut options = OpenOptions::new();
        options
            .access_mode(FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS);
        let path_file = match options.open(path) {
            Ok(file) => file,
            Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(err) => return Err(err),
        };

        let path_identity = file_identity(&path_file)?;
        let opened_identity = file_identity(file)?;
        if path_identity.attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
            || opened_identity.attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        {
            return Ok(false);
        }

        Ok(path_identity.volume_serial == opened_identity.volume_serial
            && path_identity.file_index == opened_identity.file_index)
    }

    pub(super) fn apply_key_open_access(options: &mut OpenOptions) {
        options
            .access_mode(GENERIC_READ | READ_CONTROL | WRITE_DAC)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }

    pub(super) fn apply_temp_create_access(options: &mut OpenOptions) {
        options
            .access_mode(GENERIC_WRITE | READ_CONTROL | WRITE_DAC)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }

    pub(super) fn apply_temp_cleanup_access(options: &mut OpenOptions) {
        options
            .access_mode(GENERIC_READ | GENERIC_WRITE | READ_CONTROL)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }
}

fn is_symlink_or_reparse(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

        metadata.file_type().is_symlink()
            || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

#[cfg(unix)]
fn apply_no_follow(options: &mut OpenOptions) {
    use std::os::unix::fs::OpenOptionsExt as _;

    options.custom_flags(libc::O_NOFOLLOW);
}

fn is_symlink_open_error(err: &io::Error) -> bool {
    #[cfg(unix)]
    {
        let code = err.raw_os_error();
        code == Some(libc::ELOOP) || code == Some(libc::EMLINK)
    }
    #[cfg(not(unix))]
    {
        let _ = err;
        false
    }
}

fn path_matches_open_file(path: &Path, file: &File) -> io::Result<bool> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt as _;

        let path_metadata = match fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(false),
            Err(err) => return Err(err),
        };
        if !path_metadata.file_type().is_file() || is_symlink_or_reparse(&path_metadata) {
            return Ok(false);
        }
        let handle_metadata = file.metadata()?;
        if !handle_metadata.file_type().is_file() {
            return Ok(false);
        }
        Ok(path_metadata.dev() == handle_metadata.dev()
            && path_metadata.ino() == handle_metadata.ino())
    }
    #[cfg(windows)]
    {
        windows_security::path_matches_open_file(path, file)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (path, file);
        Ok(true)
    }
}

fn remove_temp_file(path: &Path) {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => log::warn!("unable to remove temporary server key file: {err}"),
    }
}

fn remove_owned_open_temp_file(path: &Path, file: &File) {
    match path_matches_open_file(path, file) {
        Ok(true) => remove_temp_file(path),
        Ok(false) => {
            log::warn!(
                "temporary server key file {} changed before removal; leaving it untouched",
                path.display()
            );
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => log::warn!(
            "unable to validate temporary server key file {} before removal: {err}",
            path.display()
        ),
    }
}

fn open_existing_temp_file_no_follow(path: &Path) -> io::Result<File> {
    let path_metadata = fs::symlink_metadata(path)?;
    if !path_metadata.file_type().is_file() || is_symlink_or_reparse(&path_metadata) {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "temporary server key path is not a regular file",
        ));
    }

    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(unix)]
    apply_no_follow(&mut options);
    #[cfg(windows)]
    windows_security::apply_temp_cleanup_access(&mut options);

    let file = match options.open(path) {
        Ok(file) => file,
        Err(err) if is_symlink_open_error(&err) => {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "temporary server key path is a symlink",
            ));
        }
        Err(err) => return Err(err),
    };

    let handle_metadata = file.metadata()?;
    if !handle_metadata.file_type().is_file() || is_symlink_or_reparse(&handle_metadata) {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "opened temporary server key path is not a regular file",
        ));
    }
    if !path_matches_open_file(path, &file)? {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "temporary server key path changed while opening",
        ));
    }

    Ok(file)
}

fn open_key_file_no_follow(path: &Path) -> io::Result<Option<File>> {
    let path_metadata = match fs::symlink_metadata(path) {
        Ok(metadata) => metadata,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    if !path_metadata.file_type().is_file() || is_symlink_or_reparse(&path_metadata) {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "server key path is not a regular file",
        ));
    }

    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    apply_no_follow(&mut options);
    #[cfg(windows)]
    windows_security::apply_key_open_access(&mut options);

    let file = match options.open(path) {
        Ok(file) => file,
        Err(err) if is_symlink_open_error(&err) => {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "server key path is a symlink",
            ));
        }
        Err(err) => return Err(err),
    };

    let handle_metadata = file.metadata()?;
    if !handle_metadata.file_type().is_file() || is_symlink_or_reparse(&handle_metadata) {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "opened server key path is not a regular file",
        ));
    }
    if !path_matches_open_file(path, &file)? {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "server key path changed while opening",
        ));
    }

    Ok(Some(file))
}

#[cfg(unix)]
fn restrict_file_permissions(file: &File) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    file.set_permissions(fs::Permissions::from_mode(0o600))
}

#[cfg(windows)]
fn restrict_file_permissions(file: &File) -> io::Result<()> {
    windows_security::restrict_file_permissions(file)
}

#[cfg(unix)]
fn ensure_existing_key_permissions(file: &File) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;

    let mode = file.metadata()?.permissions().mode() & 0o777;
    if mode == 0o600 {
        Ok(())
    } else {
        restrict_file_permissions(file)
    }
}

#[cfg(windows)]
fn ensure_existing_key_permissions(file: &File) -> io::Result<()> {
    windows_security::ensure_existing_key_permissions(file)
}

fn read_key_file(path: &Path) -> Result<Option<[u8; KEY_LEN]>, AppError> {
    read_key_file_with(path, ensure_existing_key_permissions)
}

fn read_key_file_with<S>(
    path: &Path,
    secure_permissions: S,
) -> Result<Option<[u8; KEY_LEN]>, AppError>
where
    S: FnOnce(&File) -> io::Result<()>,
{
    let Some(mut file) = open_key_file_no_follow(path).map_err(AppError::IoError)? else {
        return Ok(None);
    };

    // Verify/repair permissions on the opened handle before reading secret
    // bytes. Permission repair is best-effort for an existing intact key: report
    // the failure but do not make the encrypted store unavailable.
    if let Err(err) = secure_permissions(&file) {
        log::warn!(
            "unable to verify or repair permissions for existing server key file {}; continuing to read the intact key: {err}",
            path.display()
        );
    }

    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).map_err(AppError::IoError)?;

    bytes.try_into().map(Some).map_err(|bytes: Vec<u8>| {
        AppError::CryptoError(format!(
            "key file {} has invalid length {} (expected {KEY_LEN})",
            path.display(),
            bytes.len()
        ))
    })
}

fn map_try_lock_error(err: TryLockError, context: &str) -> io::Error {
    match err {
        TryLockError::WouldBlock => io::Error::new(
            ErrorKind::WouldBlock,
            format!("{context}: file is locked by another process"),
        ),
        TryLockError::Error(err) => err,
    }
}

struct TempKeyFile {
    path: Option<PathBuf>,
    file: Option<File>,
}

impl TempKeyFile {
    fn into_parts(mut self) -> (PathBuf, File) {
        let path = self.path.take().expect("temporary key file has a path");
        let file = self.file.take().expect("temporary key file has a handle");
        (path, file)
    }
}

impl Drop for TempKeyFile {
    fn drop(&mut self) {
        if let (Some(path), Some(file)) = (self.path.take(), self.file.take()) {
            remove_owned_open_temp_file(&path, &file);
        }
    }
}

fn cleanup_stale_key_temp_files(key_path: &Path) {
    let Some(parent) = key_path.parent() else {
        return;
    };

    let entries = match fs::read_dir(parent) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return,
        Err(err) => {
            log::warn!("unable to scan for stale server key temporary files: {err}");
            return;
        }
    };

    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        if !name.starts_with(KEY_TEMP_PREFIX) {
            continue;
        }

        let path = entry.path();
        let file = match open_existing_temp_file_no_follow(&path) {
            Ok(file) => file,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => {
                log::warn!(
                    "skipping unsafe temporary server key file {}: {err}",
                    path.display()
                );
                continue;
            }
        };

        let recent = file
            .metadata()
            .ok()
            .and_then(|metadata| metadata.modified().ok())
            .and_then(|modified| SystemTime::now().duration_since(modified).ok())
            .is_none_or(|age| age < KEY_TEMP_STALE_AGE);
        if recent {
            // A freshly created temp file may be between create_new and
            // try_lock in another process; never remove it during that window.
            continue;
        }

        match file.try_lock() {
            Ok(()) => {
                // Hold the lock while validating and removing the path so an
                // active process cannot acquire it between the check and unlink.
                remove_owned_open_temp_file(&path, &file);
            }
            Err(TryLockError::WouldBlock) => {}
            Err(TryLockError::Error(err)) => {
                log::debug!(
                    "skipping temporary server key file {} because it could not be locked: {err}",
                    path.display()
                );
            }
        }
    }
}

fn create_temp_key_file(path: &Path) -> Result<(PathBuf, File), AppError> {
    create_temp_key_file_with(path, |_, file| restrict_file_permissions(file))
}

fn create_temp_key_file_with<F>(
    path: &Path,
    restrict_permissions: F,
) -> Result<(PathBuf, File), AppError>
where
    F: FnOnce(&Path, &File) -> io::Result<()>,
{
    for attempt in 0..32 {
        let temp_path = path.with_file_name(format!("{KEY_TEMP_PREFIX}{}", unique_suffix(attempt)));

        let mut options = OpenOptions::new();
        options.write(true).create_new(true);

        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;

            options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
        }
        #[cfg(windows)]
        windows_security::apply_temp_create_access(&mut options);

        match options.open(&temp_path) {
            Ok(file) => {
                // Lock immediately after create_new and before permission setup
                // or any secret write. Stale cleanup also ignores recent files,
                // which closes the create_new-to-try_lock window.
                if let Err(err) = file
                    .try_lock()
                    .map_err(|err| map_try_lock_error(err, "unable to lock temporary key file"))
                {
                    remove_owned_open_temp_file(&temp_path, &file);
                    drop(file);
                    return Err(AppError::IoError(err));
                }

                if let Err(err) = restrict_permissions(&temp_path, &file) {
                    remove_owned_open_temp_file(&temp_path, &file);
                    drop(file);
                    return Err(AppError::IoError(err));
                }

                return Ok((temp_path, file));
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
            Err(err) => return Err(AppError::IoError(err)),
        }
    }

    Err(AppError::IoError(io::Error::new(
        ErrorKind::AlreadyExists,
        "unable to allocate a unique temporary key file name",
    )))
}

fn write_key_temp_file_with<W>(path: &Path, write_key: W) -> Result<TempKeyFile, AppError>
where
    W: FnOnce(&mut File) -> io::Result<()>,
{
    let (temp_path, mut file) = create_temp_key_file(path)?;

    let write_result = (|| -> io::Result<()> {
        write_key(&mut file)?;
        file.flush()?;
        file.sync_all()
    })();

    if let Err(err) = write_result {
        remove_owned_open_temp_file(&temp_path, &file);
        drop(file);
        return Err(AppError::IoError(err));
    }

    Ok(TempKeyFile {
        path: Some(temp_path),
        file: Some(file),
    })
}

fn write_key_temp_file(path: &Path, key: &[u8; KEY_LEN]) -> Result<TempKeyFile, AppError> {
    write_key_temp_file_with(path, |file| file.write_all(key))
}

#[cfg(unix)]
fn sync_parent_directory(path: &Path) {
    let Some(parent) = path.parent() else {
        return;
    };

    match File::open(parent) {
        Ok(directory) => {
            if let Err(err) = directory.sync_all() {
                log::warn!("unable to sync server key directory: {err}");
            }
        }
        Err(err) => log::warn!("unable to open server key directory for sync: {err}"),
    }
}

#[cfg(not(unix))]
fn sync_parent_directory(_path: &Path) {}

fn ensure_key_file(path: &Path, key: &[u8; KEY_LEN]) -> Result<[u8; KEY_LEN], AppError> {
    ensure_key_file_with(path, key, || write_key_temp_file(path, key), || {})
}

fn ensure_key_file_with<W, B>(
    path: &Path,
    key: &[u8; KEY_LEN],
    write_temp: W,
    before_publish: B,
) -> Result<[u8; KEY_LEN], AppError>
where
    W: FnOnce() -> Result<TempKeyFile, AppError>,
    B: FnOnce(),
{
    cleanup_stale_key_temp_files(path);

    if let Some(existing) = read_key_file(path)? {
        return Ok(existing);
    }

    let temp = write_temp()?;
    before_publish();

    // Hard-linking publishes the complete, synced temp file atomically without
    // ever replacing a valid key created concurrently by another process. Keep
    // the temp file locked until after publication so stale-file cleanup in
    // other processes cannot remove an active temp file.
    let (temp_path, file) = temp.into_parts();
    let publish_result = fs::hard_link(&temp_path, path);
    remove_owned_open_temp_file(&temp_path, &file);
    drop(file);

    match publish_result {
        Ok(()) => {
            sync_parent_directory(path);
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

fn load_key_from<R, S>(
    path: &Path,
    create: bool,
    read_keyring: R,
    mut store_keyring: S,
) -> Result<[u8; KEY_LEN], AppError>
where
    R: FnOnce() -> Option<[u8; KEY_LEN]>,
    S: FnMut(&[u8; KEY_LEN]) -> bool,
{
    if let Some(key) = read_key_file(path)? {
        Ok(key)
    } else if let Some(key) = read_keyring() {
        // Persist the keyring key as a fallback so a later keyring outage does
        // not make existing encrypted data inaccessible.
        match ensure_key_file(path, &key) {
            Ok(file_key) => {
                if file_key != key && !store_keyring(&file_key) {
                    log::warn!("unable to synchronize OS keyring with existing key file");
                }
                Ok(file_key)
            }
            Err(err) => {
                log::warn!(
                    "unable to persist keyring server key to fallback file; continuing with OS keyring only (reduced recoverability): {err}"
                );
                Ok(key)
            }
        }
    } else if create {
        let generated_key = random_bytes::<KEY_LEN>()?;
        let key = ensure_key_file(path, &generated_key)?;

        if !store_keyring(&key) {
            log::warn!("unable to store server key in OS keyring");
        }

        Ok(key)
    } else {
        Err(AppError::CryptoError(
            "server store key is unavailable (keyring is not accessible and no fallback key file exists)"
                .to_string(),
        ))
    }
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
    let key = load_key_from(&path, create, read_keyring, store_keyring)?;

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
        env,
        ffi::OsString,
        process,
        sync::{Arc, Barrier, mpsc},
        thread,
        time::{SystemTime, UNIX_EPOCH},
    };

    #[cfg(windows)]
    use std::{os::windows::fs::symlink_file, process::Command as StdCommand};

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

    fn unique_test_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let dir = env::temp_dir().join(format!("battat-crypto-test-{}-{nanos}", process::id()));
        fs::create_dir_all(&dir).expect("create test temp dir");
        dir
    }

    fn unique_key_path() -> PathBuf {
        unique_test_dir().join("servers.key")
    }

    fn set_old_mtime(path: &Path, age: Duration) {
        let file = OpenOptions::new()
            .write(true)
            .open(path)
            .expect("open test file to set mtime");
        file.set_times(fs::FileTimes::new().set_modified(SystemTime::now() - age))
            .expect("set old test file mtime");
    }

    #[test]
    fn key_file_is_private_and_existing_key_wins() {
        let dir = unique_test_dir();
        let path = dir.join("servers.key");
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

        fs::remove_dir_all(&dir).expect("remove test key file");
    }

    #[test]
    fn partial_key_write_failure_cleans_up_temp_and_final_files() {
        let dir = unique_test_dir();
        let path = dir.join("servers.key");
        let key = TEST_KEY;

        let result = ensure_key_file_with(
            &path,
            &key,
            || {
                write_key_temp_file_with(&path, |file| {
                    file.write_all(&key[..5])?;
                    Err(io::Error::other("simulated partial key write failure"))
                })
            },
            || {},
        );

        let Err(err) = result else {
            panic!("partial key write should fail");
        };
        match err {
            AppError::IoError(err) => assert!(err.to_string().contains("simulated")),
            other => panic!("expected io error, got {other:?}"),
        }

        assert!(!path.exists());
        let entries: Vec<_> = fs::read_dir(&dir)
            .expect("read test dir")
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        assert!(entries.is_empty());

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn existing_key_race_uses_winner_without_overwriting_it() {
        let dir = unique_test_dir();
        let path = dir.join("servers.key");
        let generated_key = [3_u8; KEY_LEN];
        let winning_key = [4_u8; KEY_LEN];

        let result = ensure_key_file_with(
            &path,
            &generated_key,
            || write_key_temp_file(&path, &generated_key),
            || fs::write(&path, winning_key).expect("simulate winning key file"),
        )
        .expect("existing key should win");

        assert_eq!(result, winning_key);
        assert_eq!(fs::read(&path).expect("read winner"), winning_key);

        let entries: Vec<_> = fs::read_dir(&dir)
            .expect("read test dir")
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        assert_eq!(entries, vec![OsString::from("servers.key")]);

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[cfg(unix)]
    #[test]
    fn existing_key_with_insecure_permissions_is_repaired_before_use() {
        use std::os::unix::fs::PermissionsExt as _;

        let dir = unique_test_dir();
        let path = dir.join("servers.key");
        fs::write(&path, TEST_KEY).expect("write valid key");
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644))
            .expect("make existing key world-readable");

        let loaded = read_key_file(&path)
            .expect("existing key should still load after permission repair")
            .expect("key should exist");
        assert_eq!(loaded, TEST_KEY);

        let mode = fs::metadata(&path)
            .expect("key metadata should be readable")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);
        assert_eq!(fs::read(&path).expect("read repaired key"), TEST_KEY);

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn permission_repair_failure_preserves_existing_key_contents_and_readability() {
        let dir = unique_test_dir();
        let path = dir.join("servers.key");
        fs::write(&path, TEST_KEY).expect("write valid key");

        let loaded = read_key_file_with(&path, |_| {
            Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "simulated existing-key permission repair failure",
            ))
        })
        .expect("intact key must remain readable when permission repair fails")
        .expect("key should exist");
        assert_eq!(loaded, TEST_KEY);
        assert_eq!(
            fs::read(&path).expect("key must remain intact after repair failure"),
            TEST_KEY
        );

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[cfg(windows)]
    #[test]
    fn existing_key_windows_acl_is_repaired_and_revalidated() {
        let dir = unique_test_dir();
        let path = dir.join("servers.key");
        fs::write(&path, TEST_KEY).expect("write valid key");

        let grant_explicit_ace = || {
            let grant = StdCommand::new("icacls")
                .arg(&path)
                .arg("/grant")
                .arg("*S-1-1-0:(R)")
                .status()
                .expect("run icacls to create a permissive explicit test ACE");
            assert!(grant.success(), "unable to create permissive test ACL");
        };

        grant_explicit_ace();
        assert!(
            !windows_security::file_acl_is_private(&path).expect("inspect permissive test ACL"),
            "test setup should have a non-private ACL"
        );

        let loaded = read_key_file(&path)
            .expect("existing key should load after ACL repair")
            .expect("key should exist");
        assert_eq!(loaded, TEST_KEY);
        assert!(
            windows_security::file_acl_is_private(&path).expect("inspect repaired ACL"),
            "repair must replace the DACL and remove explicit permissive ACEs"
        );

        // A later external ACL change at the same path must not be hidden by a
        // permanent per-path verification cache.
        grant_explicit_ace();
        assert!(
            !windows_security::file_acl_is_private(&path)
                .expect("inspect re-permissioned test ACL")
        );
        assert_eq!(
            read_key_file(&path)
                .expect("existing key should load after second ACL repair")
                .expect("key should exist"),
            TEST_KEY
        );
        assert!(
            windows_security::file_acl_is_private(&path).expect("inspect second repaired ACL"),
            "each read must revalidate and repair a changed ACL"
        );
        assert_eq!(
            fs::read(&path).expect("read repaired key"),
            TEST_KEY,
            "ACL repair must preserve key contents"
        );

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn stale_temp_cleanup_removes_old_unlocked_files_and_keeps_recent_and_active_files() {
        let dir = unique_test_dir();
        let path = dir.join("servers.key");
        let stale_path = dir.join(format!("{KEY_TEMP_PREFIX}stale-1"));
        fs::write(&stale_path, b"stale").expect("write stale temp file");
        set_old_mtime(&stale_path, KEY_TEMP_STALE_AGE + Duration::from_mins(1));
        let recent_path = dir.join(format!("{KEY_TEMP_PREFIX}recent-1"));
        fs::write(&recent_path, b"recent").expect("write recent temp file");

        let active = write_key_temp_file(&path, &TEST_KEY).expect("create locked temp file");
        let active_path = active
            .path
            .clone()
            .expect("temporary key file should have a path");
        assert!(active_path.exists());

        cleanup_stale_key_temp_files(&path);

        assert!(
            !stale_path.exists(),
            "unlocked old temp file should be removed"
        );
        assert!(
            recent_path.exists(),
            "recent temp file may be between create_new and try_lock and must be preserved"
        );
        assert!(
            active_path.exists(),
            "active locked temp file must not be removed"
        );
        drop(active);
        assert!(
            !active_path.exists(),
            "dropping a temporary key file should remove it"
        );

        fs::remove_file(&recent_path).expect("remove recent test temp file");
        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[cfg(unix)]
    #[test]
    fn symlink_key_and_temp_paths_are_rejected_without_touching_targets() {
        use std::os::unix::fs::{PermissionsExt as _, symlink};

        let dir = unique_test_dir();
        let victim = dir.join("victim.dat");
        fs::write(&victim, TEST_KEY).expect("write victim file");
        fs::set_permissions(&victim, fs::Permissions::from_mode(0o644))
            .expect("make victim file permissive");

        let temp_link = dir.join(format!("{KEY_TEMP_PREFIX}link"));
        symlink(&victim, &temp_link).expect("create temp symlink");
        cleanup_stale_key_temp_files(&dir.join("servers.key"));
        assert!(
            fs::symlink_metadata(&temp_link)
                .expect("temp symlink metadata")
                .file_type()
                .is_symlink(),
            "cleanup must leave a symlink temp path untouched"
        );
        assert_eq!(fs::read(&victim).expect("read victim"), TEST_KEY);
        assert_eq!(
            fs::symlink_metadata(&victim)
                .expect("victim metadata")
                .permissions()
                .mode()
                & 0o777,
            0o644,
            "cleanup must not chmod a symlink target"
        );

        let key_link = dir.join("servers.key");
        symlink(&victim, &key_link).expect("create key symlink");
        match read_key_file(&key_link) {
            Err(AppError::IoError(err)) => assert_eq!(err.kind(), ErrorKind::InvalidData),
            other => panic!("expected symlink key path rejection, got {other:?}"),
        }
        assert_eq!(
            fs::symlink_metadata(&victim)
                .expect("victim metadata")
                .permissions()
                .mode()
                & 0o777,
            0o644,
            "reading a symlink key path must not chmod its target"
        );

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[cfg(windows)]
    #[test]
    fn windows_symlink_key_and_temp_paths_are_rejected_without_touching_targets() {
        let dir = unique_test_dir();
        let victim = dir.join("victim.dat");
        fs::write(&victim, TEST_KEY).expect("write victim file");
        assert!(
            !windows_security::file_acl_is_private(&victim)
                .expect("inspect victim ACL before symlink tests"),
            "test victim should not start with a private protected ACL"
        );

        let temp_link = dir.join(format!("{KEY_TEMP_PREFIX}link"));
        if let Err(err) = symlink_file(&victim, &temp_link) {
            if err.kind() == ErrorKind::PermissionDenied || err.raw_os_error() == Some(1314) {
                fs::remove_dir_all(&dir).expect("remove test dir");
                return;
            }
            panic!("unable to create Windows symlink test setup: {err}");
        }

        cleanup_stale_key_temp_files(&dir.join("servers.key"));
        assert!(
            fs::symlink_metadata(&temp_link)
                .expect("temp symlink metadata")
                .file_type()
                .is_symlink(),
            "cleanup must leave a symlink temp path untouched"
        );
        assert_eq!(fs::read(&victim).expect("read victim"), TEST_KEY);
        assert!(
            !windows_security::file_acl_is_private(&victim)
                .expect("inspect victim ACL after cleanup"),
            "cleanup must not rewrite a symlink target ACL"
        );

        let key_link = dir.join("servers.key");
        symlink_file(&victim, &key_link).expect("create key symlink");
        match read_key_file(&key_link) {
            Err(AppError::IoError(err)) => assert_eq!(err.kind(), ErrorKind::InvalidData),
            other => panic!("expected symlink key path rejection, got {other:?}"),
        }
        assert!(
            !windows_security::file_acl_is_private(&victim)
                .expect("inspect victim ACL after key read"),
            "reading a symlink key path must not rewrite its target ACL"
        );

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn cleanup_preserves_temp_path_replaced_by_another_file() {
        let dir = unique_test_dir();
        let path = dir.join("servers.key");
        let temp = write_key_temp_file(&path, &TEST_KEY).expect("create active temp file");
        let temp_path = temp
            .path
            .clone()
            .expect("temporary key file should have a path");
        let original_path = dir.join("original-temp");
        fs::rename(&temp_path, &original_path).expect("move active temp file");
        fs::write(&temp_path, b"replacement").expect("write replacement file");

        remove_owned_open_temp_file(
            &temp_path,
            temp.file.as_ref().expect("temporary key file handle"),
        );
        assert_eq!(
            fs::read(&temp_path).expect("read replacement after manual cleanup"),
            b"replacement",
            "identity-validated cleanup must not remove a replaced path"
        );

        drop(temp);
        assert_eq!(
            fs::read(&temp_path).expect("read replacement after drop"),
            b"replacement",
            "dropping a temporary key file must not remove a replaced path"
        );
        assert!(original_path.exists(), "original temp file should remain");

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn temp_file_is_locked_before_permission_restriction_blocks_cleanup_race() {
        let dir = unique_test_dir();
        let path = dir.join("servers.key");
        let stale_path = dir.join(format!("{KEY_TEMP_PREFIX}stale-concurrent"));
        fs::write(&stale_path, b"stale").expect("write stale temp file");
        set_old_mtime(&stale_path, KEY_TEMP_STALE_AGE + Duration::from_mins(1));

        let (created_tx, created_rx) = mpsc::channel();
        let (cleanup_done_tx, cleanup_done_rx) = mpsc::channel();
        let worker_path = path.clone();
        let worker = thread::spawn(move || {
            create_temp_key_file_with(&worker_path, |temp_path, _file| {
                created_tx
                    .send(temp_path.to_path_buf())
                    .expect("report temporary key file path");
                cleanup_done_rx.recv().expect("wait for concurrent cleanup");
                Ok(())
            })
        });

        let temp_path = created_rx
            .recv()
            .expect("worker should create temp file before restricting permissions");
        assert!(temp_path.exists());
        assert!(stale_path.exists());

        cleanup_stale_key_temp_files(&path);

        assert!(
            !stale_path.exists(),
            "unlocked stale temp file should be removed"
        );
        assert!(
            temp_path.exists(),
            "new temp file must already be locked before permission restriction"
        );

        cleanup_done_tx
            .send(())
            .expect("let worker finish permission setup");
        let (returned_path, file) = worker
            .join()
            .expect("worker should not panic")
            .expect("temp file creation should succeed");
        assert_eq!(returned_path, temp_path);

        cleanup_stale_key_temp_files(&path);
        assert!(
            returned_path.exists(),
            "returned temp file remains locked until dropped"
        );

        remove_owned_open_temp_file(&returned_path, &file);
        drop(file);
        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn permission_setup_failure_cleans_up_temp_and_final_files() {
        let dir = unique_test_dir();
        let path = dir.join("servers.key");

        let result = create_temp_key_file_with(&path, |_, _| {
            Err(io::Error::new(
                ErrorKind::PermissionDenied,
                "simulated permission setup failure",
            ))
        });

        match result {
            Ok(_) => panic!("permission setup failure must prevent key file creation"),
            Err(AppError::IoError(err)) => assert!(err.to_string().contains("simulated")),
            Err(other) => panic!("expected io error, got {other:?}"),
        }

        assert!(!path.exists());
        let entries: Vec<_> = fs::read_dir(&dir)
            .expect("read test dir")
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        assert!(entries.is_empty());

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn concurrent_initialization_converges_on_one_complete_key() {
        const THREADS: usize = 8;

        let dir = unique_test_dir();
        let path = dir.join("servers.key");
        let barrier = Arc::new(Barrier::new(THREADS));
        let mut handles = Vec::with_capacity(THREADS);

        for index in 0..THREADS {
            let path = path.clone();
            let barrier = Arc::clone(&barrier);
            handles.push(thread::spawn(move || {
                let key = [u8::try_from(index).expect("test index should fit u8") + 1; KEY_LEN];
                barrier.wait();
                ensure_key_file(&path, &key).expect("concurrent initialization should succeed")
            }));
        }

        let keys: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().expect("worker should not panic"))
            .collect();
        let winner = keys[0];
        assert!(
            keys.iter().all(|key| *key == winner),
            "all concurrent initializers must converge on the winning key"
        );
        assert_eq!(
            read_key_file(&path).expect("read key"),
            Some(winner),
            "final key file must contain one complete winner key"
        );

        let entries: Vec<_> = fs::read_dir(&dir)
            .expect("read test dir")
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        assert_eq!(entries, vec![OsString::from("servers.key")]);

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn short_key_file_returns_clear_error_without_overwriting_it() {
        let dir = unique_test_dir();
        let path = dir.join("servers.key");
        fs::write(&path, b"short").expect("write short key file");

        let read_err = read_key_file(&path).unwrap_err();
        match read_err {
            AppError::CryptoError(message) => {
                assert!(message.contains("invalid length 5"));
                assert!(message.contains("expected 32"));
            }
            other => panic!("expected crypto error, got {other:?}"),
        }

        let ensure_err = ensure_key_file(&path, &TEST_KEY).unwrap_err();
        match ensure_err {
            AppError::CryptoError(message) => assert!(message.contains("invalid length 5")),
            other => panic!("expected crypto error, got {other:?}"),
        }
        assert_eq!(fs::read(&path).expect("read short key"), b"short");

        fs::remove_file(&path).expect("remove invalid key file");
        let created = ensure_key_file(&path, &TEST_KEY).expect("recreate valid key");
        assert_eq!(created, TEST_KEY);
        assert_eq!(fs::read(&path).expect("read recreated key"), TEST_KEY);

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn key_creation_fails_when_fallback_file_cannot_be_persisted() {
        let dir = unique_test_dir();
        let path = dir.join("missing-parent").join("servers.key");
        let mut stored = false;

        let result = load_key_from(
            &path,
            true,
            || None,
            |_| {
                stored = true;
                true
            },
        );

        match result {
            Ok(_) => panic!("new key must not rely on keyring only when file creation fails"),
            Err(AppError::IoError(_)) => {}
            Err(other) => panic!("expected io error, got {other:?}"),
        }
        assert!(!stored);

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn keyring_fallback_reports_outage_when_file_is_unavailable() {
        let dir = unique_test_dir();
        let path = dir.join("missing-parent").join("servers.key");

        let loaded = load_key_from(&path, false, || Some(TEST_KEY), |_| false)
            .expect("existing keyring key should still be usable");
        assert_eq!(loaded, TEST_KEY);

        let outage = load_key_from(&path, false, || None, |_| false);
        match outage {
            Err(AppError::CryptoError(message)) => {
                assert!(message.contains("key is unavailable"));
            }
            other => panic!("expected clear key-unavailable error, got {other:?}"),
        }

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn existing_valid_key_is_not_replaced_by_keyring_sync() {
        let dir = unique_test_dir();
        let path = dir.join("servers.key");
        let file_key = [11_u8; KEY_LEN];
        let keyring_key = [12_u8; KEY_LEN];
        let mut stored_keyring = None;

        ensure_key_file(&path, &file_key).expect("create file key");

        let loaded = load_key_from(
            &path,
            false,
            || Some(keyring_key),
            |key| {
                stored_keyring = Some(*key);
                true
            },
        )
        .expect("file key should load");

        assert_eq!(loaded, file_key);
        assert_eq!(stored_keyring, None);

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn existing_keyfile_loads_through_load_key_from_without_keyring() {
        let dir = unique_test_dir();
        let path = dir.join("servers.key");
        let key = [13_u8; KEY_LEN];

        ensure_key_file(&path, &key).expect("create key");
        let loaded = load_key_from(
            &path,
            false,
            || panic!("keyring must not be consulted when key file exists"),
            |_| panic!("keyring must not be written when key file exists"),
        )
        .expect("key should load from file");

        assert_eq!(loaded, key);

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn temp_key_file_is_removed_when_existing_key_is_invalid() {
        let dir = unique_test_dir();
        let path = dir.join("servers.key");
        fs::write(&path, b"short").expect("write short key");

        let result = ensure_key_file_with(
            &path,
            &TEST_KEY,
            || write_key_temp_file(&path, &TEST_KEY),
            || {},
        );
        assert!(matches!(result, Err(AppError::CryptoError(_))));
        let entries: Vec<_> = fs::read_dir(&dir)
            .expect("read test dir")
            .flatten()
            .map(|entry| entry.file_name())
            .collect();
        assert_eq!(entries, vec![OsString::from("servers.key")]);

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn unique_key_path_uses_test_temp_dir() {
        let path = unique_key_path();
        let parent = path.parent().expect("key path parent");
        fs::create_dir_all(parent).expect("create key test dir");
        ensure_key_file(&path, &TEST_KEY).expect("create key");
        assert_eq!(read_key_file(&path).expect("read key"), Some(TEST_KEY));
        fs::remove_dir_all(parent).expect("remove key test dir");
    }
}

use std::{
    env::temp_dir,
    fs::{self, File, OpenOptions, TryLockError},
    future::Future,
    io::{self, ErrorKind, Write as _},
    mem,
    path::{Path, PathBuf},
    pin::Pin,
    process,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::{
    core::{
        DAEMON_STATE, DaemonRunningData,
        DaemonState::{self, Running},
        TempFileIdentity,
    },
    error::DaemonError,
};

use battat_ipc::{
    core::{IpcCommand, IpcResponse},
    error::IpcError,
};

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD as B64_URL_SAFE_NO_PAD};
use sha2::{Digest as _, Sha256};
use tokio::{
    process::{Child, Command as ProcessCommand},
    time::{sleep, timeout as tokio_timeout},
};

const TEMP_CONFIG_PREFIX: &str = "battat-daemon-xray-";
const TEMP_CONFIG_STALE_AGE: Duration = Duration::from_mins(1);
const STARTUP_CHECK_ATTEMPTS: usize = 10;
const STARTUP_CHECK_INTERVAL: Duration = Duration::from_millis(50);
const XRAY_STOP_TIMEOUT: Duration = Duration::from_secs(5);

fn command_summary(cmd: &IpcCommand) -> String {
    match cmd {
        IpcCommand::Ping => "Ping".to_string(),
        IpcCommand::Stop => "Stop".to_string(),
        IpcCommand::Start {
            xray_config_json,
            xray_location_asset,
            ..
        } => format!(
            "Start (config_bytes={}, has_location_asset={})",
            xray_config_json.len(),
            xray_location_asset.is_some()
        ),
    }
}

pub async fn on_command(cmd: IpcCommand) -> IpcResponse {
    log::info!("ipc command: {}", command_summary(&cmd));

    let mut state = DAEMON_STATE.lock().await;

    match cmd {
        IpcCommand::Ping => state.status(),
        IpcCommand::Start {
            xray_path,
            xray_config_json,
            xray_location_asset,
        } => {
            state
                .start(
                    &xray_path,
                    &xray_config_json,
                    xray_location_asset.as_deref(),
                )
                .await
        }
        IpcCommand::Stop => state.stop().await,
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "ipc server uses `e.into()` to convert error, creating new instance; this is intended bevaviour"
)]
pub fn on_error(err: IpcError) {
    log::error!("ipc error: {err}");
}

#[cfg(windows)]
mod windows_security {
    use std::{
        ffi::c_void,
        fs::{File, Metadata, OpenOptions},
        io,
        mem::size_of,
        os::windows::{
            fs::{MetadataExt as _, OpenOptionsExt as _},
            io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
        },
        path::Path,
        ptr, slice,
    };

    use windows_sys::Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, GENERIC_WRITE, HANDLE, LocalFree},
        Security::Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            SDDL_REVISION_1, SE_FILE_OBJECT, SetSecurityInfo,
        },
        Security::{
            ACL, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
            PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID, TOKEN_QUERY,
            TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ,
            FILE_SHARE_WRITE, GetFileInformationByHandle, READ_CONTROL, WRITE_DAC,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };

    #[cfg(test)]
    use std::os::windows::ffi::OsStrExt as _;

    #[cfg(test)]
    use windows_sys::Win32::{
        Security::Authorization::GetNamedSecurityInfoW,
        Security::{
            ACCESS_ALLOWED_ACE, ACE_HEADER, ACL_SIZE_INFORMATION, AclSizeInformation, GetAce,
            GetAclInformation, GetSecurityDescriptorControl, SE_DACL_PROTECTED,
        },
        Storage::FileSystem::FILE_ALL_ACCESS,
    };

    #[cfg(test)]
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

    #[cfg(test)]
    fn wide_path(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain(Some(0)).collect()
    }

    fn sid_to_string(sid: PSID) -> io::Result<String> {
        let mut sid_string = ptr::null_mut();
        // SAFETY: `sid` is a valid SID from the caller and `sid_string` is a
        // valid out-pointer; the returned string is owned by LocalAlloc.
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
        // SAFETY: GetCurrentProcess returns a valid pseudo-handle and `token`
        // is a valid out-pointer.
        let ok = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: OpenProcessToken succeeded and returned an owned handle.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };

        let mut required = 0_u32;
        // SAFETY: The first call queries the required buffer size with a null
        // buffer and zero length.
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
        // SAFETY: `buffer` is aligned and large enough for the TOKEN_USER
        // structure and its trailing SID.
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

    #[cfg(test)]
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

    #[cfg(test)]
    fn inspect_named_dacl(path: &Path) -> io::Result<(LocalSecurityDescriptor, *mut ACL)> {
        let path_wide = wide_path(path);
        let mut dacl: *mut ACL = ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: All pointers are valid for the duration of the call.
        let error = unsafe {
            GetNamedSecurityInfoW(
                path_wide.as_ptr(),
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
                "GetNamedSecurityInfoW returned a null security descriptor",
            ));
        }
        Ok((descriptor_guard, dacl))
    }

    pub(super) fn restrict_file_permissions(file: &File) -> io::Result<()> {
        let user_sid = current_user_sid_string()?;

        // Apply a fresh protected DACL directly to the opened handle rather
        // than through a replaceable pathname.
        let sddl = format!(
            "D:P(A;;FA;;;{user_sid})(A;;FA;;;{LOCAL_SYSTEM_SID})(A;;FA;;;{BUILTIN_ADMINISTRATORS_SID})"
        );
        let sddl_wide = wide_string(&sddl);
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: `sddl_wide` is null-terminated and descriptor points to
        // writable storage; successful output is freed by the guard.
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
                "converted private file security descriptor has no DACL",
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

    #[cfg(test)]
    pub(super) fn file_acl_is_private(path: &Path) -> io::Result<bool> {
        let user_sid = current_user_sid_string()?;
        let (descriptor_guard, dacl) = inspect_named_dacl(path)?;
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
        acl_is_private(dacl, &user_sid)
    }

    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(super) struct FileIdentity {
        pub(super) volume_serial: u32,
        pub(super) file_index: u64,
        pub(super) attributes: u32,
    }

    pub(super) fn file_identity(file: &File) -> io::Result<FileIdentity> {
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

    pub(super) fn apply_open_reparse_flag(options: &mut OpenOptions) {
        options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }

    pub(super) fn apply_private_create_access(options: &mut OpenOptions) {
        options
            .access_mode(GENERIC_WRITE | READ_CONTROL | WRITE_DAC)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }

    pub(super) fn is_reparse_point(metadata: &Metadata) -> bool {
        metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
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
fn temp_file_identity(file: &File) -> io::Result<TempFileIdentity> {
    use std::os::unix::fs::MetadataExt as _;

    let metadata = file.metadata()?;
    Ok(TempFileIdentity {
        dev: metadata.dev(),
        ino: metadata.ino(),
    })
}

#[cfg(windows)]
fn temp_file_identity(file: &File) -> io::Result<TempFileIdentity> {
    let identity = windows_security::file_identity(file)?;
    Ok(TempFileIdentity {
        volume_serial: identity.volume_serial,
        file_index: identity.file_index,
    })
}

#[cfg(not(any(unix, windows)))]
fn temp_file_identity(_file: &File) -> io::Result<TempFileIdentity> {
    Ok(TempFileIdentity {})
}

fn is_symlink_or_reparse(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        metadata.file_type().is_symlink() || windows_security::is_reparse_point(metadata)
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

fn create_new_temp_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;

        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    windows_security::apply_private_create_access(&mut options);

    options.open(path)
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
}

fn open_existing_temp_file_no_follow(path: &Path) -> io::Result<File> {
    let path_metadata = fs::symlink_metadata(path)?;
    if !path_metadata.file_type().is_file() || is_symlink_or_reparse(&path_metadata) {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "temporary xray path is not a regular file",
        ));
    }

    let mut options = OpenOptions::new();
    options.read(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;

        options.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    windows_security::apply_open_reparse_flag(&mut options);

    let file = match options.open(path) {
        Ok(file) => file,
        Err(err) if is_symlink_open_error(&err) => {
            return Err(io::Error::new(
                ErrorKind::InvalidData,
                "temporary xray path is a symlink",
            ));
        }
        Err(err) => return Err(err),
    };

    let handle_metadata = file.metadata()?;
    if !handle_metadata.file_type().is_file() || is_symlink_or_reparse(&handle_metadata) {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "opened temporary xray path is not a regular file",
        ));
    }
    if !path_matches_open_file(path, &file)? {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "temporary xray path changed while opening",
        ));
    }

    Ok(file)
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

fn remove_temp_file(path: &Path) {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => log::warn!("unable to remove temporary xray file: {err}"),
    }
}

fn remove_owned_open_temp_file(path: &Path, file: &File) {
    match path_matches_open_file(path, file) {
        Ok(true) => remove_temp_file(path),
        Ok(false) => {
            log::warn!("temporary xray file changed before removal; leaving it untouched");
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => log::warn!("unable to validate temporary xray file before removal: {err}"),
    }
}

fn remove_file_if_identity(path: &Path, expected: TempFileIdentity) {
    let file = match open_existing_temp_file_no_follow(path) {
        Ok(file) => file,
        Err(err) if err.kind() == ErrorKind::NotFound => return,
        Err(err) => {
            log::warn!(
                "unable to validate temporary xray path {} before removal: {err}",
                path.display()
            );
            return;
        }
    };
    match temp_file_identity(&file) {
        Ok(actual) if actual == expected => remove_temp_file(path),
        Ok(_) => {
            log::warn!(
                "temporary xray file {} changed before removal; leaving it untouched",
                path.display()
            );
        }
        Err(err) => {
            log::warn!(
                "unable to identify temporary xray path {} before removal: {err}",
                path.display()
            );
        }
    }
}

fn create_locked_private_temp_file(path: &Path) -> io::Result<File> {
    create_locked_private_temp_file_with_hook(path, || {})
}

fn create_locked_private_temp_file_with_hook<F: FnOnce()>(
    path: &Path,
    after_lock: F,
) -> io::Result<File> {
    let file = create_new_temp_file(path)?;
    if let Err(err) = file.try_lock() {
        let err = lock_error_to_io(err);
        if err.kind() != ErrorKind::WouldBlock {
            remove_owned_open_temp_file(path, &file);
        }
        drop(file);
        return Err(err);
    }

    after_lock();

    if let Err(err) = restrict_file_permissions(&file) {
        remove_owned_open_temp_file(path, &file);
        drop(file);
        return Err(err);
    }

    Ok(file)
}

fn create_private_temp_file(path: &Path) -> io::Result<File> {
    let file = create_new_temp_file(path)?;
    if let Err(err) = restrict_file_permissions(&file) {
        remove_owned_open_temp_file(path, &file);
        drop(file);
        return Err(err);
    }

    Ok(file)
}

struct TempArtifacts {
    config_path: PathBuf,
    lock_path: PathBuf,
    config_identity: TempFileIdentity,
    lock_identity: TempFileIdentity,
    armed: bool,
}

impl TempArtifacts {
    fn new(
        config_path: PathBuf,
        lock_path: PathBuf,
        config_identity: TempFileIdentity,
        lock_identity: TempFileIdentity,
    ) -> Self {
        Self {
            config_path,
            lock_path,
            config_identity,
            lock_identity,
            armed: true,
        }
    }

    fn disarm(&mut self) {
        self.armed = false;
    }
}

impl Drop for TempArtifacts {
    fn drop(&mut self) {
        if self.armed {
            remove_file_if_identity(&self.config_path, self.config_identity);
            remove_file_if_identity(&self.lock_path, self.lock_identity);
        }
    }
}

fn temp_paths(attempt: u32) -> (PathBuf, PathBuf) {
    let pid = process::id();
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_nanos());
    let stem = format!("{TEMP_CONFIG_PREFIX}{pid}-{nanos}-{attempt}");
    let dir = temp_dir();

    (
        dir.join(format!("{stem}.json")),
        dir.join(format!("{stem}.lock")),
    )
}

fn lock_error_to_io(err: TryLockError) -> io::Error {
    match err {
        TryLockError::WouldBlock => io::Error::new(
            ErrorKind::WouldBlock,
            "temporary config lock is already held",
        ),
        TryLockError::Error(err) => err,
    }
}

fn is_stale_temp_file(file: &File) -> bool {
    file.metadata()
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|modified| SystemTime::now().duration_since(modified).ok())
        .is_some_and(|age| age >= TEMP_CONFIG_STALE_AGE)
}

fn cleanup_stale_temp_files_in(dir: &Path) {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) => {
            log::warn!("unable to scan temporary directory for stale xray files: {err}");
            return;
        }
    };

    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };

        if !name.starts_with(TEMP_CONFIG_PREFIX) {
            continue;
        }

        let extension = path.extension();
        let is_lock = extension.is_some_and(|ext| ext.eq_ignore_ascii_case("lock"));
        let is_config = extension.is_some_and(|ext| ext.eq_ignore_ascii_case("json"));

        if is_config {
            let lock_path = path.with_extension("lock");
            if fs::symlink_metadata(&lock_path).is_ok() {
                // Paired locks are handled below; an active instance always
                // keeps its lock path present and locked.
                continue;
            }
            let config_file = match open_existing_temp_file_no_follow(&path) {
                Ok(file) => file,
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(err) => {
                    log::warn!("skipping unsafe orphaned temporary xray config path: {err}");
                    continue;
                }
            };
            if is_stale_temp_file(&config_file) {
                remove_owned_open_temp_file(&path, &config_file);
            }
            continue;
        }

        if !is_lock {
            continue;
        }

        let lock_file = match open_existing_temp_file_no_follow(&path) {
            Ok(file) => file,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => {
                log::warn!("skipping unsafe temporary xray lock path: {err}");
                continue;
            }
        };

        if !is_stale_temp_file(&lock_file) {
            // A freshly created lock may be between create_new and try_lock in
            // another process. Leave it alone during that window.
            continue;
        }

        match lock_file.try_lock() {
            Ok(()) => {
                let config_path = path.with_extension("json");
                // Keep the stale lock held while validating and removing both
                // artifacts so an active instance cannot reuse either path
                // during cleanup, and only remove paths that still match the
                // inspected file.
                remove_stale_config_file(&config_path);
                remove_owned_open_temp_file(&path, &lock_file);
                // `lock_file` is intentionally dropped only after both removals.
            }
            Err(TryLockError::WouldBlock) => {
                // The lock is held by a running daemon instance; leave its files intact.
            }
            Err(TryLockError::Error(err)) => {
                log::warn!("unable to inspect stale xray config lock: {err}");
            }
        }
    }
}

fn remove_stale_config_file(path: &Path) {
    match open_existing_temp_file_no_follow(path) {
        Ok(file) => remove_owned_open_temp_file(path, &file),
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => {
            log::warn!("skipping unsafe temporary xray config path: {err}");
        }
    }
}

pub fn cleanup_stale_temp_files() {
    cleanup_stale_temp_files_in(&temp_dir());
}

pub async fn shutdown_daemon() {
    let mut state = DAEMON_STATE.lock().await;

    if !matches!(&*state, DaemonState::Idle)
        && let Err(err) = state.stop_checked().await
    {
        log::error!("unable to stop xray during daemon shutdown: {err}");
    }
}

fn describe_exit(status: process::ExitStatus) -> String {
    match status.code() {
        Some(code) => format!("exit code {code}"),
        None => status.to_string(),
    }
}

async fn reap_failed_startup_process(process: &mut Child, wait_timeout: Duration) -> bool {
    if tokio_timeout(wait_timeout, process.wait()).await.is_ok() {
        return true;
    }

    log::warn!("timed out after {wait_timeout:?} waiting for xray startup failure process to exit");
    false
}

async fn terminate_process(process: &mut Child) -> Result<(), DaemonError> {
    match process.start_kill() {
        Ok(()) => {}
        Err(kill_err) => match process.try_wait() {
            Ok(Some(_)) => return Ok(()),
            Ok(None) => return Err(DaemonError::IoError(kill_err)),
            Err(wait_err) => {
                return Err(DaemonError::IoError(io::Error::other(format!(
                    "unable to terminate xray process ({kill_err}); status check also failed: {wait_err}"
                ))));
            }
        },
    }

    match process.wait().await {
        Ok(_) => Ok(()),
        Err(wait_err) => match process.try_wait() {
            Ok(Some(_)) => Ok(()),
            Ok(None) => Err(DaemonError::IoError(wait_err)),
            Err(status_err) => Err(DaemonError::IoError(io::Error::other(format!(
                "xray wait failed ({wait_err}); status recheck failed: {status_err}"
            )))),
        },
    }
}

trait ChildTerminator {
    fn terminate<'a>(
        &self,
        process: &'a mut Child,
    ) -> Pin<Box<dyn Future<Output = Result<(), DaemonError>> + Send + 'a>>;
}

struct RealTerminator;

impl ChildTerminator for RealTerminator {
    fn terminate<'a>(
        &self,
        process: &'a mut Child,
    ) -> Pin<Box<dyn Future<Output = Result<(), DaemonError>> + Send + 'a>> {
        Box::pin(terminate_process(process))
    }
}

fn spawn_xray_process(
    xray_path: &str,
    config_path: &Path,
    xray_location_asset: Option<&str>,
) -> Result<Child, DaemonError> {
    let mut command = ProcessCommand::new(xray_path);

    command
        .arg("run")
        .arg("-c")
        .arg(config_path)
        .kill_on_drop(true);

    if let Some(asset_path) = xray_location_asset {
        // Exact name used by Xray-core (`platform.AssetLocation`).
        command.env("xray.location.asset", asset_path);
    }

    command.spawn().map_err(DaemonError::from)
}

impl DaemonState {
    fn status(&mut self) -> IpcResponse {
        match self.refresh_exited() {
            Ok(_) => match self {
                DaemonState::Idle => IpcResponse::Stopped,
                DaemonState::Running(data) => IpcResponse::Running {
                    started_at: data.started_at,
                    pid: data.pid,
                    config_hash_b64: data.config_hash_b64.clone(),
                },
            },
            Err(err) => IpcResponse::Error(format!("unable to inspect xray process: {err}")),
        }
    }

    fn refresh_exited(&mut self) -> Result<bool, DaemonError> {
        let status = match self {
            DaemonState::Idle => return Ok(false),
            DaemonState::Running(data) => data.process.try_wait()?,
        };

        let Some(status) = status else {
            return Ok(false);
        };

        log::info!(
            "xray process exited independently ({})",
            describe_exit(status)
        );
        self.cleanup_stopped();
        Ok(true)
    }

    fn cleanup_stopped(&mut self) {
        let old_state = mem::replace(self, DaemonState::Idle);
        let DaemonState::Running(data) = old_state else {
            return;
        };

        let DaemonRunningData {
            process,
            config_path,
            lock_file,
            config_identity,
            ..
        } = *data;
        let lock_path = config_path.with_extension("lock");

        // The caller only invokes this after termination has been confirmed.
        // Remove artifacts while the temporary lock is still held, then release
        // the lock and drop the reaped child handle.
        drop(process);
        remove_file_if_identity(&config_path, config_identity);
        remove_owned_open_temp_file(&lock_path, &lock_file);
        drop(lock_file);
    }

    async fn stop(&mut self) -> IpcResponse {
        match self {
            DaemonState::Idle => IpcResponse::Stopped,
            DaemonState::Running(_) => {
                if let Err(err) = self.stop_checked().await {
                    return IpcResponse::Error(err.to_string());
                }

                self.status()
            }
        }
    }

    async fn start(
        &mut self,
        xray_path: &str,
        xray_config: &str,
        xray_location_asset: Option<&str>,
    ) -> IpcResponse {
        self.start_with(
            xray_config,
            |config_path| spawn_xray_process(xray_path, config_path, xray_location_asset),
            RealTerminator,
        )
        .await
    }

    async fn start_with<T, F>(
        &mut self,
        xray_config: &str,
        spawn_process: F,
        terminate: T,
    ) -> IpcResponse
    where
        F: FnOnce(&Path) -> Result<Child, DaemonError>,
        T: ChildTerminator,
    {
        if let Running { .. } = self
            && let Err(err) = self.stop_checked_using(terminate).await
        {
            return IpcResponse::Error(err.to_string());
        }

        if let Err(err) = self.start_checked_with(xray_config, spawn_process).await {
            return IpcResponse::Error(err.to_string());
        }

        self.status()
    }

    #[cfg(test)]
    async fn start_checked(
        &mut self,
        xray_path: &str,
        xray_config: &str,
        xray_location_asset: Option<&str>,
    ) -> Result<(), DaemonError> {
        self.start_checked_with(xray_config, |config_path| {
            spawn_xray_process(xray_path, config_path, xray_location_asset)
        })
        .await
    }

    async fn start_checked_with<F>(
        &mut self,
        xray_config: &str,
        spawn_process: F,
    ) -> Result<(), DaemonError>
    where
        F: FnOnce(&Path) -> Result<Child, DaemonError>,
    {
        self.start_checked_with_paths(xray_config, spawn_process, temp_paths)
            .await
    }

    async fn start_checked_with_paths<F, P>(
        &mut self,
        xray_config: &str,
        spawn_process: F,
        paths_for_attempt: P,
    ) -> Result<(), DaemonError>
    where
        F: FnOnce(&Path) -> Result<Child, DaemonError>,
        P: Fn(u32) -> (PathBuf, PathBuf),
    {
        let ser_bytes = xray_config.as_bytes();

        let config_hash = Sha256::digest(ser_bytes);
        let config_hash_b64 = B64_URL_SAFE_NO_PAD.encode(config_hash);

        for attempt in 0..32 {
            let (config_path, lock_path) = paths_for_attempt(attempt);

            let lock_file = match create_locked_private_temp_file(&lock_path) {
                Ok(file) => file,
                Err(err) if err.kind() == ErrorKind::AlreadyExists => continue,
                Err(err) => return Err(err.into()),
            };
            let lock_identity = match temp_file_identity(&lock_file) {
                Ok(identity) => identity,
                Err(err) => {
                    remove_owned_open_temp_file(&lock_path, &lock_file);
                    return Err(err.into());
                }
            };

            let config_file = match create_private_temp_file(&config_path) {
                Ok(file) => file,
                Err(err) => {
                    remove_owned_open_temp_file(&lock_path, &lock_file);
                    return Err(err.into());
                }
            };
            let config_identity = match temp_file_identity(&config_file) {
                Ok(identity) => identity,
                Err(err) => {
                    remove_owned_open_temp_file(&config_path, &config_file);
                    remove_owned_open_temp_file(&lock_path, &lock_file);
                    return Err(err.into());
                }
            };

            // Ownership of both paths is established only after the lock is
            // held and the config file was created exclusively.
            let mut cleanup = TempArtifacts::new(
                config_path.clone(),
                lock_path.clone(),
                config_identity,
                lock_identity,
            );

            {
                let mut config_file = config_file;
                config_file.write_all(ser_bytes)?;
                config_file.flush()?;
                config_file.sync_all()?;
            }

            let mut process = spawn_process(&config_path)?;

            let Some(pid) = process.id() else {
                let _ = process.start_kill();
                let _ = reap_failed_startup_process(&mut process, XRAY_STOP_TIMEOUT).await;
                drop(cleanup);
                return Err(DaemonError::ProcessIdError("unable to get process id"));
            };

            let mut early_exit = None;
            for check in 0..STARTUP_CHECK_ATTEMPTS {
                match process.try_wait() {
                    Ok(Some(status)) => {
                        early_exit = Some(status);
                        break;
                    }
                    Ok(None) => {}
                    Err(err) => {
                        let _ = process.start_kill();
                        let _ = reap_failed_startup_process(&mut process, XRAY_STOP_TIMEOUT).await;
                        drop(cleanup);
                        return Err(err.into());
                    }
                }

                if check + 1 < STARTUP_CHECK_ATTEMPTS {
                    sleep(STARTUP_CHECK_INTERVAL).await;
                }
            }

            if let Some(status) = early_exit {
                log::error!("xray exited during startup ({})", describe_exit(status));
                drop(process);
                drop(cleanup);
                return Err(DaemonError::IoError(io::Error::other(format!(
                    "xray exited during startup ({})",
                    describe_exit(status)
                ))));
            }

            let started_at = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map_or(0, |duration| duration.as_secs());

            *self = DaemonState::Running(Box::new(DaemonRunningData {
                process,
                pid,
                started_at,
                config_hash_b64,
                config_path,
                lock_file,
                config_identity,
            }));
            cleanup.disarm();

            return Ok(());
        }

        Err(DaemonError::IoError(io::Error::new(
            ErrorKind::AlreadyExists,
            "unable to allocate unique temporary xray config path",
        )))
    }

    async fn stop_checked(&mut self) -> Result<(), DaemonError> {
        self.stop_checked_using(RealTerminator).await
    }

    async fn stop_checked_using<T>(&mut self, terminate: T) -> Result<(), DaemonError>
    where
        T: ChildTerminator,
    {
        self.stop_checked_using_with_timeout(terminate, XRAY_STOP_TIMEOUT)
            .await
    }

    async fn stop_checked_using_with_timeout<T>(
        &mut self,
        terminate: T,
        stop_timeout: Duration,
    ) -> Result<(), DaemonError>
    where
        T: ChildTerminator,
    {
        let initial_status = match self {
            DaemonState::Idle => {
                return Err(DaemonError::StateError("trying to stop idle daemon"));
            }
            DaemonState::Running(data) => data.process.try_wait()?,
        };

        if let Some(status) = initial_status {
            log::info!("xray had already exited ({})", describe_exit(status));
            self.cleanup_stopped();
            return Ok(());
        }

        if let DaemonState::Running(data) = self {
            let Ok(result) =
                tokio_timeout(stop_timeout, terminate.terminate(&mut data.process)).await
            else {
                let status = data.process.try_wait()?;
                let Some(status) = status else {
                    return Err(DaemonError::IoError(io::Error::new(
                        ErrorKind::TimedOut,
                        format!(
                            "timed out after {stop_timeout:?} waiting for xray process to terminate"
                        ),
                    )));
                };
                log::info!("xray stopped ({})", describe_exit(status));
                self.cleanup_stopped();
                return Ok(());
            };
            result?;
        }

        let final_status = match self {
            DaemonState::Idle => return Ok(()),
            DaemonState::Running(data) => data.process.try_wait()?,
        };

        let Some(status) = final_status else {
            return Err(DaemonError::StateError(
                "xray process termination could not be confirmed",
            ));
        };

        log::info!("xray stopped ({})", describe_exit(status));
        self.cleanup_stopped();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    #[cfg(windows)]
    use std::os::windows::fs::symlink_file;
    use std::{
        env,
        process::Stdio,
        sync::{Arc, Mutex},
        thread,
        time::{Duration, Instant},
    };

    use tokio::{sync::Mutex as AsyncMutex, time::timeout};

    use super::*;

    // Tests that create real temporary Xray files share the OS temporary
    // directory, so serialize them to keep snapshots deterministic.
    static TEST_TEMP_GUARD: AsyncMutex<()> = AsyncMutex::const_new(());

    const HELPER_MODE_ENV: &str = "BATTAT_DAEMON_TEST_CHILD_MODE";
    const HELPER_READY_ENV: &str = "BATTAT_DAEMON_TEST_CHILD_READY";
    const HELPER_TRIGGER_ENV: &str = "BATTAT_DAEMON_TEST_CHILD_TRIGGER";
    const HELPER_MODE_EXIT_IMMEDIATELY: &str = "exit-immediately";
    const HELPER_MODE_EXIT_NONZERO: &str = "exit-nonzero";
    const HELPER_MODE_WAIT_TRIGGER: &str = "wait-trigger";
    const HELPER_MODE_SLEEP: &str = "sleep";

    struct FailingTerminator(&'static str);

    impl ChildTerminator for FailingTerminator {
        fn terminate<'a>(
            &self,
            _process: &'a mut Child,
        ) -> Pin<Box<dyn Future<Output = Result<(), DaemonError>> + Send + 'a>> {
            let message = self.0;
            Box::pin(async move { Err(DaemonError::IoError(io::Error::other(message))) })
        }
    }

    struct SlowTerminator(Duration);

    impl ChildTerminator for SlowTerminator {
        fn terminate<'a>(
            &self,
            _process: &'a mut Child,
        ) -> Pin<Box<dyn Future<Output = Result<(), DaemonError>> + Send + 'a>> {
            let delay = self.0;
            Box::pin(async move {
                sleep(delay).await;
                Ok(())
            })
        }
    }

    fn unique_test_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let dir = temp_dir().join(format!("battat-daemon-test-{}-{nanos}", process::id()));
        fs::create_dir_all(&dir).expect("create test temp dir");
        dir
    }

    fn set_old_mtime(path: &Path, age: Duration) {
        let file = OpenOptions::new()
            .write(true)
            .open(path)
            .expect("open test file to set mtime");
        file.set_times(fs::FileTimes::new().set_modified(SystemTime::now() - age))
            .expect("set old test file mtime");
    }

    fn spawn_helper_child(mode: &str, ready: Option<&Path>, trigger: Option<&Path>) -> Child {
        let helper = env::current_exe().expect("test executable path");
        let mut command = ProcessCommand::new(helper);

        command
            .args([
                "--exact",
                "handlers::tests::helper_child_process",
                "--nocapture",
            ])
            .env(HELPER_MODE_ENV, mode)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);

        if let Some(ready) = ready {
            command.env(HELPER_READY_ENV, ready);
        }
        if let Some(trigger) = trigger {
            command.env(HELPER_TRIGGER_ENV, trigger);
        }

        command.spawn().expect("spawn helper child process")
    }

    #[test]
    fn helper_child_process() {
        let Ok(mode) = env::var(HELPER_MODE_ENV) else {
            return;
        };

        match mode.as_str() {
            HELPER_MODE_EXIT_IMMEDIATELY => process::exit(9),
            HELPER_MODE_EXIT_NONZERO => process::exit(7),
            HELPER_MODE_WAIT_TRIGGER => {
                if let Some(ready) = env::var_os(HELPER_READY_ENV) {
                    fs::write(ready, b"ready").expect("write helper ready marker");
                }
                let trigger = env::var_os(HELPER_TRIGGER_ENV)
                    .expect("helper trigger path should be configured");
                let started = Instant::now();
                while !Path::new(&trigger).exists() {
                    assert!(
                        started.elapsed() < Duration::from_secs(5),
                        "helper trigger was not created"
                    );
                    thread::sleep(Duration::from_millis(10));
                }
                process::exit(3);
            }
            HELPER_MODE_SLEEP => {
                if let Some(ready) = env::var_os(HELPER_READY_ENV) {
                    fs::write(ready, b"ready").expect("write helper ready marker");
                }
                thread::sleep(Duration::from_secs(30));
            }
            _ => process::exit(4),
        }
    }

    async fn wait_for_path(path: &Path) {
        timeout(Duration::from_secs(3), async {
            while !path.exists() {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("helper marker was not created");
    }

    fn running_state_with_child(child: Child, dir: &Path) -> (DaemonState, PathBuf, PathBuf) {
        let config_path = dir.join("battat-daemon-xray-test.json");
        let lock_path = config_path.with_extension("lock");
        let lock_file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&lock_path)
            .expect("create test lock file");
        lock_file.try_lock().expect("lock test lock file");
        fs::write(&config_path, b"secret config").expect("write test config");
        let config_identity = temp_file_identity(
            &OpenOptions::new()
                .read(true)
                .open(&config_path)
                .expect("open test config"),
        )
        .expect("identify test config");
        let pid = child.id().expect("helper child should have a pid");

        (
            DaemonState::Running(Box::new(DaemonRunningData {
                process: child,
                pid,
                started_at: 1,
                config_hash_b64: "test-hash".to_string(),
                config_path: config_path.clone(),
                lock_file,
                config_identity,
            })),
            config_path,
            lock_path,
        )
    }

    async fn wait_for_stopped_status(state: &mut DaemonState) -> IpcResponse {
        timeout(Duration::from_secs(3), async {
            loop {
                match state.status() {
                    IpcResponse::Running { .. } => {
                        sleep(Duration::from_millis(10)).await;
                    }
                    response => return response,
                }
            }
        })
        .await
        .expect("process exit was not reflected in Ping status")
    }

    #[test]
    fn command_summary_does_not_include_config_or_path() {
        let summary = command_summary(&IpcCommand::Start {
            xray_path: "secret-path".to_string(),
            xray_config_json: r#"{"uuid":"super-secret-uuid","password":"super-secret-password"}"#
                .to_string(),
            xray_location_asset: None,
        });

        assert!(summary.starts_with("Start"));
        assert!(!summary.contains("super-secret"));
        assert!(!summary.contains("secret-path"));
    }

    #[test]
    fn cleanup_removes_stale_files_and_keeps_active_lock() {
        let dir = unique_test_dir();
        let stale_lock = dir.join("battat-daemon-xray-1-1-0.lock");
        let stale_config = dir.join("battat-daemon-xray-1-1-0.json");
        let active_lock = dir.join("battat-daemon-xray-2-2-0.lock");
        let active_config = dir.join("battat-daemon-xray-2-2-0.json");
        let unrelated = dir.join("config.toml");

        fs::write(&stale_lock, b"").expect("write stale lock");
        fs::write(&stale_config, b"secret").expect("write stale config");
        fs::write(&unrelated, b"settings").expect("write unrelated file");
        set_old_mtime(&stale_lock, TEMP_CONFIG_STALE_AGE + Duration::from_mins(1));

        let active_file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&active_lock)
            .expect("create active lock");
        active_file.try_lock().expect("lock active file");
        fs::write(&active_config, b"active secret").expect("write active config");
        set_old_mtime(&active_lock, TEMP_CONFIG_STALE_AGE + Duration::from_mins(1));

        cleanup_stale_temp_files_in(&dir);

        assert!(!stale_lock.exists());
        assert!(!stale_config.exists());
        assert!(active_lock.exists());
        assert!(active_config.exists());
        assert!(unrelated.exists());

        drop(active_file);
        cleanup_stale_temp_files_in(&dir);
        assert!(!active_lock.exists());
        assert!(!active_config.exists());
        assert!(unrelated.exists());

        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }

    #[test]
    fn cleanup_rejects_unsafe_lock_and_config_paths_without_following_links() {
        let dir = unique_test_dir();
        let victim_lock_target = dir.join("victim-lock-target.dat");
        fs::write(&victim_lock_target, b"victim lock target").expect("write lock target");
        let symlink_lock = dir.join("battat-daemon-xray-1-1-0.lock");

        #[cfg(unix)]
        symlink(&victim_lock_target, &symlink_lock).expect("create symlink lock path");
        #[cfg(windows)]
        {
            match symlink_file(&victim_lock_target, &symlink_lock) {
                Ok(()) => {}
                Err(err)
                    if err.kind() == ErrorKind::PermissionDenied
                        || err.raw_os_error() == Some(1314) =>
                {
                    fs::remove_dir_all(&dir).expect("remove test temp dir");
                    return;
                }
                Err(err) => panic!("unable to create Windows symlink test setup: {err}"),
            }
        }

        cleanup_stale_temp_files_in(&dir);
        assert_eq!(
            fs::read(&victim_lock_target).expect("read lock target"),
            b"victim lock target"
        );
        assert!(
            fs::symlink_metadata(&symlink_lock)
                .expect("symlink lock metadata")
                .file_type()
                .is_symlink(),
            "cleanup must leave a symlink lock path untouched"
        );

        let victim_config_target = dir.join("victim-config-target.dat");
        fs::write(&victim_config_target, b"victim config target").expect("write config target");
        let stale_lock = dir.join("battat-daemon-xray-2-2-0.lock");
        let symlink_config = dir.join("battat-daemon-xray-2-2-0.json");
        fs::write(&stale_lock, b"").expect("write stale lock");
        set_old_mtime(&stale_lock, TEMP_CONFIG_STALE_AGE + Duration::from_mins(1));

        #[cfg(unix)]
        symlink(&victim_config_target, &symlink_config).expect("create symlink config path");
        #[cfg(windows)]
        symlink_file(&victim_config_target, &symlink_config).expect("create symlink config path");

        cleanup_stale_temp_files_in(&dir);
        assert_eq!(
            fs::read(&victim_config_target).expect("read config target"),
            b"victim config target"
        );
        assert!(
            fs::symlink_metadata(&symlink_config)
                .expect("symlink config metadata")
                .file_type()
                .is_symlink(),
            "cleanup must leave a symlink config path untouched"
        );
        assert!(
            !stale_lock.exists(),
            "unlocked stale lock file should still be removed"
        );

        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }

    #[test]
    fn active_lock_is_preserved_before_permission_configuration() {
        let dir = unique_test_dir();
        let lock_path = dir.join("battat-daemon-xray-3-3-0.lock");
        let config_path = lock_path.with_extension("json");
        fs::write(&config_path, b"pending secret").expect("write pending config");
        set_old_mtime(&config_path, TEMP_CONFIG_STALE_AGE + Duration::from_mins(1));

        let hook_dir = dir.clone();
        let hook_lock = lock_path.clone();
        let hook_config = config_path.clone();
        let lock_file = create_locked_private_temp_file_with_hook(&lock_path, move || {
            set_old_mtime(&hook_lock, TEMP_CONFIG_STALE_AGE + Duration::from_mins(1));
            cleanup_stale_temp_files_in(&hook_dir);
            assert!(
                hook_lock.exists(),
                "active lock must survive cleanup before permissions are applied"
            );
            assert_eq!(
                fs::read(&hook_config).expect("read pending config"),
                b"pending secret",
                "config paired with active lock must survive cleanup"
            );
        })
        .expect("create locked private lock file");

        let second_lock = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&lock_path)
            .expect("open second lock handle");
        assert!(
            matches!(second_lock.try_lock(), Err(TryLockError::WouldBlock)),
            "newly created lock must be held before permission configuration"
        );

        drop(lock_file);
        set_old_mtime(&lock_path, TEMP_CONFIG_STALE_AGE + Duration::from_mins(1));
        cleanup_stale_temp_files_in(&dir);
        assert!(!lock_path.exists());
        assert!(!config_path.exists());

        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }

    #[test]
    fn cleanup_removes_old_orphan_configs_but_preserves_recent_and_paired_ones() {
        let dir = unique_test_dir();
        let stale_orphan = dir.join("battat-daemon-xray-10-10-0.json");
        let recent_orphan = dir.join("battat-daemon-xray-11-11-0.json");
        let paired_lock = dir.join("battat-daemon-xray-12-12-0.lock");
        let paired_config = paired_lock.with_extension("json");

        fs::write(&stale_orphan, b"stale secret").expect("write stale orphan config");
        set_old_mtime(
            &stale_orphan,
            TEMP_CONFIG_STALE_AGE + Duration::from_mins(1),
        );
        fs::write(&recent_orphan, b"recent secret").expect("write recent orphan config");
        fs::write(&paired_lock, b"").expect("write paired lock");
        set_old_mtime(&paired_lock, TEMP_CONFIG_STALE_AGE + Duration::from_mins(1));
        fs::write(&paired_config, b"paired secret").expect("write paired config");

        cleanup_stale_temp_files_in(&dir);

        assert!(
            !stale_orphan.exists(),
            "old orphaned config without a lock should be removed"
        );
        assert!(
            recent_orphan.exists(),
            "recent orphaned config must be preserved during potential creation"
        );
        assert!(
            !paired_lock.exists() && !paired_config.exists(),
            "old unlocked lock and paired config should be removed together"
        );

        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }

    #[test]
    fn identity_validated_cleanup_preserves_replacement_files() {
        let dir = unique_test_dir();
        let config_path = dir.join("battat-daemon-xray-20-20-0.json");
        let lock_path = config_path.with_extension("lock");

        let lock_file = create_locked_private_temp_file(&lock_path).expect("create lock file");
        let config_file = create_private_temp_file(&config_path).expect("create config file");
        let lock_identity = temp_file_identity(&lock_file).expect("identify lock");
        let config_identity = temp_file_identity(&config_file).expect("identify config");
        drop(config_file);

        // Replace the config path with a different file after its identity was
        // recorded; cleanup must not delete a path now owned by someone else.
        let original_path = dir.join("original-config");
        fs::rename(&config_path, &original_path).expect("move original config");
        fs::write(&config_path, b"replacement secret").expect("write replacement config");

        let cleanup = TempArtifacts::new(
            config_path.clone(),
            lock_path.clone(),
            config_identity,
            lock_identity,
        );
        drop(cleanup);

        assert_eq!(
            fs::read(&config_path).expect("read replacement config"),
            b"replacement secret"
        );
        assert!(
            !lock_path.exists(),
            "owned lock file should still be removed by identity-validated cleanup"
        );
        drop(lock_file);
        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }

    #[cfg(windows)]
    #[test]
    fn windows_private_temp_file_has_protected_private_acl() {
        let dir = unique_test_dir();
        let lock_path = dir.join("battat-daemon-xray-acl.lock");
        let config_path = dir.join("battat-daemon-xray-acl.json");
        let lock_file =
            create_locked_private_temp_file(&lock_path).expect("create private lock file");
        let config_file =
            create_private_temp_file(&config_path).expect("create private config file");

        assert!(
            windows_security::file_acl_is_private(&lock_path)
                .expect("inspect private temporary file ACL"),
            "temporary lock file must have a protected per-user DACL"
        );
        assert!(
            windows_security::file_acl_is_private(&config_path)
                .expect("inspect private config file ACL"),
            "temporary config file must have a protected per-user DACL"
        );

        drop(config_file);
        drop(lock_file);
        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }

    #[tokio::test]
    async fn existing_lock_conflict_preserves_existing_owner_files() {
        let dir = unique_test_dir();
        let existing_lock_path = dir.join("battat-daemon-xray-existing-0.lock");
        let existing_config_path = existing_lock_path.with_extension("json");
        let new_lock_path = dir.join("battat-daemon-xray-new-1.lock");
        let new_config_path = new_lock_path.with_extension("json");

        fs::write(&existing_lock_path, b"").expect("write existing lock");
        fs::write(&existing_config_path, b"existing secret").expect("write existing config");
        let existing_lock = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&existing_lock_path)
            .expect("open existing lock");
        existing_lock
            .try_lock()
            .expect("hold existing lock as another owner");

        let path_lock = existing_lock_path.clone();
        let path_config = existing_config_path.clone();
        let new_lock = new_lock_path.clone();
        let new_config = new_config_path.clone();
        let mut state = DaemonState::Idle;
        let result = state
            .start_checked_with_paths(
                r#"{"secret":"value"}"#,
                |_config_path| Ok(spawn_helper_child(HELPER_MODE_SLEEP, None, None)),
                move |attempt| {
                    if attempt == 0 {
                        (path_config.clone(), path_lock.clone())
                    } else {
                        (new_config.clone(), new_lock.clone())
                    }
                },
            )
            .await;

        assert!(
            result.is_ok(),
            "start should retry a lock conflict: {result:?}"
        );
        assert_eq!(
            fs::read(&existing_config_path).expect("read existing config"),
            b"existing secret"
        );
        assert!(existing_lock_path.exists());
        assert!(
            matches!(existing_lock.try_lock(), Err(TryLockError::WouldBlock)),
            "existing lock ownership must remain with its original process"
        );
        assert!(new_config_path.exists());
        assert!(new_lock_path.exists());

        assert_eq!(state.stop().await, IpcResponse::Stopped);
        assert!(matches!(state, DaemonState::Idle));
        assert!(!new_config_path.exists());
        assert!(!new_lock_path.exists());
        assert_eq!(
            fs::read(&existing_config_path).expect("read existing config after stop"),
            b"existing secret"
        );
        assert!(existing_lock_path.exists());

        drop(existing_lock);
        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }

    #[tokio::test]
    async fn startup_failure_reap_is_bounded_when_child_does_not_exit() {
        let mut child = spawn_helper_child(HELPER_MODE_SLEEP, None, None);
        let started = Instant::now();

        let reaped = reap_failed_startup_process(&mut child, Duration::from_millis(50)).await;

        assert!(
            !reaped,
            "still-running child should not be reported as reaped"
        );
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "startup failure cleanup must not wait unboundedly"
        );

        let _ = child.start_kill();
        let _ = child.wait().await;
    }

    #[tokio::test]
    async fn stop_timeout_preserves_running_state_until_retry_succeeds() {
        let dir = unique_test_dir();
        let ready = dir.join("ready");
        let child = spawn_helper_child(HELPER_MODE_SLEEP, Some(&ready), None);
        wait_for_path(&ready).await;
        let (mut state, config_path, lock_path) = running_state_with_child(child, &dir);

        let error = state
            .stop_checked_using_with_timeout(
                SlowTerminator(Duration::from_secs(5)),
                Duration::from_millis(50),
            )
            .await
            .unwrap_err();

        match error {
            DaemonError::IoError(ref io_err) => assert_eq!(io_err.kind(), ErrorKind::TimedOut),
            other => panic!("expected timeout error, got {other:?}"),
        }
        assert!(
            matches!(state, DaemonState::Running(_)),
            "timed-out stop must preserve Running state and child handle"
        );
        assert!(
            matches!(state.status(), IpcResponse::Running { .. }),
            "timed-out stop must keep reporting the running child"
        );
        assert!(config_path.exists());
        assert!(lock_path.exists());

        assert_eq!(state.stop().await, IpcResponse::Stopped);
        assert!(matches!(state, DaemonState::Idle));
        assert!(!config_path.exists());
        assert!(!lock_path.exists());

        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }

    #[tokio::test]
    async fn failed_start_removes_temporary_files() {
        let _guard = TEST_TEMP_GUARD.lock().await;
        let before: Vec<_> = fs::read_dir(temp_dir())
            .expect("read temp dir")
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                name.to_str()
                    .filter(|name| name.starts_with(TEMP_CONFIG_PREFIX))
                    .map(str::to_string)
            })
            .collect();

        let mut state = DaemonState::Idle;
        let result = state
            .start_checked(
                "battat-definitely-missing-xray-binary",
                r#"{"secret":"value"}"#,
                None,
            )
            .await;

        assert!(result.is_err());

        let after: Vec<_> = fs::read_dir(temp_dir())
            .expect("read temp dir")
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                name.to_str()
                    .filter(|name| name.starts_with(TEMP_CONFIG_PREFIX))
                    .map(str::to_string)
                    .filter(|name| !before.contains(name))
            })
            .collect();

        assert!(
            after.is_empty(),
            "temporary files were left behind: {after:?}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn private_temp_file_has_owner_only_permissions() {
        let dir = unique_test_dir();
        let path = dir.join("private.json");

        let mut file = create_private_temp_file(&path).expect("create private file");
        file.write_all(b"secret").expect("write secret");
        drop(file);

        let mode = fs::metadata(&path)
            .expect("read metadata")
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o600);

        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }

    #[tokio::test]
    async fn shutdown_stops_child_and_removes_temp_files() {
        let dir = unique_test_dir();
        let config_path = dir.join("battat-daemon-xray-1-1-0.json");
        let lock_path = config_path.with_extension("lock");

        let lock_file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&lock_path)
            .expect("create temp lock");
        lock_file.try_lock().expect("lock temp lock file");
        fs::write(&config_path, b"secret").expect("write temp config");
        let config_identity = temp_file_identity(
            &OpenOptions::new()
                .read(true)
                .open(&config_path)
                .expect("open temp config"),
        )
        .expect("identify temp config");

        #[cfg(windows)]
        let mut command = {
            let mut command = ProcessCommand::new("ping");
            command.args(["-n", "30", "127.0.0.1"]);
            command
        };
        #[cfg(not(windows))]
        let mut command = {
            let mut command = ProcessCommand::new("sleep");
            command.arg("30");
            command
        };

        command.kill_on_drop(true);
        let process = command.spawn().expect("spawn dummy child");
        let pid = process.id().expect("child should have a pid");

        *DAEMON_STATE.lock().await = DaemonState::Running(Box::new(DaemonRunningData {
            process,
            pid,
            started_at: 1,
            config_hash_b64: "test-hash".to_string(),
            config_path: config_path.clone(),
            lock_file,
            config_identity,
        }));

        shutdown_daemon().await;

        assert!(matches!(&*DAEMON_STATE.lock().await, DaemonState::Idle));
        assert!(!config_path.exists());
        assert!(!lock_path.exists());

        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }

    #[tokio::test]
    async fn independent_nonzero_exit_is_reported_as_stopped_and_cleans_resources() {
        let dir = unique_test_dir();
        let child = spawn_helper_child(HELPER_MODE_EXIT_NONZERO, None, None);
        let (mut state, config_path, lock_path) = running_state_with_child(child, &dir);

        let response = wait_for_stopped_status(&mut state).await;

        assert_eq!(response, IpcResponse::Stopped);
        assert!(matches!(state, DaemonState::Idle));
        assert!(!config_path.exists());
        assert!(!lock_path.exists());

        let repeated = state.stop().await;
        assert_eq!(repeated, IpcResponse::Stopped);

        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }

    #[tokio::test]
    async fn independent_exit_is_reaped_by_ping_and_repeated_stop_is_idempotent() {
        let dir = unique_test_dir();
        let ready = dir.join("ready");
        let trigger = dir.join("trigger");
        let child = spawn_helper_child(HELPER_MODE_WAIT_TRIGGER, Some(&ready), Some(&trigger));
        wait_for_path(&ready).await;
        let (mut state, config_path, lock_path) = running_state_with_child(child, &dir);

        fs::write(&trigger, b"exit").expect("trigger helper exit");
        let response = wait_for_stopped_status(&mut state).await;

        assert_eq!(response, IpcResponse::Stopped);
        assert!(matches!(state, DaemonState::Idle));
        assert!(!config_path.exists());
        assert!(!lock_path.exists());

        assert_eq!(state.stop().await, IpcResponse::Stopped);
        assert_eq!(state.stop().await, IpcResponse::Stopped);
        assert!(matches!(state, DaemonState::Idle));

        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }

    #[tokio::test]
    async fn failed_termination_preserves_running_state_and_files_until_retry() {
        let dir = unique_test_dir();
        let ready = dir.join("ready");
        let child = spawn_helper_child(HELPER_MODE_SLEEP, Some(&ready), None);
        wait_for_path(&ready).await;
        let (mut state, config_path, lock_path) = running_state_with_child(child, &dir);

        let error = state
            .stop_checked_using(FailingTerminator("simulated termination failure"))
            .await
            .unwrap_err();

        assert!(error.to_string().contains("simulated termination failure"));
        assert!(matches!(state, DaemonState::Running(_)));
        assert!(
            matches!(state.status(), IpcResponse::Running { .. }),
            "daemon must still be able to report the running child"
        );
        assert!(config_path.exists());
        assert!(lock_path.exists());

        assert_eq!(state.stop().await, IpcResponse::Stopped);
        assert!(matches!(state, DaemonState::Idle));
        assert!(!config_path.exists());
        assert!(!lock_path.exists());

        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }

    #[tokio::test]
    async fn failed_stop_prevents_starting_a_new_process_over_previous_one() {
        let dir = unique_test_dir();
        let ready = dir.join("ready");
        let child = spawn_helper_child(HELPER_MODE_SLEEP, Some(&ready), None);
        wait_for_path(&ready).await;
        let (mut state, config_path, lock_path) = running_state_with_child(child, &dir);
        let original_pid = match &state {
            DaemonState::Running(data) => data.pid,
            DaemonState::Idle => panic!("test state should be running"),
        };

        let response = state
            .start_with(
                r#"{"replacement":true}"#,
                |_config_path| panic!("new process must not spawn when old stop fails"),
                FailingTerminator("simulated stop failure"),
            )
            .await;

        match response {
            IpcResponse::Error(message) => {
                assert!(message.contains("simulated stop failure"));
            }
            other => panic!("expected start error, got {other:?}"),
        }
        match &state {
            DaemonState::Running(data) => assert_eq!(data.pid, original_pid),
            DaemonState::Idle => panic!("failed stop must not discard the running child"),
        }
        assert!(config_path.exists());
        assert!(lock_path.exists());

        assert_eq!(state.stop().await, IpcResponse::Stopped);
        assert!(!config_path.exists());
        assert!(!lock_path.exists());

        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }

    #[tokio::test]
    async fn immediate_startup_exit_returns_error_and_removes_temporary_files() {
        let _guard = TEST_TEMP_GUARD.lock().await;
        let captured_path = Arc::new(Mutex::new(None));
        let captured = Arc::clone(&captured_path);
        let mut state = DaemonState::Idle;

        let response = timeout(
            Duration::from_secs(3),
            state.start_with(
                r#"{"secret":"value"}"#,
                move |config_path| {
                    *captured.lock().expect("capture lock") = Some(config_path.to_path_buf());
                    Ok(spawn_helper_child(HELPER_MODE_EXIT_IMMEDIATELY, None, None))
                },
                RealTerminator,
            ),
        )
        .await
        .expect("startup check should complete promptly");

        match response {
            IpcResponse::Error(message) => {
                assert!(message.contains("exited during startup"));
                assert!(message.contains("exit code 9"));
            }
            other => panic!("expected startup error, got {other:?}"),
        }
        assert!(matches!(state, DaemonState::Idle));

        let config_path = captured_path
            .lock()
            .expect("capture lock")
            .clone()
            .expect("spawner should receive config path");
        let lock_path = config_path.with_extension("lock");
        assert!(!config_path.exists());
        assert!(!lock_path.exists());
    }

    #[tokio::test]
    async fn successful_startup_keeps_resources_until_confirmed_stop() {
        let _guard = TEST_TEMP_GUARD.lock().await;
        let dir = unique_test_dir();
        let ready = dir.join("ready");
        let captured_path = Arc::new(Mutex::new(None));
        let captured = Arc::clone(&captured_path);
        let mut state = DaemonState::Idle;

        let response = timeout(
            Duration::from_secs(3),
            state.start_with(
                r#"{"secret":"value"}"#,
                move |config_path| {
                    *captured.lock().expect("capture lock") = Some(config_path.to_path_buf());
                    Ok(spawn_helper_child(HELPER_MODE_SLEEP, Some(&ready), None))
                },
                RealTerminator,
            ),
        )
        .await
        .expect("startup check should complete promptly");

        assert!(
            matches!(response, IpcResponse::Running { .. }),
            "start should report running: {response:?}"
        );
        let config_path = captured_path
            .lock()
            .expect("capture lock")
            .clone()
            .expect("spawner should receive config path");
        let lock_path = config_path.with_extension("lock");
        assert!(config_path.exists());
        assert!(lock_path.exists());

        assert_eq!(state.stop().await, IpcResponse::Stopped);
        assert!(matches!(state, DaemonState::Idle));
        assert!(!config_path.exists());
        assert!(!lock_path.exists());

        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }

    #[tokio::test]
    async fn repeated_start_stop_and_restart_cycles_clean_each_child() {
        let _guard = TEST_TEMP_GUARD.lock().await;
        let mut state = DaemonState::Idle;
        let mut paths = Vec::new();
        let mut pids = Vec::new();
        let foreign_nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let foreign_lock_path = temp_dir().join(format!(
            "{TEMP_CONFIG_PREFIX}foreign-{}-{foreign_nanos}.lock",
            process::id()
        ));
        let foreign_config_path = foreign_lock_path.with_extension("json");
        fs::write(&foreign_lock_path, b"").expect("write foreign lock");
        fs::write(&foreign_config_path, b"foreign secret").expect("write foreign config");
        let foreign_lock = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&foreign_lock_path)
            .expect("open foreign lock");
        foreign_lock
            .try_lock()
            .expect("hold foreign lock as another owner");

        for cycle in 0..2 {
            let dir = unique_test_dir();
            let ready = dir.join("ready");
            let captured_path = Arc::new(Mutex::new(None));
            let captured = Arc::clone(&captured_path);

            let response = timeout(
                Duration::from_secs(3),
                state.start_with(
                    r#"{"secret":"cycle"}"#,
                    move |config_path| {
                        *captured.lock().expect("capture lock") = Some(config_path.to_path_buf());
                        Ok(spawn_helper_child(HELPER_MODE_SLEEP, Some(&ready), None))
                    },
                    RealTerminator,
                ),
            )
            .await
            .expect("startup check should complete promptly");
            let config_path = captured_path
                .lock()
                .expect("capture lock")
                .clone()
                .expect("spawner should receive config path");
            let lock_path = config_path.with_extension("lock");
            match response {
                IpcResponse::Running { pid, .. } => {
                    pids.push(pid);
                    assert_eq!(
                        pid,
                        match &state {
                            DaemonState::Running(data) => data.pid,
                            DaemonState::Idle => panic!("start should leave daemon running"),
                        }
                    );
                }
                other => panic!("cycle {cycle}: expected running response, got {other:?}"),
            }
            assert!(config_path.exists());
            assert!(lock_path.exists());
            paths.push((config_path, lock_path));

            assert_eq!(state.stop().await, IpcResponse::Stopped);
            assert!(matches!(state, DaemonState::Idle));
            assert!(!paths.last().expect("recorded paths").0.exists());
            assert!(!paths.last().expect("recorded paths").1.exists());

            fs::remove_dir_all(&dir).expect("remove test temp dir");
        }

        assert_eq!(paths.len(), 2);
        assert_eq!(pids.len(), 2);
        assert_eq!(
            fs::read(&foreign_config_path).expect("read foreign config"),
            b"foreign secret"
        );
        assert!(foreign_lock_path.exists());
        assert!(
            matches!(foreign_lock.try_lock(), Err(TryLockError::WouldBlock)),
            "repeated cycles must not release or delete another owner's lock"
        );

        drop(foreign_lock);
        fs::remove_file(&foreign_config_path).expect("remove foreign config");
        fs::remove_file(&foreign_lock_path).expect("remove foreign lock");
    }

    #[tokio::test]
    async fn start_while_running_replaces_child_and_cleans_previous_files() {
        let _guard = TEST_TEMP_GUARD.lock().await;
        let dir = unique_test_dir();
        let ready_one = dir.join("ready-one");
        let ready_two = dir.join("ready-two");
        let captured_one = Arc::new(Mutex::new(None));
        let first_capture = Arc::clone(&captured_one);
        let mut state = DaemonState::Idle;

        let first_response = timeout(
            Duration::from_secs(3),
            state.start_with(
                r#"{"secret":"one"}"#,
                move |config_path| {
                    *first_capture.lock().expect("capture lock") = Some(config_path.to_path_buf());
                    Ok(spawn_helper_child(
                        HELPER_MODE_SLEEP,
                        Some(&ready_one),
                        None,
                    ))
                },
                RealTerminator,
            ),
        )
        .await
        .expect("first startup check should complete promptly");
        assert!(matches!(first_response, IpcResponse::Running { .. }));
        let first_config = captured_one
            .lock()
            .expect("capture lock")
            .clone()
            .expect("first spawner should receive config path");
        let first_lock = first_config.with_extension("lock");

        let captured_two = Arc::new(Mutex::new(None));
        let second_capture = Arc::clone(&captured_two);
        let second_response = timeout(
            Duration::from_secs(3),
            state.start_with(
                r#"{"secret":"two"}"#,
                move |config_path| {
                    *second_capture.lock().expect("capture lock") = Some(config_path.to_path_buf());
                    Ok(spawn_helper_child(
                        HELPER_MODE_SLEEP,
                        Some(&ready_two),
                        None,
                    ))
                },
                RealTerminator,
            ),
        )
        .await
        .expect("replacement startup check should complete promptly");
        assert!(matches!(second_response, IpcResponse::Running { .. }));
        let second_config = captured_two
            .lock()
            .expect("capture lock")
            .clone()
            .expect("second spawner should receive config path");
        let second_lock = second_config.with_extension("lock");

        assert!(!first_config.exists());
        assert!(!first_lock.exists());
        assert!(second_config.exists());
        assert!(second_lock.exists());

        assert_eq!(state.stop().await, IpcResponse::Stopped);
        assert!(!second_config.exists());
        assert!(!second_lock.exists());
        assert!(matches!(state, DaemonState::Idle));

        fs::remove_dir_all(&dir).expect("remove test temp dir");
    }
}

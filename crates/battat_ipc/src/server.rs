use std::{
    fs::{self, File, OpenOptions, TryLockError},
    future::Future,
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use directories::ProjectDirs;

use interprocess::local_socket::{
    GenericNamespaced, ListenerOptions, ToNsName as _,
    tokio::{Listener, Stream},
    traits::tokio::{Listener as _, Stream as _},
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _},
    sync::Mutex as AsyncMutex,
    task::{JoinError, JoinSet},
    time::{Instant, sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    core::{IpcCommand, IpcResponse, MAX_IPC_FRAME_SIZE},
    error::IpcError,
};

// Request/response/command operations are local IPC and normally complete in
// milliseconds. Ten seconds matches the client-side operation timeout and
// gives legitimate start/stop operations room without letting a stalled client
// retain a server task indefinitely.
const DEFAULT_REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_WRITE_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
const DEFAULT_MAX_CONNECTIONS: usize = 64;
const DEFAULT_SHUTDOWN_GRACE: Duration = Duration::from_secs(2);
const CONNECT_PROBE_TIMEOUT: Duration = Duration::from_secs(1);
const STALE_RECLAIM_SPIN_TIMEOUT: Duration = Duration::from_secs(1);
const ENDPOINT_LOCK_TIMEOUT: Duration = Duration::from_secs(10);
const ENDPOINT_LOCK_POLL_INTERVAL: Duration = Duration::from_millis(5);
const MAX_CONSECUTIVE_ACCEPT_ERRORS: u32 = 10;
const ACCEPT_ERROR_INITIAL_BACKOFF: Duration = Duration::from_millis(10);
const ACCEPT_ERROR_MAX_BACKOFF: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy)]
pub(crate) struct IpcServerConfig {
    pub(crate) request_timeout: Duration,
    pub(crate) write_timeout: Duration,
    pub(crate) command_timeout: Duration,
    pub(crate) max_connections: usize,
    pub(crate) shutdown_grace: Duration,
}

impl Default for IpcServerConfig {
    fn default() -> Self {
        Self {
            request_timeout: DEFAULT_REQUEST_TIMEOUT,
            write_timeout: DEFAULT_WRITE_TIMEOUT,
            command_timeout: DEFAULT_COMMAND_TIMEOUT,
            max_connections: DEFAULT_MAX_CONNECTIONS,
            shutdown_grace: DEFAULT_SHUTDOWN_GRACE,
        }
    }
}

pub struct IpcServer {
    name: String,
    shutdown: CancellationToken,
    config: IpcServerConfig,
}

fn timeout_error(operation: &str) -> io::Error {
    io::Error::new(
        io::ErrorKind::TimedOut,
        format!("IPC {operation} timed out"),
    )
}

// Windows file locks are not reliably exclusive between handles owned by the
// same process, so serialize endpoint creation in-process as well as
// cross-process.
static ENDPOINT_CREATION_LOCK: AsyncMutex<()> = AsyncMutex::const_new(());

const ENDPOINT_LOCK_DIR_NAME: &str = "ipc-locks";

fn endpoint_lock_dir() -> io::Result<PathBuf> {
    let project_dirs = ProjectDirs::from("", "lapis", "battat").ok_or_else(|| {
        io::Error::new(
            ErrorKind::NotFound,
            "unable to determine application data directory",
        )
    })?;

    Ok(project_dirs.data_dir().join(ENDPOINT_LOCK_DIR_NAME))
}

fn endpoint_lock_path(directory: &Path, name: &str) -> PathBuf {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for byte in name.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }

    directory.join(format!("endpoint-{hash:016x}.lock"))
}

fn unsafe_lock_path_error(path: &Path, reason: &str) -> io::Error {
    io::Error::new(
        ErrorKind::InvalidData,
        format!(
            "refusing unsafe IPC endpoint lock path {}: {reason}",
            path.display()
        ),
    )
}

#[cfg(unix)]
fn create_lock_dir(directory: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt as _;

    fs::DirBuilder::new().mode(0o700).create(directory)
}

#[cfg(not(unix))]
fn create_lock_dir(directory: &Path) -> io::Result<()> {
    fs::DirBuilder::new().create(directory)
}

fn ensure_private_lock_dir(directory: &Path) -> io::Result<()> {
    if let Some(parent) = directory.parent() {
        fs::create_dir_all(parent)?;
    }

    match create_lock_dir(directory) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
        Err(err) => return Err(err),
    }

    let metadata = fs::symlink_metadata(directory)?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(unsafe_lock_path_error(
            directory,
            "lock directory is not a regular directory",
        ));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;

        if metadata.permissions().mode() & 0o777 != 0o700 {
            fs::set_permissions(directory, fs::Permissions::from_mode(0o700))?;
        }
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt as _;
        use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(unsafe_lock_path_error(
                directory,
                "lock directory is a reparse point",
            ));
        }

        windows_security::secure_lock_directory(directory)?;
    }

    Ok(())
}

fn lock_file_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true).write(true);

    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt as _;

        // Refuse to follow a symlink that replaces the lock path between the
        // metadata check and open.
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }

    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt as _;
        use windows_sys::Win32::{
            Foundation::{GENERIC_READ, GENERIC_WRITE},
            Storage::FileSystem::{
                FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ, FILE_SHARE_WRITE, WRITE_DAC,
            },
        };

        // Deny delete sharing so another process cannot unlink or replace the
        // lock file while any cooperating process has it open. Open reparse
        // points themselves instead of following them so the metadata and
        // handle identity checks can reject them. WRITE_DAC lets validation
        // repair a pre-existing lock file's permissive DACL on its handle.
        options
            .access_mode(GENERIC_READ | GENERIC_WRITE | WRITE_DAC)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    }

    options
}

fn ensure_regular_lock_path(path: &Path) -> io::Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() || !metadata.is_file() {
        return Err(unsafe_lock_path_error(
            path,
            "lock file is not a regular file",
        ));
    }

    Ok(())
}

fn validate_lock_file(path: &Path, file: &File) -> io::Result<()> {
    let path_meta = fs::symlink_metadata(path)?;
    if path_meta.file_type().is_symlink() || !path_meta.is_file() {
        return Err(unsafe_lock_path_error(
            path,
            "lock file is not a regular file",
        ));
    }

    let opened_meta = file.metadata()?;
    if !opened_meta.is_file() || !same_file(path, file, &path_meta, &opened_meta)? {
        return Err(unsafe_lock_path_error(
            path,
            "lock file changed while it was being opened",
        ));
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

        if opened_meta.nlink() != 1 {
            return Err(unsafe_lock_path_error(
                path,
                "lock file has unexpected hard links",
            ));
        }

        if opened_meta.permissions().mode() & 0o777 != 0o600 {
            file.set_permissions(fs::Permissions::from_mode(0o600))?;
        }
    }

    #[cfg(windows)]
    windows_security::secure_lock_file(file)?;

    Ok(())
}

#[cfg(unix)]
fn same_file(
    _path: &Path,
    _file: &File,
    path_meta: &fs::Metadata,
    opened_meta: &fs::Metadata,
) -> io::Result<bool> {
    use std::os::unix::fs::MetadataExt as _;

    Ok(path_meta.dev() == opened_meta.dev() && path_meta.ino() == opened_meta.ino())
}

#[cfg(windows)]
fn same_file(
    path: &Path,
    file: &File,
    _path_meta: &fs::Metadata,
    _opened_meta: &fs::Metadata,
) -> io::Result<bool> {
    windows_security::path_matches_open_file(path, file)
}

#[cfg(not(any(unix, windows)))]
fn same_file(
    _path: &Path,
    _file: &File,
    _path_meta: &fs::Metadata,
    _opened_meta: &fs::Metadata,
) -> io::Result<bool> {
    Ok(true)
}

#[cfg(unix)]
fn open_lock_file_without_following_symlink(path: &Path) -> io::Result<File> {
    match lock_file_options().open(path) {
        Err(err)
            if err.raw_os_error() == Some(libc::ELOOP)
                || err.raw_os_error() == Some(libc::EMLINK) =>
        {
            Err(unsafe_lock_path_error(path, "lock file is a symlink"))
        }
        result => result,
    }
}

#[cfg(not(unix))]
fn open_lock_file_without_following_symlink(path: &Path) -> io::Result<File> {
    lock_file_options().open(path)
}

fn open_existing_lock_file(path: &Path) -> io::Result<File> {
    let file = open_lock_file_without_following_symlink(path)?;
    validate_lock_file(path, &file)?;
    Ok(file)
}

fn open_lock_file(path: &Path) -> io::Result<File> {
    match fs::symlink_metadata(path) {
        Ok(_) => {
            ensure_regular_lock_path(path)?;
            return open_existing_lock_file(path);
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }

    let mut options = lock_file_options();
    options.create_new(true);
    match options.open(path) {
        Ok(file) => {
            validate_lock_file(path, &file)?;
            Ok(file)
        }
        Err(err) if err.kind() == ErrorKind::AlreadyExists => {
            ensure_regular_lock_path(path)?;
            open_existing_lock_file(path)
        }
        Err(err) => {
            if let Ok(metadata) = fs::symlink_metadata(path)
                && (metadata.file_type().is_symlink() || !metadata.is_file())
            {
                return Err(unsafe_lock_path_error(
                    path,
                    "lock file is not a regular file",
                ));
            }
            Err(err)
        }
    }
}

async fn acquire_endpoint_lock(name: &str) -> Result<File, IpcError> {
    let directory = endpoint_lock_dir()?;

    acquire_endpoint_lock_in(&directory, name, ENDPOINT_LOCK_TIMEOUT).await
}

async fn acquire_endpoint_lock_in(
    directory: &Path,
    name: &str,
    lock_timeout: Duration,
) -> Result<File, IpcError> {
    ensure_private_lock_dir(directory)?;
    let path = endpoint_lock_path(directory, name);
    let file = open_lock_file(&path)?;
    let deadline = Instant::now() + lock_timeout;

    loop {
        match file.try_lock() {
            Ok(()) => return Ok(file),
            Err(TryLockError::WouldBlock) => {
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        ErrorKind::TimedOut,
                        format!("timed out waiting for IPC endpoint lock for '{name}'"),
                    )
                    .into());
                }
                sleep(ENDPOINT_LOCK_POLL_INTERVAL).await;
            }
            Err(TryLockError::Error(err)) => return Err(err.into()),
        }
    }
}

struct AcceptErrorState {
    consecutive_errors: u32,
    backoff: Duration,
}

impl AcceptErrorState {
    fn new(initial_backoff: Duration) -> Self {
        Self {
            consecutive_errors: 0,
            backoff: initial_backoff,
        }
    }
}

async fn accept_with_retry<F, Fut, A>(
    mut accept: F,
    shutdown: &CancellationToken,
    state: &mut AcceptErrorState,
    max_consecutive_errors: u32,
    max_backoff: Duration,
    mut on_error: A,
) -> Result<Option<Stream>, IpcError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = io::Result<Stream>>,
    A: FnMut(IpcError),
{
    loop {
        let result = tokio::select! {
            biased;
            () = shutdown.cancelled() => return Ok(None),
            result = accept() => result,
        };

        match result {
            Ok(stream) => {
                state.consecutive_errors = 0;
                state.backoff = ACCEPT_ERROR_INITIAL_BACKOFF;
                return Ok(Some(stream));
            }
            Err(err) => {
                state.consecutive_errors = state.consecutive_errors.saturating_add(1);
                let ipc_error: IpcError = err.into();
                let message = ipc_error.to_string();
                on_error(ipc_error);

                if state.consecutive_errors >= max_consecutive_errors {
                    return Err(io::Error::other(format!(
                        "IPC server accept failed {} consecutive times: {message}",
                        state.consecutive_errors
                    ))
                    .into());
                }

                let delay = state.backoff;
                state.backoff = state.backoff.saturating_mul(2).min(max_backoff);
                tokio::select! {
                    biased;
                    () = shutdown.cancelled() => return Ok(None),
                    () = sleep(delay) => {}
                }
            }
        }
    }
}

async fn endpoint_is_live(name: &str) -> bool {
    let Ok(ns_name) = name.to_ns_name::<GenericNamespaced>() else {
        return true;
    };

    match timeout(CONNECT_PROBE_TIMEOUT, Stream::connect(ns_name)).await {
        Ok(Ok(_stream)) => true,
        // Only a definitive "nothing is listening" result allows stale-name
        // reclamation. Timeouts and other errors are treated as live so an
        // active endpoint is never displaced on an uncertain probe.
        Ok(Err(err))
            if matches!(
                err.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
            ) =>
        {
            false
        }
        _ => true,
    }
}

impl IpcServer {
    pub fn new(name: String) -> Result<Self, IpcError> {
        Ok(Self::with_config(name, IpcServerConfig::default()))
    }

    pub(crate) fn with_config(name: String, config: IpcServerConfig) -> Self {
        Self {
            name,
            shutdown: CancellationToken::new(),
            config,
        }
    }

    pub fn shutdown_token(&self) -> CancellationToken {
        self.shutdown.clone()
    }

    pub fn stop(&self) {
        self.shutdown.cancel();
    }

    async fn read_request(
        connection: &mut Stream,
        conn_shutdown: &CancellationToken,
        config: IpcServerConfig,
    ) -> io::Result<Option<Vec<u8>>> {
        let mut len_buf = [0_u8; 4];

        let len = tokio::select! {
            () = conn_shutdown.cancelled() => {
                return Ok(None);
            }
            result = timeout(config.request_timeout, connection.read_exact(&mut len_buf)) => {
                match result {
                    Ok(Ok(_)) => u32::from_le_bytes(len_buf) as usize,
                    Ok(Err(err)) if err.kind() == io::ErrorKind::UnexpectedEof => return Ok(None),
                    Ok(Err(err)) => return Err(err),
                    Err(_) => return Err(timeout_error("request header read")),
                }
            }
        };

        if len == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "empty IPC frame",
            ));
        }

        if len > MAX_IPC_FRAME_SIZE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("IPC frame too large: {len} bytes"),
            ));
        }

        let mut req_buf = vec![0_u8; len];

        tokio::select! {
            () = conn_shutdown.cancelled() => {
                return Ok(None);
            }
            result = timeout(config.request_timeout, connection.read_exact(&mut req_buf)) => {
                match result {
                    Ok(Ok(_)) => {}
                    Ok(Err(err)) => return Err(err),
                    Err(_) => return Err(timeout_error("request body read")),
                }
            }
        }

        Ok(Some(req_buf))
    }

    pub(crate) async fn write_response<W>(
        connection: &mut W,
        resp_bytes: &[u8],
        conn_shutdown: &CancellationToken,
        write_timeout: Duration,
    ) -> io::Result<bool>
    where
        W: AsyncWrite + Unpin,
    {
        let resp_len = u32::try_from(resp_bytes.len())
            .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;

        let write = async {
            connection.write_all(&resp_len.to_le_bytes()).await?;
            connection.write_all(resp_bytes).await?;
            connection.flush().await
        };

        tokio::select! {
            () = conn_shutdown.cancelled() => Ok(false),
            result = timeout(write_timeout, write) => match result {
                Ok(result) => {
                    result?;
                    Ok(true)
                }
                Err(_) => Err(timeout_error("response write")),
            }
        }
    }

    async fn handle_connection<C, F>(
        mut connection: Stream,
        conn_shutdown: CancellationToken,
        on_command: Arc<C>,
        config: IpcServerConfig,
    ) -> io::Result<()>
    where
        C: (Fn(IpcCommand) -> F) + Sync + Send + 'static,
        F: Future<Output = IpcResponse> + Send + 'static,
    {
        loop {
            let Some(req_buf) = Self::read_request(&mut connection, &conn_shutdown, config).await?
            else {
                return Ok(());
            };

            let command: IpcCommand = rmp_serde::from_slice(&req_buf)
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;

            let response: IpcResponse = tokio::select! {
                () = conn_shutdown.cancelled() => {
                    return Ok(());
                }
                result = timeout(config.command_timeout, on_command(command)) => {
                    match result {
                        Ok(response) => response,
                        Err(_) => return Err(timeout_error("command execution")),
                    }
                }
            };

            let resp_bytes = rmp_serde::to_vec_named(&response)
                .map_err(|err| io::Error::new(io::ErrorKind::InvalidData, err))?;

            if resp_bytes.len() > MAX_IPC_FRAME_SIZE {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    format!("IPC response too large: {} bytes", resp_bytes.len()),
                ));
            }

            if !Self::write_response(
                &mut connection,
                &resp_bytes,
                &conn_shutdown,
                config.write_timeout,
            )
            .await?
            {
                return Ok(());
            }
        }
    }

    pub(crate) async fn create_listener(&self) -> Result<Listener, IpcError> {
        // Serialize endpoint probing, stale-name reclamation, and binding across
        // all battat daemons using the same endpoint name. `try_overwrite(true)`
        // unlinks whatever file is present after observing `AddrInUse`, so a
        // probe without this lock can race another daemon's successful bind and
        // displace a live listener.
        let _process_guard = ENDPOINT_CREATION_LOCK.lock().await;
        let lock = acquire_endpoint_lock(&self.name).await?;
        let result = self.create_listener_locked().await;
        drop(lock);
        result
    }

    async fn create_listener_locked(&self) -> Result<Listener, IpcError> {
        let name_ref: &str = &self.name;
        let initial_result = ListenerOptions::new()
            .name(name_ref.to_ns_name::<GenericNamespaced>()?)
            .reclaim_name(true)
            .try_overwrite(false)
            .create_tokio();

        match initial_result {
            Ok(listener) => Ok(listener),
            Err(err) => {
                if endpoint_is_live(&self.name).await {
                    return Err(io::Error::new(
                        io::ErrorKind::AddrInUse,
                        format!("IPC endpoint '{}' is already in use", self.name),
                    )
                    .into());
                }

                if err.kind() == io::ErrorKind::AddrInUse {
                    // The endpoint is not reachable, so it is a stale name left
                    // by a process that exited uncleanly. Reclaim it explicitly
                    // while holding the endpoint lock.
                    return ListenerOptions::new()
                        .name(name_ref.to_ns_name::<GenericNamespaced>()?)
                        .reclaim_name(true)
                        .try_overwrite(true)
                        .max_spin_time(STALE_RECLAIM_SPIN_TIMEOUT)
                        .create_tokio()
                        .map_err(IpcError::from);
                }

                Err(err.into())
            }
        }
    }

    pub async fn run<C, F, E>(self: Arc<Self>, on_command: C, on_error: E) -> Result<(), IpcError>
    where
        C: (Fn(IpcCommand) -> F) + Sync + Send + 'static,
        F: Future<Output = IpcResponse> + Send + 'static,
        E: (Fn(IpcError)) + Sync + Send + 'static,
    {
        let listener = self.create_listener().await?;
        let mut clients: JoinSet<()> = JoinSet::new();

        let on_command = Arc::new(on_command);
        let on_error = Arc::new(on_error);
        let report_join = |result: Result<(), JoinError>| {
            if let Err(err) = result
                && !err.is_cancelled()
            {
                (on_error)(io::Error::other(err).into());
            }
        };

        let mut accept_state = AcceptErrorState::new(ACCEPT_ERROR_INITIAL_BACKOFF);

        loop {
            while let Some(result) = clients.try_join_next() {
                report_join(result);
            }

            let Some(conn) = accept_with_retry(
                || listener.accept(),
                &self.shutdown,
                &mut accept_state,
                MAX_CONSECUTIVE_ACCEPT_ERRORS,
                ACCEPT_ERROR_MAX_BACKOFF,
                |err| (on_error)(err),
            )
            .await?
            else {
                break;
            };

            while let Some(result) = clients.try_join_next() {
                report_join(result);
            }

            if clients.len() >= self.config.max_connections {
                (on_error)(
                    io::Error::new(
                        io::ErrorKind::ConnectionRefused,
                        "maximum concurrent IPC connections reached",
                    )
                    .into(),
                );
                drop(conn);
                continue;
            }

            let on_command = on_command.clone();
            let on_error = on_error.clone();
            let conn_shutdown = self.shutdown.clone();
            let config = self.config;

            clients.spawn(async move {
                if let Err(err) =
                    Self::handle_connection(conn, conn_shutdown, on_command, config).await
                {
                    (on_error)(err.into());
                }
            });
        }

        let deadline = sleep(self.config.shutdown_grace);
        tokio::pin!(deadline);

        while !clients.is_empty() {
            tokio::select! {
                result = clients.join_next() => {
                    match result {
                        Some(result) => report_join(result),
                        None => break,
                    }
                }
                () = &mut deadline => {
                    clients.abort_all();
                    while let Some(result) = clients.join_next().await {
                        report_join(result);
                    }
                    break;
                }
            }
        }

        Ok(())
    }
}

#[cfg(windows)]
mod windows_security {
    use std::{
        ffi::c_void,
        fs::{File, OpenOptions},
        io,
        mem::size_of,
        os::windows::{
            ffi::OsStrExt as _,
            fs::OpenOptionsExt as _,
            io::{AsRawHandle as _, FromRawHandle as _, OwnedHandle},
        },
        path::Path,
        ptr, slice,
    };

    use windows_sys::Win32::{
        Foundation::{ERROR_INSUFFICIENT_BUFFER, HANDLE, LocalFree},
        Security::Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
            GetNamedSecurityInfoW, GetSecurityInfo, SDDL_REVISION_1, SE_FILE_OBJECT,
            SetNamedSecurityInfoW, SetSecurityInfo,
        },
        Security::{
            ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, ACL_SIZE_INFORMATION, AclSizeInformation,
            CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, GetAce, GetAclInformation,
            GetSecurityDescriptorControl, GetSecurityDescriptorDacl, GetTokenInformation,
            OBJECT_INHERIT_ACE, PROTECTED_DACL_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
            SE_DACL_PROTECTED, TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        Storage::FileSystem::{
            BY_HANDLE_FILE_INFORMATION, FILE_ALL_ACCESS, FILE_ATTRIBUTE_REPARSE_POINT,
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
            FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle,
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

    fn acl_is_private(dacl: *const ACL, user_sid: &str, required_flags: u32) -> io::Result<bool> {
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
            if u32::from(header.AceFlags) & required_flags != required_flags {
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

    fn directory_acl_is_private(path: &Path, user_sid: &str) -> io::Result<bool> {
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

        acl_is_private(dacl, user_sid, OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE)
    }

    fn handle_acl_is_private(file: &File, user_sid: &str) -> io::Result<bool> {
        let mut dacl: *mut ACL = ptr::null_mut();
        let mut descriptor: PSECURITY_DESCRIPTOR = ptr::null_mut();
        // SAFETY: `file` owns a valid handle and all out-pointers are valid.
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

        acl_is_private(dacl, user_sid, 0)
    }

    fn set_private_file_acl(file: &File, user_sid: &str) -> io::Result<()> {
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
                "converted lock file security descriptor has no DACL",
            ));
        }

        // SAFETY: `file` owns a valid handle and `dacl` remains valid while
        // the descriptor guard is alive.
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

    fn set_private_directory_acl(path: &Path, user_sid: &str) -> io::Result<()> {
        let sddl = format!(
            "D:P(A;OICI;FA;;;{user_sid})(A;OICI;FA;;;{LOCAL_SYSTEM_SID})(A;OICI;FA;;;{BUILTIN_ADMINISTRATORS_SID})"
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
                "converted lock directory security descriptor has no DACL",
            ));
        }

        let path_wide = wide_path(path);
        // SAFETY: `path_wide` is null-terminated and `dacl` remains valid while
        // the descriptor guard is alive.
        let error = unsafe {
            SetNamedSecurityInfoW(
                path_wide.as_ptr(),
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

    pub(super) fn secure_lock_directory(path: &Path) -> io::Result<()> {
        let user_sid = current_user_sid_string()?;
        if directory_acl_is_private(path, &user_sid)? {
            return Ok(());
        }
        set_private_directory_acl(path, &user_sid)
    }

    pub(super) fn secure_lock_file(file: &File) -> io::Result<()> {
        let user_sid = current_user_sid_string()?;
        if handle_acl_is_private(file, &user_sid)? {
            return Ok(());
        }
        set_private_file_acl(file, &user_sid)
    }

    #[cfg(test)]
    pub(super) fn directory_has_private_protected_acl(path: &Path) -> io::Result<bool> {
        let user_sid = current_user_sid_string()?;
        directory_acl_is_private(path, &user_sid)
    }

    #[cfg(test)]
    pub(super) fn file_has_private_protected_acl(path: &Path) -> io::Result<bool> {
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
        let path_file = options.open(path)?;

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

#[cfg(test)]
mod tests {
    use std::{
        env, process,
        sync::atomic::{AtomicU32, Ordering},
        time::{SystemTime, UNIX_EPOCH},
    };

    use super::*;

    const ENDPOINT_HELPER_DIR_ENV: &str = "BATTAT_IPC_ENDPOINT_LOCK_TEST_DIR";
    const ENDPOINT_HELPER_READY_ENV: &str = "BATTAT_IPC_ENDPOINT_LOCK_TEST_READY";

    fn unique_lock_test_dir(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let dir = env::temp_dir().join(format!(
            "battat-ipc-lock-test-{label}-{}-{nanos}",
            process::id()
        ));
        fs::create_dir_all(&dir).expect("create lock test dir");
        dir
    }

    #[tokio::test]
    async fn endpoint_lock_preserves_preexisting_regular_file_and_restricts_permissions() {
        let dir = unique_lock_test_dir("preexisting");
        let path = endpoint_lock_path(&dir, "preexisting");

        fs::write(&path, b"existing lock content").expect("write pre-existing lock file");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;

            fs::set_permissions(&path, fs::Permissions::from_mode(0o644))
                .expect("make pre-existing lock file permissive");
        }

        let first = acquire_endpoint_lock_in(&dir, "preexisting", Duration::from_secs(1))
            .await
            .expect("regular pre-existing lock file should be reused");

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;

            let mode = fs::metadata(&path)
                .expect("lock file metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
            let dir_mode = fs::metadata(&dir)
                .expect("lock directory metadata")
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(dir_mode, 0o700);
        }

        let contended =
            acquire_endpoint_lock_in(&dir, "preexisting", Duration::from_millis(80)).await;
        match contended {
            Err(IpcError::IoError(err)) => assert_eq!(err.kind(), ErrorKind::TimedOut),
            Ok(_) => panic!("held endpoint lock must exclude a second acquirer"),
        }

        drop(first);
        assert_eq!(
            fs::read(&path).expect("read lock file"),
            b"existing lock content",
            "opening an existing lock file must not truncate or overwrite it"
        );

        let reacquired = acquire_endpoint_lock_in(&dir, "preexisting", Duration::from_secs(1))
            .await
            .expect("released endpoint lock should be acquirable");
        drop(reacquired);

        fs::remove_dir_all(&dir).expect("remove lock test dir");
    }

    #[tokio::test]
    async fn preexisting_non_file_lock_path_is_rejected() {
        let dir = unique_lock_test_dir("non-file");
        let path = endpoint_lock_path(&dir, "non-file");
        fs::create_dir_all(&path).expect("create directory at lock path");

        let result = acquire_endpoint_lock_in(&dir, "non-file", Duration::from_secs(1)).await;

        match result {
            Err(IpcError::IoError(err)) => assert_eq!(err.kind(), ErrorKind::InvalidData),
            other => panic!("expected unsafe lock path error, got {other:?}"),
        }
        assert!(path.is_dir(), "unsafe lock path must be left untouched");

        fs::remove_dir_all(&dir).expect("remove lock test dir");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn preexisting_symlink_lock_file_is_rejected_without_touching_target() {
        use std::os::unix::fs::symlink;

        let dir = unique_lock_test_dir("symlink-file");
        let victim = dir.join("victim.dat");
        fs::write(&victim, b"do not touch").expect("write victim file");
        let path = endpoint_lock_path(&dir, "symlink-file");
        symlink(&victim, &path).expect("create symlink at lock path");

        let result = acquire_endpoint_lock_in(&dir, "symlink-file", Duration::from_secs(1)).await;

        match result {
            Err(IpcError::IoError(err)) => assert_eq!(err.kind(), ErrorKind::InvalidData),
            other => panic!("expected unsafe symlink lock error, got {other:?}"),
        }
        assert!(
            fs::symlink_metadata(&path)
                .expect("lock path metadata")
                .file_type()
                .is_symlink(),
            "symlink lock path must not be replaced or followed"
        );
        assert_eq!(
            fs::read(&victim).expect("read victim file"),
            b"do not touch"
        );

        fs::remove_dir_all(&dir).expect("remove lock test dir");
    }

    #[cfg(unix)]
    #[test]
    fn open_existing_lock_file_uses_o_nofollow_for_symlinks() {
        use std::os::unix::fs::symlink;

        let dir = unique_lock_test_dir("open-nofollow");
        let victim = dir.join("victim.dat");
        fs::write(&victim, b"do not touch").expect("write victim file");
        let path = dir.join("endpoint.lock");
        symlink(&victim, &path).expect("create symlink at lock path");

        let raw_result = lock_file_options().open(&path);
        match raw_result {
            Err(err) => {
                let code = err.raw_os_error();
                assert!(
                    code == Some(libc::ELOOP) || code == Some(libc::EMLINK),
                    "O_NOFOLLOW should reject the symlink before opening its target, got {err:?}"
                );
            }
            Ok(_) => panic!("O_NOFOLLOW must prevent opening a symlink lock path"),
        }

        match open_existing_lock_file(&path) {
            Err(err) => assert_eq!(err.kind(), ErrorKind::InvalidData),
            Ok(_) => panic!("symlink lock path must be rejected"),
        }
        assert_eq!(
            fs::read(&victim).expect("read victim file"),
            b"do not touch"
        );

        fs::remove_dir_all(&dir).expect("remove lock test dir");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn symlink_lock_directory_is_rejected() {
        use std::os::unix::fs::symlink;

        let parent = unique_lock_test_dir("symlink-dir");
        let target = parent.join("target");
        fs::create_dir_all(&target).expect("create redirect target directory");
        let link = parent.join("ipc-locks");
        symlink(&target, &link).expect("create symlink lock directory");

        let result = acquire_endpoint_lock_in(&link, "symlink-dir", Duration::from_secs(1)).await;

        match result {
            Err(IpcError::IoError(err)) => assert_eq!(err.kind(), ErrorKind::InvalidData),
            other => panic!("expected unsafe lock directory error, got {other:?}"),
        }
        assert!(
            fs::symlink_metadata(&link)
                .expect("lock directory metadata")
                .file_type()
                .is_symlink(),
            "symlink lock directory must not be replaced or followed"
        );
        assert!(
            fs::read_dir(&target)
                .expect("read redirect target")
                .next()
                .is_none(),
            "no lock file should be created through a symlinked directory"
        );

        fs::remove_dir_all(&parent).expect("remove lock test dir");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_lock_directory_repairs_permissive_acl() {
        let parent = unique_lock_test_dir("windows-acl");
        let lock_dir = parent.join("ipc-locks");
        fs::create_dir_all(&lock_dir).expect("create lock directory");
        let grant = process::Command::new("icacls")
            .arg(&lock_dir)
            .arg("/grant")
            .arg("*S-1-5-32-545:(OI)(CI)(F)")
            .stdout(process::Stdio::null())
            .stderr(process::Stdio::null())
            .status()
            .expect("run icacls to make lock directory permissive");
        assert!(grant.success(), "unable to create permissive lock ACL");
        assert!(
            !windows_security::directory_has_private_protected_acl(&lock_dir)
                .expect("inspect permissive lock directory ACL"),
            "test setup should have a non-private lock directory ACL"
        );

        let lock = acquire_endpoint_lock_in(&lock_dir, "windows-acl", Duration::from_secs(1))
            .await
            .expect("acquire endpoint lock in permissive directory");
        assert!(
            windows_security::directory_has_private_protected_acl(&lock_dir)
                .expect("inspect repaired lock directory ACL"),
            "lock directory ACL must be replaced with a protected per-user DACL"
        );
        drop(lock);

        fs::remove_dir_all(&parent).expect("remove lock test dir");
    }

    #[cfg(windows)]
    #[tokio::test]
    async fn windows_preexisting_lock_file_acl_is_repaired() {
        let parent = unique_lock_test_dir("windows-file-acl");
        let lock_dir = parent.join("ipc-locks");
        fs::create_dir_all(&lock_dir).expect("create lock directory");
        let path = endpoint_lock_path(&lock_dir, "windows-file-acl");
        fs::write(&path, b"existing lock content").expect("write pre-existing lock file");

        let grant = process::Command::new("icacls")
            .arg(&path)
            .arg("/grant")
            .arg("*S-1-1-0:(R)")
            .stdout(process::Stdio::null())
            .stderr(process::Stdio::null())
            .status()
            .expect("run icacls to make pre-existing lock file permissive");
        assert!(grant.success(), "unable to create permissive lock file ACL");
        assert!(
            !windows_security::file_has_private_protected_acl(&path)
                .expect("inspect permissive lock file ACL"),
            "test setup should have a non-private lock file ACL"
        );

        let lock = acquire_endpoint_lock_in(&lock_dir, "windows-file-acl", Duration::from_secs(1))
            .await
            .expect("acquire lock with permissive pre-existing file");
        assert!(
            windows_security::file_has_private_protected_acl(&path)
                .expect("inspect repaired lock file ACL"),
            "pre-existing lock file ACL must be replaced with a protected per-user DACL"
        );

        drop(lock);
        assert_eq!(
            fs::read(&path).expect("read pre-existing lock content"),
            b"existing lock content",
            "ACL repair must preserve lock file contents"
        );
        fs::remove_dir_all(&parent).expect("remove lock test dir");
    }

    #[cfg(windows)]
    #[test]
    fn windows_same_file_uses_volume_and_file_index_identity() {
        use std::{
            os::windows::{fs::MetadataExt as _, io::AsRawHandle as _},
            ptr,
        };

        use windows_sys::Win32::{Foundation::FILETIME, Storage::FileSystem::SetFileTime};

        fn filetime(value: u64) -> FILETIME {
            FILETIME {
                dwLowDateTime: u32::try_from(value & u64::from(u32::MAX))
                    .expect("low FILETIME word fits"),
                dwHighDateTime: u32::try_from(value >> 32).expect("high FILETIME word fits"),
            }
        }

        let dir = unique_lock_test_dir("windows-identity");
        let path_a = dir.join("a.lock");
        let path_b = dir.join("b.lock");
        fs::write(&path_a, b"same").expect("write first lock file");
        fs::write(&path_b, b"same").expect("write second lock file");

        let file_a = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path_a)
            .expect("open first lock file");
        let file_b = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path_b)
            .expect("open second lock file");
        let meta_a = fs::symlink_metadata(&path_a).expect("first lock metadata");
        let creation = filetime(meta_a.creation_time());
        let last_write = filetime(meta_a.last_write_time());
        // SAFETY: `file_b` is a valid handle and the FILETIME pointers are valid.
        let ok = unsafe {
            SetFileTime(
                file_b.as_raw_handle(),
                &raw const creation,
                ptr::null(),
                &raw const last_write,
            )
        };
        assert_ne!(ok, 0, "SetFileTime failed: {}", io::Error::last_os_error());

        let opened_meta_a = file_a.metadata().expect("opened first lock metadata");
        let meta_b = fs::symlink_metadata(&path_b).expect("second lock metadata");
        assert_eq!(meta_b.creation_time(), opened_meta_a.creation_time());
        assert_eq!(meta_b.last_write_time(), opened_meta_a.last_write_time());
        assert_eq!(meta_b.file_size(), opened_meta_a.file_size());
        assert_eq!(meta_b.file_attributes(), opened_meta_a.file_attributes());

        assert!(
            same_file(&path_a, &file_a, &meta_a, &opened_meta_a)
                .expect("compare first lock path and handle"),
            "same path and handle must match"
        );
        assert!(
            !same_file(&path_b, &file_a, &meta_b, &opened_meta_a)
                .expect("compare second lock path and first handle"),
            "distinct files with matching metadata must not match by file identity"
        );

        drop(file_b);
        drop(file_a);
        fs::remove_dir_all(&dir).expect("remove lock test dir");
    }

    #[tokio::test]
    async fn endpoint_lock_holder_helper() {
        let Some(dir) = env::var_os(ENDPOINT_HELPER_DIR_ENV) else {
            return;
        };
        let ready =
            env::var_os(ENDPOINT_HELPER_READY_ENV).expect("ready marker path should be set");
        let _lock =
            acquire_endpoint_lock_in(Path::new(&dir), "cross_process", Duration::from_secs(1))
                .await
                .expect("helper should acquire endpoint lock");
        fs::write(ready, b"ready").expect("write ready marker");
        sleep(Duration::from_secs(10)).await;
    }

    #[tokio::test]
    async fn endpoint_lock_is_cross_process_exclusive_and_released_on_termination() {
        let dir = unique_lock_test_dir("cross-process");
        let ready = dir.join("ready");
        let helper = env::current_exe().expect("test executable path");
        let mut child = process::Command::new(helper)
            .args([
                "--exact",
                "server::tests::endpoint_lock_holder_helper",
                "--nocapture",
            ])
            .env(ENDPOINT_HELPER_DIR_ENV, &dir)
            .env(ENDPOINT_HELPER_READY_ENV, &ready)
            .stdout(process::Stdio::null())
            .stderr(process::Stdio::null())
            .spawn()
            .expect("spawn endpoint lock holder");

        let started = Instant::now();
        while !ready.exists() {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "endpoint lock holder did not become ready"
            );
            sleep(Duration::from_millis(20)).await;
        }

        let contended =
            acquire_endpoint_lock_in(&dir, "cross_process", Duration::from_millis(100)).await;
        match contended {
            Err(IpcError::IoError(err)) => assert_eq!(err.kind(), ErrorKind::TimedOut),
            Ok(_) => panic!("another process must exclude this acquirer"),
        }

        child.kill().expect("terminate endpoint lock holder");
        child.wait().expect("wait for endpoint lock holder");

        let started = Instant::now();
        let lock = loop {
            match acquire_endpoint_lock_in(&dir, "cross_process", Duration::from_millis(100)).await
            {
                Ok(lock) => break lock,
                Err(IpcError::IoError(err))
                    if err.kind() == ErrorKind::TimedOut
                        && started.elapsed() < Duration::from_secs(5) =>
                {
                    sleep(Duration::from_millis(20)).await;
                }
                other => panic!("lock was not released after holder termination: {other:?}"),
            }
        };
        drop(lock);

        fs::remove_dir_all(&dir).expect("remove lock test dir");
    }

    #[tokio::test]
    async fn persistent_accept_errors_back_off_then_terminate() {
        let shutdown = CancellationToken::new();
        let mut state = AcceptErrorState::new(Duration::from_millis(10));
        let attempts = AtomicU32::new(0);
        let reported = AtomicU32::new(0);
        let started = Instant::now();

        let result = timeout(
            Duration::from_secs(1),
            accept_with_retry(
                || {
                    attempts.fetch_add(1, Ordering::SeqCst);
                    async { Err::<Stream, _>(io::Error::other("persistent accept failure")) }
                },
                &shutdown,
                &mut state,
                3,
                Duration::from_millis(20),
                |_err| {
                    reported.fetch_add(1, Ordering::SeqCst);
                },
            ),
        )
        .await
        .expect("persistent accept errors should terminate promptly");

        match result {
            Err(IpcError::IoError(err)) => {
                assert!(err.to_string().contains("3 consecutive times"));
                assert!(err.to_string().contains("persistent accept failure"));
            }
            _ => panic!("expected repeated accept failure error"),
        }
        assert_eq!(attempts.load(Ordering::SeqCst), 3);
        assert_eq!(reported.load(Ordering::SeqCst), 3);
        assert_eq!(state.consecutive_errors, 3);
        assert!(
            started.elapsed() >= Duration::from_millis(25),
            "backoff delays should prevent a tight spin"
        );
    }

    #[tokio::test]
    async fn accept_error_backoff_is_cancellable_on_shutdown() {
        let shutdown = CancellationToken::new();
        let cancel = shutdown.clone();
        tokio::spawn(async move {
            sleep(Duration::from_millis(20)).await;
            cancel.cancel();
        });
        let mut state = AcceptErrorState::new(Duration::from_secs(30));

        let result = timeout(
            Duration::from_secs(1),
            accept_with_retry(
                || async { Err::<Stream, _>(io::Error::other("accept failure")) },
                &shutdown,
                &mut state,
                100,
                Duration::from_secs(30),
                |_err| {},
            ),
        )
        .await
        .expect("shutdown should interrupt accept backoff");

        assert!(matches!(result, Ok(None)));
        assert_eq!(state.consecutive_errors, 1);
    }
}

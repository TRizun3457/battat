use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::{self, ErrorKind, Write as _},
    path::{Path, PathBuf},
    process,
    time::{SystemTime, UNIX_EPOCH},
};

use directories::ProjectDirs;

use crate::error::DaemonError;

const INSTANCE_LOCK_FILE: &str = "daemon.lock";

pub struct InstanceLock {
    _file: File,
}

fn insecure_lock_error(path: &Path, reason: &str) -> io::Error {
    io::Error::new(
        ErrorKind::InvalidData,
        format!(
            "refusing unsafe daemon instance lock path {}: {reason}",
            path.display()
        ),
    )
}

#[cfg(unix)]
fn instance_lock_options() -> OpenOptions {
    use std::os::unix::fs::OpenOptionsExt as _;

    let mut options = OpenOptions::new();
    options
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW);
    options
}

#[cfg(windows)]
fn instance_lock_options() -> OpenOptions {
    use std::os::windows::fs::OpenOptionsExt as _;

    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;

    let mut options = OpenOptions::new();
    options
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
    options
}

#[cfg(not(any(unix, windows)))]
fn instance_lock_options() -> OpenOptions {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    options
}

#[cfg(unix)]
fn validate_instance_lock_handle(path: &Path, file: &File) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt as _;

    let metadata = file.metadata()?;
    if !metadata.file_type().is_file() {
        return Err(insecure_lock_error(path, "lock path is not a regular file"));
    }
    if metadata.nlink() != 1 {
        return Err(insecure_lock_error(
            path,
            "lock file has unexpected hard links",
        ));
    }
    Ok(())
}

#[cfg(windows)]
fn validate_instance_lock_handle(path: &Path, file: &File) -> io::Result<()> {
    use std::os::windows::io::AsRawHandle as _;

    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_REPARSE_POINT, GetFileInformationByHandle,
    };

    let metadata = file.metadata()?;
    if !metadata.is_file() {
        return Err(insecure_lock_error(path, "lock path is not a regular file"));
    }

    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: `file` owns a valid handle and `info` is a valid out-pointer.
    let ok = unsafe { GetFileInformationByHandle(file.as_raw_handle(), &raw mut info) };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(insecure_lock_error(path, "lock path is a reparse point"));
    }
    if info.nNumberOfLinks != 1 {
        return Err(insecure_lock_error(
            path,
            "lock file has unexpected hard links",
        ));
    }
    Ok(())
}

#[cfg(not(any(unix, windows)))]
fn validate_instance_lock_handle(_path: &Path, _file: &File) -> io::Result<()> {
    Ok(())
}

fn instance_dir() -> Result<PathBuf, DaemonError> {
    let project_dirs = ProjectDirs::from("", "lapis", "battat").ok_or(DaemonError::StateError(
        "unable to determine application data directory",
    ))?;
    let directory = project_dirs.data_dir().to_path_buf();

    fs::create_dir_all(&directory)?;

    Ok(directory)
}

impl InstanceLock {
    pub fn acquire() -> Result<Option<Self>, DaemonError> {
        let directory = instance_dir()?;

        Self::acquire_in(&directory)
    }

    pub(crate) fn acquire_in(directory: &Path) -> Result<Option<Self>, DaemonError> {
        fs::create_dir_all(directory)?;
        let path = directory.join(INSTANCE_LOCK_FILE);
        let mut file = match instance_lock_options().open(&path) {
            Ok(file) => file,
            Err(err) if err.kind() == ErrorKind::InvalidInput => {
                return Err(
                    insecure_lock_error(&path, "lock path is a symlink or reparse point").into(),
                );
            }
            Err(err) => return Err(err.into()),
        };
        validate_instance_lock_handle(&path, &file)?;

        match file.try_lock() {
            Ok(()) => {
                file.set_len(0)?;
                let started_at = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |duration| duration.as_secs());
                writeln!(file, "pid={} started_at={started_at}", process::id())?;
                file.flush()?;
                file.sync_all()?;

                Ok(Some(Self { _file: file }))
            }
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(err)) => Err(err.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        env,
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };

    const HELPER_DIR_ENV: &str = "BATTAT_INSTANCE_LOCK_TEST_DIR";
    const HELPER_READY_ENV: &str = "BATTAT_INSTANCE_LOCK_TEST_READY";

    fn unique_test_dir() -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_nanos());
        let dir = env::temp_dir().join(format!("battat-instance-test-{}-{nanos}", process::id()));
        fs::create_dir_all(&dir).expect("create test temp dir");
        dir
    }

    #[test]
    fn second_instance_is_rejected_until_owner_exits() {
        let dir = unique_test_dir();

        let first = InstanceLock::acquire_in(&dir)
            .expect("first lock acquisition should succeed")
            .expect("first instance should acquire lock");
        assert!(dir.join(INSTANCE_LOCK_FILE).exists());
        let foreign = dir.join("foreign.txt");
        fs::write(&foreign, b"keep").expect("write foreign file");

        let second = InstanceLock::acquire_in(&dir)
            .expect("second lock acquisition should not fail with an error");
        assert!(
            second.is_none(),
            "second instance must not acquire live lock"
        );
        assert_eq!(fs::read(&foreign).expect("read foreign file"), b"keep");

        drop(first);
        let third = InstanceLock::acquire_in(&dir)
            .expect("lock reacquisition should succeed")
            .expect("lock should be available after owner exit");
        assert!(dir.join(INSTANCE_LOCK_FILE).exists());
        assert_eq!(fs::read(&foreign).expect("read foreign file"), b"keep");

        drop(third);
        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn stale_unlocked_lock_file_is_recovered_without_touching_other_files() {
        let dir = unique_test_dir();
        let lock_path = dir.join(INSTANCE_LOCK_FILE);
        let foreign = dir.join("foreign.dat");
        fs::write(&lock_path, b"pid=999999 started_at=1").expect("write stale lock");
        fs::write(&foreign, b"keep").expect("write foreign file");

        let lock = InstanceLock::acquire_in(&dir)
            .expect("stale lock acquisition should succeed")
            .expect("unlocked stale lock file must be recovered");
        assert_eq!(fs::read(&foreign).expect("read foreign file"), b"keep");

        drop(lock);
        let contents = fs::read_to_string(&lock_path).expect("read lock file");
        assert!(contents.contains(&format!("pid={}", process::id())));
        assert_eq!(fs::read(&foreign).expect("read foreign file"), b"keep");
        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn hard_linked_instance_lock_file_is_rejected_without_touching_target() {
        let dir = unique_test_dir();
        let victim = dir.join("victim.dat");
        let lock_path = dir.join(INSTANCE_LOCK_FILE);
        fs::write(&victim, b"do not touch").expect("write victim file");
        fs::hard_link(&victim, &lock_path).expect("create hard link at lock path");

        let result = InstanceLock::acquire_in(&dir);
        assert!(
            result.is_err(),
            "hard-linked lock path must be rejected before truncation"
        );
        assert_eq!(
            fs::read(&victim).expect("read victim after rejected acquisition"),
            b"do not touch"
        );

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[cfg(unix)]
    #[test]
    fn symlink_instance_lock_path_is_rejected_without_touching_target() {
        use std::os::unix::fs::symlink;

        let dir = unique_test_dir();
        let victim = dir.join("victim.dat");
        let lock_path = dir.join(INSTANCE_LOCK_FILE);
        fs::write(&victim, b"do not touch").expect("write victim file");
        symlink(&victim, &lock_path).expect("create symlink at lock path");

        let result = InstanceLock::acquire_in(&dir);
        assert!(
            result.is_err(),
            "symlink lock path must be rejected without following it"
        );
        assert_eq!(
            fs::read(&victim).expect("read victim after rejected acquisition"),
            b"do not touch"
        );
        assert!(
            fs::symlink_metadata(&lock_path)
                .expect("lock path metadata")
                .file_type()
                .is_symlink(),
            "symlink lock path must be left in place"
        );

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[cfg(windows)]
    #[test]
    fn windows_symlink_instance_lock_path_is_rejected_without_touching_target() {
        use std::os::windows::fs::symlink_file;

        let dir = unique_test_dir();
        let victim = dir.join("victim.dat");
        let lock_path = dir.join(INSTANCE_LOCK_FILE);
        fs::write(&victim, b"do not touch").expect("write victim file");
        if let Err(err) = symlink_file(&victim, &lock_path) {
            if err.kind() == ErrorKind::PermissionDenied || err.raw_os_error() == Some(1314) {
                fs::remove_dir_all(&dir).expect("remove test dir");
                return;
            }
            panic!("unable to create Windows symlink test setup: {err}");
        }

        let result = InstanceLock::acquire_in(&dir);
        assert!(
            result.is_err(),
            "symlink lock path must be rejected without following it"
        );
        assert_eq!(
            fs::read(&victim).expect("read victim after rejected acquisition"),
            b"do not touch"
        );

        fs::remove_dir_all(&dir).expect("remove test dir");
    }

    #[test]
    fn lock_holder_helper() {
        let Some(dir) = env::var_os(HELPER_DIR_ENV) else {
            return;
        };
        let ready = env::var_os(HELPER_READY_ENV).expect("ready path should be set");
        let _lock = InstanceLock::acquire_in(Path::new(&dir))
            .expect("helper lock acquisition should succeed")
            .expect("helper should acquire lock");
        fs::write(ready, b"ready").expect("write ready marker");
        thread::sleep(Duration::from_secs(10));
    }

    #[test]
    fn lock_is_released_when_owner_process_terminates() {
        let dir = unique_test_dir();
        let ready = dir.join("ready");
        let helper = env::current_exe().expect("test executable path");
        let mut child = Command::new(helper)
            .args([
                "--exact",
                "instance::tests::lock_holder_helper",
                "--nocapture",
            ])
            .env(HELPER_DIR_ENV, &dir)
            .env(HELPER_READY_ENV, &ready)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("spawn lock holder process");

        let started = Instant::now();
        while !ready.exists() {
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "lock holder process did not become ready"
            );
            thread::sleep(Duration::from_millis(20));
        }

        let while_running =
            InstanceLock::acquire_in(&dir).expect("checking live lock should not fail");
        assert!(
            while_running.is_none(),
            "running helper process must own the lock"
        );
        drop(while_running);

        child.kill().expect("terminate lock holder process");
        child.wait().expect("wait for lock holder process");

        let started = Instant::now();
        let lock = loop {
            if let Some(lock) = InstanceLock::acquire_in(&dir)
                .expect("acquiring lock after owner failure should succeed")
            {
                break lock;
            }
            assert!(
                started.elapsed() < Duration::from_secs(5),
                "lock was not released after owner process termination"
            );
            thread::sleep(Duration::from_millis(20));
        };
        drop(lock);
        fs::remove_dir_all(&dir).expect("remove test dir");
    }
}

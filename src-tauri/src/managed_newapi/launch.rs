//! Suspended process launch for the managed NewAPI sidecar.
//!
//! The child is created suspended so the caller can put it into the job object
//! before a single instruction runs. Standard handles are explicit: stdout and
//! stderr are always null, stdin is either null or exactly one inheritable pipe
//! handle passed through `PROC_THREAD_ATTRIBUTE_HANDLE_LIST`. When stdin is not
//! used, handle inheritance is disabled.

use std::{
    ffi::{OsStr, OsString},
    io,
    mem::size_of,
    os::windows::ffi::OsStrExt,
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
    },
    Security::SECURITY_ATTRIBUTES,
    Storage::FileSystem::WriteFile,
    System::{
        Pipes::CreatePipe,
        Threading::{
            CreateProcessW, DeleteProcThreadAttributeList, GetCurrentProcess, GetExitCodeProcess,
            InitializeProcThreadAttributeList, ResumeThread, TerminateProcess,
            UpdateProcThreadAttribute, WaitForSingleObject, CREATE_NO_WINDOW, CREATE_SUSPENDED,
            CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, PROCESS_INFORMATION,
            PROC_THREAD_ATTRIBUTE_HANDLE_LIST, STARTF_USESTDHANDLES, STARTUPINFOEXW,
        },
    },
};

use super::job::Job;

pub(crate) struct LaunchSpec {
    pub executable: OsString,
    pub arguments: Vec<OsString>,
    pub working_dir: OsString,
    pub environment: Vec<(OsString, OsString)>,
}

/// stdin pipe for a one-shot credential write. Both ends are non-inheritable at
/// rest; [`launch_suspended`] duplicates the reader as inheritable only for the
/// duration of the `CreateProcessW` call. The write end is closed by [`deliver`].
pub(crate) struct CredentialPipe {
    reader: HANDLE,
    writer: Option<HANDLE>,
}

// SAFETY: owns two unique pipe handles; moving them is sound.
unsafe impl Send for CredentialPipe {}

impl CredentialPipe {
    pub(crate) fn new() -> io::Result<Self> {
        let mut reader: HANDLE = std::ptr::null_mut();
        let mut writer: HANDLE = std::ptr::null_mut();
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: std::ptr::null_mut(),
            bInheritHandle: 0,
        };
        if unsafe { CreatePipe(&mut reader, &mut writer, &attributes, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            reader,
            writer: Some(writer),
        })
    }

    pub(crate) fn reader(&self) -> HANDLE {
        self.reader
    }

    /// Write the credential and close the write end so the child observes EOF.
    pub(crate) fn deliver(&mut self, credential: &[u8]) -> io::Result<()> {
        let writer = self.writer.take().ok_or_else(|| {
            io::Error::new(io::ErrorKind::AlreadyExists, "credential already delivered")
        })?;
        let mut written = 0u32;
        let result = (|| {
            let mut offset = 0;
            while offset < credential.len() {
                let chunk = &credential[offset..];
                if unsafe {
                    WriteFile(
                        writer,
                        chunk.as_ptr(),
                        chunk.len() as u32,
                        &mut written,
                        std::ptr::null_mut(),
                    )
                } == 0
                {
                    return Err(io::Error::last_os_error());
                }
                offset += written as usize;
            }
            Ok(())
        })();
        unsafe {
            CloseHandle(writer);
        }
        result
    }

    pub(crate) fn close_reader(&mut self) {
        let reader = std::mem::replace(&mut self.reader, std::ptr::null_mut());
        if !reader.is_null() {
            unsafe {
                CloseHandle(reader);
            }
        }
    }
}

impl io::Write for CredentialPipe {
    fn write(&mut self, buffer: &[u8]) -> io::Result<usize> {
        let writer = self
            .writer
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "credential pipe closed"))?;
        let mut written = 0u32;
        if unsafe {
            WriteFile(
                writer,
                buffer.as_ptr(),
                buffer.len() as u32,
                &mut written,
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(written as usize)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for CredentialPipe {
    fn drop(&mut self) {
        if let Some(writer) = self.writer.take() {
            unsafe {
                CloseHandle(writer);
            }
        }
        self.close_reader();
    }
}

pub(crate) struct SuspendedChild {
    process: HANDLE,
    thread: HANDLE,
    pub pid: u32,
}

// SAFETY: owns unique process/thread handles; moving them is sound.
unsafe impl Send for SuspendedChild {}

impl SuspendedChild {
    /// Process handle for identity capture. The handle stays owned by this
    /// value; do not close it.
    pub(crate) fn handle(&self) -> HANDLE {
        self.process
    }

    /// Resume the primary thread. The job must already own the process, so the
    /// first instruction cannot escape it.
    pub(crate) fn resume(mut self) -> io::Result<RunningChild> {
        let resumed = unsafe { ResumeThread(self.thread) };
        if resumed == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        unsafe {
            CloseHandle(self.thread);
        }
        self.thread = std::ptr::null_mut();
        let process = std::mem::replace(&mut self.process, std::ptr::null_mut());
        Ok(RunningChild {
            process,
            pid: self.pid,
        })
    }
}

impl Drop for SuspendedChild {
    fn drop(&mut self) {
        if !self.thread.is_null() {
            unsafe {
                TerminateProcess(self.process, 1);
                CloseHandle(self.thread);
            }
        }
        if !self.process.is_null() {
            unsafe {
                CloseHandle(self.process);
            }
        }
    }
}

pub(crate) struct RunningChild {
    process: HANDLE,
    pub pid: u32,
}

// SAFETY: owns a unique process handle; moving it is sound.
unsafe impl Send for RunningChild {}

impl RunningChild {
    /// Process handle for identity checks. The handle stays owned by this value.
    pub(crate) fn handle(&self) -> HANDLE {
        self.process
    }

    pub(crate) fn wait(&self, timeout_ms: u32) -> io::Result<Option<u32>> {
        match unsafe { WaitForSingleObject(self.process, timeout_ms) } {
            WAIT_OBJECT_0 => {
                let mut code = 0u32;
                if unsafe { GetExitCodeProcess(self.process, &mut code) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Some(code))
            }
            WAIT_TIMEOUT => Ok(None),
            _ => Err(io::Error::last_os_error()),
        }
    }
}

impl Drop for RunningChild {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.process);
        }
    }
}

pub(crate) fn launch_suspended(
    spec: &LaunchSpec,
    job: &Job,
    stdin: Option<HANDLE>,
) -> io::Result<SuspendedChild> {
    let executable = wide_null(&spec.executable);
    let working_dir = wide_null(&spec.working_dir);
    let mut command_line = build_command_line(&spec.executable, &spec.arguments);
    command_line.push(0);
    let environment = build_environment_block(&spec.environment);

    let extended = stdin.is_some();
    let mut startup: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    startup.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
    startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;

    let inherited = match stdin {
        Some(reader) => Some(InheritableHandle::duplicate(reader)?),
        None => None,
    };
    let inherited_stdin = inherited
        .as_ref()
        .map_or(std::ptr::null_mut(), |handle| handle.0);
    let mut handle_list = [std::ptr::null_mut(); 1];
    if !inherited_stdin.is_null() {
        startup.StartupInfo.hStdInput = inherited_stdin;
        handle_list[0] = inherited_stdin;
    }

    let mut attributes = AttributeList::new()?;
    if extended {
        attributes.add_handle_list(&handle_list)?;
    }
    startup.lpAttributeList = attributes.list();

    let mut info: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let created = unsafe {
        CreateProcessW(
            executable.as_ptr(),
            command_line.as_mut_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            extended as i32,
            CREATE_SUSPENDED
                | CREATE_NO_WINDOW
                | EXTENDED_STARTUPINFO_PRESENT
                | CREATE_UNICODE_ENVIRONMENT,
            environment.as_ptr().cast(),
            working_dir.as_ptr(),
            std::ptr::addr_of!(startup).cast(),
            &mut info,
        )
    };
    if created == 0 {
        return Err(io::Error::last_os_error());
    }

    let child = SuspendedChild {
        process: info.hProcess,
        thread: info.hThread,
        pid: info.dwProcessId,
    };
    if let Err(error) = job.assign(info.hProcess) {
        drop(child);
        return Err(error);
    }
    Ok(child)
}

/// Temporary inheritable duplicate of the private pipe reader. It exists only
/// around `CreateProcessW`; the process at rest holds no inheritable credential
/// handle, so unrelated concurrent spawns cannot leak it.
struct InheritableHandle(HANDLE);

impl InheritableHandle {
    fn duplicate(source: HANDLE) -> io::Result<Self> {
        let process = unsafe { GetCurrentProcess() };
        let mut duplicate: HANDLE = std::ptr::null_mut();
        if unsafe {
            DuplicateHandle(
                process,
                source,
                process,
                &mut duplicate,
                0,
                1,
                DUPLICATE_SAME_ACCESS,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(duplicate))
    }
}

impl Drop for InheritableHandle {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

struct AttributeList {
    buffer: Vec<usize>,
    initialized: bool,
}

impl AttributeList {
    fn new() -> io::Result<Self> {
        let mut size = 0usize;
        unsafe {
            InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size);
        }
        if size == 0 {
            return Err(io::Error::last_os_error());
        }
        let words = size.div_ceil(size_of::<usize>());
        let mut buffer = vec![0usize; words];
        if unsafe { InitializeProcThreadAttributeList(buffer.as_mut_ptr().cast(), 1, 0, &mut size) }
            == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            buffer,
            initialized: true,
        })
    }

    fn list(&self) -> *mut std::ffi::c_void {
        self.buffer.as_ptr().cast_mut().cast()
    }

    fn add_handle_list(&mut self, handles: &[HANDLE]) -> io::Result<()> {
        if unsafe {
            UpdateProcThreadAttribute(
                self.list(),
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                handles.as_ptr().cast(),
                std::mem::size_of_val(handles),
                std::ptr::null_mut(),
                std::ptr::null(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

impl Drop for AttributeList {
    fn drop(&mut self) {
        if self.initialized {
            unsafe {
                DeleteProcThreadAttributeList(self.list());
            }
        }
    }
}

fn wide_null(value: &OsStr) -> Vec<u16> {
    let mut wide: Vec<u16> = value.encode_wide().collect();
    wide.push(0);
    wide
}

fn build_command_line(executable: &OsStr, arguments: &[OsString]) -> Vec<u16> {
    let mut line = Vec::new();
    append_quoted(&mut line, executable);
    for argument in arguments {
        line.push(b' ' as u16);
        append_quoted(&mut line, argument);
    }
    line
}

/// MSVC argument quoting: backslashes are literal unless they precede a quote;
/// trailing backslashes before the closing quote are doubled.
fn append_quoted(line: &mut Vec<u16>, argument: &OsStr) {
    let units: Vec<u16> = argument.encode_wide().collect();
    let needs_quotes =
        units.is_empty() || units.iter().any(|unit| matches!(unit, 0x20 | 0x09 | 0x22));
    if !needs_quotes {
        line.extend_from_slice(&units);
        return;
    }
    line.push(b'"' as u16);
    let mut backslashes = 0usize;
    for unit in units {
        if unit == b'\\' as u16 {
            backslashes += 1;
        } else if unit == b'"' as u16 {
            line.extend(std::iter::repeat_n(b'\\' as u16, backslashes * 2 + 1));
            line.push(b'"' as u16);
            backslashes = 0;
        } else {
            line.extend(std::iter::repeat_n(b'\\' as u16, backslashes));
            line.push(unit);
            backslashes = 0;
        }
    }
    line.extend(std::iter::repeat_n(b'\\' as u16, backslashes * 2));
    line.push(b'"' as u16);
}

/// Explicit environment block: sorted case-insensitively, `KEY=VALUE` entries,
/// double-null terminated. Nothing is inherited from the parent process.
fn build_environment_block(environment: &[(OsString, OsString)]) -> Vec<u16> {
    let mut entries: Vec<(String, &OsString, &OsString)> = environment
        .iter()
        .map(|(key, value)| (key.to_string_lossy().to_ascii_uppercase(), key, value))
        .collect();
    entries.sort_by(|left, right| left.0.cmp(&right.0));
    let mut block = Vec::new();
    if entries.is_empty() {
        block.push(0);
    }
    for (_, key, value) in entries {
        block.extend(key.encode_wide());
        block.push(b'=' as u16);
        block.extend(value.encode_wide());
        block.push(0);
    }
    block.push(0);
    block
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::path::Path;
    use std::process::Command;
    use tempfile::tempdir;
    use windows_sys::Win32::Foundation::{GetHandleInformation, HANDLE_FLAG_INHERIT};

    fn current_environment() -> Vec<(OsString, OsString)> {
        std::env::vars_os().collect()
    }

    fn cmd_spec(working_dir: &Path, arguments: &[&str]) -> LaunchSpec {
        let root = std::env::var_os("SystemRoot").expect("SystemRoot");
        LaunchSpec {
            executable: std::path::Path::new(&root)
                .join("System32")
                .join("cmd.exe")
                .into(),
            arguments: arguments.iter().map(OsString::from).collect(),
            working_dir: working_dir.as_os_str().to_owned(),
            environment: current_environment(),
        }
    }

    #[test]
    fn suspended_child_runs_nothing_until_resumed() {
        let temp = tempdir().unwrap();
        let job = Job::new().unwrap();
        let child = launch_suspended(
            &cmd_spec(temp.path(), &["/d", "/c", "echo ok>out.txt"]),
            &job,
            None,
        )
        .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(300));
        assert!(!temp.path().join("out.txt").exists());
        let running = child.resume().unwrap();
        assert_eq!(running.wait(10_000).unwrap(), Some(0));
        assert_eq!(
            fs::read_to_string(temp.path().join("out.txt"))
                .unwrap()
                .trim(),
            "ok"
        );
    }

    #[test]
    fn credential_arrives_on_the_inherited_stdin_pipe() {
        let temp = tempdir().unwrap();
        let script = temp.path().join("probe.cmd");
        fs::write(
            &script,
            "@echo off\r\nset /p v=\r\nif \"%v%\"==\"sekret\" (exit /b 0) else (exit /b 3)\r\n",
        )
        .unwrap();
        let job = Job::new().unwrap();
        let mut pipe = CredentialPipe::new().unwrap();
        let child = launch_suspended(
            &cmd_spec(temp.path(), &["/d", "/c", script.to_str().unwrap()]),
            &job,
            Some(pipe.reader()),
        )
        .unwrap();
        pipe.close_reader();
        pipe.deliver(b"sekret\r\n").unwrap();
        let running = child.resume().unwrap();
        assert_eq!(running.wait(10_000).unwrap(), Some(0));
    }

    #[test]
    fn the_private_reader_is_never_inheritable_at_rest() {
        let pipe = CredentialPipe::new().unwrap();
        let mut flags = 0u32;
        assert_ne!(
            unsafe { GetHandleInformation(pipe.reader(), &mut flags) },
            0
        );
        assert_eq!(flags & HANDLE_FLAG_INHERIT, 0);
    }

    #[test]
    fn concurrent_plain_spawns_do_not_disturb_credential_delivery() {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let spawner = {
            let stop = stop.clone();
            std::thread::spawn(move || {
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let _ = Command::new("cmd").args(["/d", "/c", "exit"]).spawn();
                }
            })
        };
        for _ in 0..5 {
            let temp = tempdir().unwrap();
            let script = temp.path().join("probe.cmd");
            fs::write(
                &script,
                "@echo off\r\nset /p v=\r\nif \"%v%\"==\"sekret\" (exit /b 0) else (exit /b 3)\r\n",
            )
            .unwrap();
            let job = Job::new().unwrap();
            let mut pipe = CredentialPipe::new().unwrap();
            let child = launch_suspended(
                &cmd_spec(temp.path(), &["/d", "/c", script.to_str().unwrap()]),
                &job,
                Some(pipe.reader()),
            )
            .unwrap();
            pipe.close_reader();
            pipe.deliver(b"sekret\r\n").unwrap();
            assert_eq!(child.resume().unwrap().wait(10_000).unwrap(), Some(0));
        }
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        spawner.join().unwrap();
    }

    #[test]
    fn quoting_matches_msvc_rules() {
        let cases = [
            ("plain", "plain"),
            ("", "\"\""),
            ("a b", "\"a b\""),
            ("a\"b", "\"a\\\"b\""),
            (r"a\b", r"a\b"),
            (r"a\\", r"a\\"),
            ("a\\ b", "\"a\\ b\""),
            (r"C:\dir with space\", "\"C:\\dir with space\\\\\""),
        ];
        for (input, expected) in cases {
            let line = build_command_line(OsStr::new(input), &[]);
            assert_eq!(String::from_utf16(&line).unwrap(), expected, "{input:?}");
        }
    }

    #[test]
    fn environment_block_is_sorted_and_double_null_terminated() {
        let environment = vec![
            (OsString::from("Path"), OsString::from("x")),
            (OsString::from("Alpha"), OsString::from("1")),
        ];
        let block = build_environment_block(&environment);
        let text = String::from_utf16(&block[..block.len() - 1]).unwrap();
        assert_eq!(text, "Alpha=1\0Path=x\0");
        assert_eq!(*block.last().unwrap(), 0);

        let empty = build_environment_block(&[]);
        assert_eq!(empty, vec![0, 0]);
    }

    #[test]
    fn launch_failure_reports_an_error() {
        let temp = tempdir().unwrap();
        let job = Job::new().unwrap();
        let spec = LaunchSpec {
            executable: OsString::from("definitely-not-a-real-executable"),
            arguments: Vec::new(),
            working_dir: temp.path().as_os_str().to_owned(),
            environment: Vec::new(),
        };
        assert!(launch_suspended(&spec, &job, None).is_err());
    }
}

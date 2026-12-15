//! Per-session Windows ConPTY and Job ownership.

use std::{
    ffi::{c_void, OsStr, OsString},
    fs::File,
    io::{self, Read},
    mem::{size_of, size_of_val},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
    ptr::{null, null_mut},
    thread::{self, JoinHandle},
};

use windows_sys::Win32::{
    Foundation::{ERROR_BROKEN_PIPE, ERROR_NO_DATA, HANDLE, WAIT_FAILED, WAIT_OBJECT_0},
    Globalization::{CompareStringOrdinal, CSTR_EQUAL},
    Storage::FileSystem::WriteFile,
    System::{
        Console::{ClosePseudoConsole, CreatePseudoConsole, ResizePseudoConsole, COORD, HPCON},
        Environment::{FreeEnvironmentStringsW, GetEnvironmentStringsW},
        JobObjects::{
            CreateJobObjectW, IsProcessInJob, JobObjectBasicAccountingInformation,
            JobObjectExtendedLimitInformation, QueryInformationJobObject, SetInformationJobObject,
            TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        },
        Pipes::{CreatePipe, SetNamedPipeHandleState, PIPE_NOWAIT},
        Threading::{
            CreateProcessW, DeleteProcThreadAttributeList, GetExitCodeProcess,
            InitializeProcThreadAttributeList, ResumeThread, TerminateProcess,
            UpdateProcThreadAttribute, WaitForSingleObject, CREATE_SUSPENDED,
            CREATE_UNICODE_ENVIRONMENT, EXTENDED_STARTUPINFO_PRESENT, LPPROC_THREAD_ATTRIBUTE_LIST,
            PROCESS_INFORMATION, PROC_THREAD_ATTRIBUTE_JOB_LIST,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE, STARTF_USESTDHANDLES, STARTUPINFOEXW,
        },
    },
};

fn check(result: i32) -> io::Result<()> {
    if result == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

fn check_hr(result: i32) -> io::Result<()> {
    if result < 0 {
        Err(io::Error::other(format!("ConPTY HRESULT {result:#010x}")))
    } else {
        Ok(())
    }
}

fn pipe() -> io::Result<(OwnedHandle, OwnedHandle)> {
    let (mut read, mut write) = (null_mut(), null_mut());
    check(unsafe { CreatePipe(&mut read, &mut write, null(), 0) })?;
    // SAFETY: CreatePipe returned two owned kernel handles.
    Ok(unsafe {
        (
            OwnedHandle::from_raw_handle(read),
            OwnedHandle::from_raw_handle(write),
        )
    })
}

struct Console {
    handle: HPCON,
    reader: Option<JoinHandle<()>>,
}

impl Console {
    fn new(
        cols: u16,
        rows: u16,
        mut output: impl FnMut(&[u8]) + Send + 'static,
    ) -> io::Result<(Self, OwnedHandle)> {
        let (input_read, input_write) = pipe()?;
        let (output_read, output_write) = pipe()?;
        check(unsafe {
            SetNamedPipeHandleState(input_write.as_raw_handle(), &PIPE_NOWAIT, null(), null())
        })?;
        // ClosePseudoConsole can wait for its last output. Drain before any fallible
        // process setup, and keep draining until the pseudoconsole closes its pipe.
        let reader = thread::Builder::new()
            .name("agent-terminal-output".into())
            .spawn(move || {
                let mut file = File::from(output_read);
                let mut bytes = [0; 8192];
                loop {
                    match file.read(&mut bytes) {
                        Ok(0) => break,
                        Ok(count) => output(&bytes[..count]),
                        Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                        Err(_) => break,
                    }
                }
            })?;
        let mut handle = 0;
        let result = check_hr(unsafe {
            CreatePseudoConsole(
                COORD {
                    X: cols as i16,
                    Y: rows as i16,
                },
                input_read.as_raw_handle(),
                output_write.as_raw_handle(),
                0,
                &mut handle,
            )
        });
        drop(output_write);
        if let Err(error) = result {
            let _ = reader.join();
            return Err(error);
        }
        Ok((
            Self {
                handle,
                reader: Some(reader),
            },
            input_write,
        ))
    }

    fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        check_hr(unsafe {
            ResizePseudoConsole(
                self.handle,
                COORD {
                    X: cols as i16,
                    Y: rows as i16,
                },
            )
        })
    }
}

impl Drop for Console {
    fn drop(&mut self) {
        unsafe { ClosePseudoConsole(self.handle) };
        // Scope the read lifetime to this console even on Windows versions where
        // ClosePseudoConsole returns before conhost has finished shutting down.
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}

struct Attributes(Vec<usize>);

impl Attributes {
    fn new() -> io::Result<Self> {
        let mut bytes = 0;
        unsafe { InitializeProcThreadAttributeList(null_mut(), 2, 0, &mut bytes) };
        if bytes == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut memory = vec![0usize; bytes.div_ceil(size_of::<usize>())];
        check(unsafe {
            InitializeProcThreadAttributeList(memory.as_mut_ptr().cast(), 2, 0, &mut bytes)
        })?;
        Ok(Self(memory))
    }

    fn ptr(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.0.as_mut_ptr().cast()
    }

    fn set(&mut self, name: u32, value: *const c_void, size: usize) -> io::Result<()> {
        check(unsafe {
            UpdateProcThreadAttribute(
                self.ptr(),
                0,
                name as usize,
                value,
                size,
                null_mut(),
                null(),
            )
        })
    }
}

impl Drop for Attributes {
    fn drop(&mut self) {
        unsafe { DeleteProcThreadAttributeList(self.ptr()) };
    }
}

pub(super) struct Pty {
    // Fields drop in declaration order: kill a leftover process tree and close
    // input before closing the console and joining its drain.
    job: OwnedHandle,
    input: OwnedHandle,
    console: Console,
    process: OwnedHandle,
}

#[derive(Default)]
pub(super) struct EnvOverrides {
    pub(super) set: Vec<(OsString, OsString)>,
    pub(super) remove: Vec<OsString>,
}

impl Pty {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn start(
        program: &Path,
        args: &[OsString],
        cwd: &Path,
        path: &OsStr,
        env: &EnvOverrides,
        cols: u16,
        rows: u16,
        output: impl FnMut(&[u8]) + Send + 'static,
    ) -> io::Result<Self> {
        let application = wide_null(program.as_os_str());
        let directory = wide_null(cwd.as_os_str());
        let mut command = Vec::new();
        quote(&mut command, program.as_os_str());
        for arg in args {
            command.push(u16::from(b' '));
            quote(&mut command, arg);
        }
        command.push(0);
        let environment = environment(path, env)?;
        let raw_job = unsafe { CreateJobObjectW(null(), null()) };
        if raw_job.is_null() {
            return Err(io::Error::last_os_error());
        }
        let job = unsafe { OwnedHandle::from_raw_handle(raw_job) };
        let mut limit = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limit.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        check(unsafe {
            SetInformationJobObject(
                raw_job,
                JobObjectExtendedLimitInformation,
                (&limit as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                size_of_val(&limit) as u32,
            )
        })?;
        let (console, input) = Console::new(cols, rows, output)?;
        let mut attributes = Attributes::new()?;
        // This attribute takes the HPCON value, not the address of the value.
        attributes.set(
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
            console.handle as *const c_void,
            size_of::<HPCON>(),
        )?;
        attributes.set(
            PROC_THREAD_ATTRIBUTE_JOB_LIST,
            (&raw_job as *const HANDLE).cast(),
            size_of::<HANDLE>(),
        )?;
        let mut startup = STARTUPINFOEXW::default();
        startup.StartupInfo.cb = size_of_val(&startup) as u32;
        // Explicit NULL standard handles let the pseudoconsole supply all three.
        // Otherwise Windows can copy the parent's redirected standard handles.
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        startup.lpAttributeList = attributes.ptr();
        let mut info = PROCESS_INFORMATION::default();
        check(unsafe {
            CreateProcessW(
                application.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                0,
                CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED | EXTENDED_STARTUPINFO_PRESENT,
                environment.as_ptr().cast(),
                directory.as_ptr(),
                &startup.StartupInfo,
                &mut info,
            )
        })?;
        let process = unsafe { OwnedHandle::from_raw_handle(info.hProcess) };
        let thread = unsafe { OwnedHandle::from_raw_handle(info.hThread) };
        let pty = Self {
            job,
            input,
            console,
            process,
        };
        let mut member = 0;
        if let Err(error) = check(unsafe { IsProcessInJob(info.hProcess, raw_job, &mut member) }) {
            unsafe { TerminateProcess(info.hProcess, 1) }; // Still suspended.
            return Err(error);
        }
        if member == 0 {
            unsafe { TerminateProcess(info.hProcess, 1) };
            return Err(io::Error::other(
                "suspended terminal process is outside its Job",
            ));
        }
        if unsafe { ResumeThread(thread.as_raw_handle()) } == u32::MAX {
            return Err(io::Error::last_os_error());
        }
        Ok(pty)
    }

    pub(super) fn write(&self, bytes: &[u8]) -> io::Result<usize> {
        let mut written = 0;
        let result = check(unsafe {
            WriteFile(
                self.input.as_raw_handle(),
                bytes.as_ptr(),
                bytes.len() as u32,
                &mut written,
                null_mut(),
            )
        });
        match result {
            Ok(()) => Ok(written as usize),
            Err(error)
                if matches!(
                    error.raw_os_error().map(|code| code as u32),
                    Some(ERROR_NO_DATA | ERROR_BROKEN_PIPE)
                ) =>
            {
                Ok(0)
            }
            Err(error) => Err(error),
        }
    }

    pub(super) fn resize(&self, cols: u16, rows: u16) -> io::Result<()> {
        self.console.resize(cols, rows)
    }

    pub(super) fn try_exit(&self) -> io::Result<Option<u32>> {
        let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
        check(unsafe {
            QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectBasicAccountingInformation,
                (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                size_of_val(&info) as u32,
                null_mut(),
            )
        })?;
        if info.ActiveProcesses != 0 {
            return Ok(None);
        }
        match unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) } {
            WAIT_OBJECT_0 => {
                let mut code = 0;
                check(unsafe { GetExitCodeProcess(self.process.as_raw_handle(), &mut code) })?;
                Ok(Some(code))
            }
            WAIT_FAILED => Err(io::Error::last_os_error()),
            _ => Ok(None),
        }
    }

    pub(super) fn terminate(&self) -> io::Result<()> {
        check(unsafe { TerminateJobObject(self.job.as_raw_handle(), 1) })
    }
}

fn wide_null(value: &OsStr) -> Vec<u16> {
    value.encode_wide().chain([0]).collect()
}

fn quote(out: &mut Vec<u16>, value: &OsStr) {
    const QUOTE: u16 = b'"' as u16;
    const SLASH: u16 = b'\\' as u16;
    out.push(QUOTE);
    let mut slashes = 0;
    for unit in value.encode_wide() {
        if unit == SLASH {
            slashes += 1;
            continue;
        }
        out.extend(std::iter::repeat_n(
            SLASH,
            if unit == QUOTE {
                2 * slashes + 1
            } else {
                slashes
            },
        ));
        out.push(unit);
        slashes = 0;
    }
    out.extend(std::iter::repeat_n(SLASH, 2 * slashes));
    out.push(QUOTE);
}

struct Environment(*mut u16);
impl Drop for Environment {
    fn drop(&mut self) {
        unsafe { FreeEnvironmentStringsW(self.0) };
    }
}

fn environment(path: &OsStr, overrides: &EnvOverrides) -> io::Result<Vec<u16>> {
    let raw = unsafe { GetEnvironmentStringsW() };
    if raw.is_null() {
        return Err(io::Error::last_os_error());
    }
    let owner = Environment(raw);
    let path: Vec<_> = "PATH=".encode_utf16().chain(path.encode_wide()).collect();
    let mut entries = vec![path.as_slice()];
    let mut start = owner.0;
    // SAFETY: this API returns an owned double-NUL-terminated UTF-16 block.
    unsafe {
        while *start != 0 {
            let mut end = start;
            while *end != 0 {
                end = end.add(1);
            }
            let entry = std::slice::from_raw_parts(start, end.offset_from(start) as usize);
            let overridden = overrides
                .set
                .iter()
                .map(|(key, _)| key)
                .chain(overrides.remove.iter())
                .any(|key| matches_key(entry, key));
            if !overridden && compare_name(entry, &path) != std::cmp::Ordering::Equal {
                entries.push(entry);
            }
            start = end.add(1);
        }
    }
    let mut set_entries = Vec::with_capacity(overrides.set.len());
    for (key, value) in &overrides.set {
        set_entries.push(environment_entry(key, value)?);
    }
    entries.extend(set_entries.iter().map(Vec::as_slice));
    entries.sort_unstable_by(|a, b| compare_name(a, b));
    let mut block =
        Vec::with_capacity(1 + entries.iter().map(|entry| entry.len() + 1).sum::<usize>());
    for entry in entries {
        block.extend_from_slice(entry);
        block.push(0);
    }
    block.push(0);
    Ok(block)
}

fn environment_entry(key: &OsStr, value: &OsStr) -> io::Result<Vec<u16>> {
    let key: Vec<u16> = key.encode_wide().collect();
    let value: Vec<u16> = value.encode_wide().collect();
    if key.is_empty() || key.iter().chain(&value).any(|&unit| unit == 0) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid environment entry",
        ));
    }
    if key.contains(&u16::from(b'=')) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "environment name contains '='",
        ));
    }
    let mut entry = Vec::with_capacity(key.len() + value.len() + 1);
    entry.extend_from_slice(&key);
    entry.push(u16::from(b'='));
    entry.extend_from_slice(&value);
    Ok(entry)
}

fn matches_key(entry: &[u16], key: &OsStr) -> bool {
    let mut prefix: Vec<u16> = key.encode_wide().collect();
    if prefix.is_empty() || prefix.contains(&u16::from(b'=')) {
        return false;
    }
    prefix.push(u16::from(b'='));
    compare_name(entry, &prefix) == std::cmp::Ordering::Equal
}

fn compare_name(a: &[u16], b: &[u16]) -> std::cmp::Ordering {
    fn name_len(entry: &[u16]) -> i32 {
        // An inherited per-drive working directory starts with '=' (e.g. '=C:').
        (entry[1..]
            .iter()
            .position(|&c| c == u16::from(b'='))
            .map_or(entry.len(), |i| i + 1)) as i32
    }
    unsafe { CompareStringOrdinal(a.as_ptr(), name_len(a), b.as_ptr(), name_len(b), 1) }
        .cmp(&CSTR_EQUAL)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(block: &[u16]) -> Vec<String> {
        block
            .split(|&unit| unit == 0)
            .filter(|entry| !entry.is_empty())
            .map(String::from_utf16_lossy)
            .collect()
    }

    #[test]
    fn environment_applies_and_removes_overrides() {
        let key = "CLASHO_TEST_PTY_OVERRIDE";
        let path = OsStr::new("C:\\test-path");
        let overrides = EnvOverrides {
            set: vec![(OsString::from(key), OsString::from("managed"))],
            remove: vec![OsString::from("PATH")],
        };

        let block = environment(path, &overrides).expect("environment");
        let entries = entries(&block);

        assert_eq!(
            entries
                .iter()
                .filter(|entry| entry.eq_ignore_ascii_case("PATH=C:\\test-path"))
                .count(),
            1
        );
        assert_eq!(
            entries
                .iter()
                .filter(|entry| entry.eq_ignore_ascii_case("CLASHO_TEST_PTY_OVERRIDE=managed"))
                .count(),
            1
        );
    }

    #[test]
    fn environment_rejects_invalid_names_and_values() {
        let key = OsString::from("BAD=KEY");
        assert!(environment_entry(&key, OsStr::new("value")).is_err());
        assert!(environment_entry(OsStr::new(""), OsStr::new("value")).is_err());
        assert!(environment_entry(OsStr::new("GOOD"), OsStr::new("bad\0value")).is_err());
    }

    /// The product `pi_environment` overrides actually reach a real child
    /// process started under ConPTY. The command is inert and only prints two
    /// environment values; it does not launch Pi or any agent tool.
    #[test]
    fn a_real_child_prints_the_managed_pi_environment() {
        use std::{
            sync::{Arc, Mutex},
            time::{Duration, Instant},
        };

        let sink = Arc::new(Mutex::new(Vec::<u8>::new()));
        let collected = Arc::clone(&sink);
        let managed = super::super::pi_environment(
            Some(Path::new(r"C:\managed\launch")),
            Some("synthetic-caller-key-7f3a"),
        );
        let args = [
            OsString::from("-NoProfile"),
            OsString::from("-NonInteractive"),
            OsString::from("-Command"),
            OsString::from(
                r#"Write-Output "PI_CODING_AGENT_DIR=$env:PI_CODING_AGENT_DIR"; Write-Output "CLASHO_CALLER_KEY=$env:CLASHO_CALLER_KEY""#,
            ),
        ];
        let pty = Pty::start(
            Path::new(r"C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe"),
            &args,
            Path::new(r"C:\Windows\System32"),
            OsStr::new(r"C:\Windows\System32;C:\Windows"),
            &managed,
            80,
            24,
            move |bytes| collected.lock().unwrap().extend_from_slice(bytes),
        )
        .expect("start inert PowerShell under ConPTY");

        let deadline = Instant::now() + Duration::from_secs(15);
        let mut exit = None;
        while Instant::now() < deadline {
            exit = pty.try_exit().expect("query child exit");
            if exit.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        drop(pty);
        let output = String::from_utf8_lossy(&sink.lock().unwrap()).into_owned();
        assert_eq!(
            exit,
            Some(0),
            "the env-printing PowerShell command must exit cleanly; output: {output:?}"
        );
        assert!(
            output.contains(r"PI_CODING_AGENT_DIR=C:\managed\launch"),
            "child did not receive the managed agent dir: {output}"
        );
        assert!(
            output.contains("CLASHO_CALLER_KEY=synthetic-caller-key-7f3a"),
            "child did not receive the caller key through its environment: {output}"
        );
    }
}

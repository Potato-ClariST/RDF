use super::*;
use std::marker::PhantomData;

fn pipe(child_reads: bool) -> Result<(OwnedHandle, File)> {
    let security = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: null_mut(),
        bInheritHandle: 1,
    };
    let (mut r, mut w) = (null_mut(), null_mut());
    // SAFETY: CreatePipe returns two new handles. Only the end intended
    // for the renderer is inheritable and goes into the explicit handle list.
    unsafe {
        ok(CreatePipe(&mut r, &mut w, &security, 0))?;
        let (child, parent) = if child_reads {
            (own(r)?, own(w)?)
        } else {
            (own(w)?, own(r)?)
        };
        ok(SetHandleInformation(
            parent.as_raw_handle(),
            HANDLE_FLAG_INHERIT,
            0,
        ))?;
        Ok((child, File::from(parent)))
    }
}

fn job() -> Result<OwnedHandle> {
    // SAFETY: structures have the correct Win32 layout and lifetime for
    // synchronous configuration of a private, non-inherited job handle.
    unsafe {
        let handle = own(CreateJobObjectW(null(), null()))?;
        let limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
            BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
                ActiveProcessLimit: 1,
                LimitFlags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                    | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
                    | JOB_OBJECT_LIMIT_PROCESS_MEMORY,
                ..Default::default()
            },
            ProcessMemoryLimit: 512 * 1024 * 1024,
            ..Default::default()
        };
        ok(SetInformationJobObject(
            handle.as_raw_handle(),
            JobObjectExtendedLimitInformation,
            std::ptr::from_ref(&limits).cast(),
            size_of_val(&limits) as u32,
        ))?;
        let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
            UIRestrictionsClass: JOB_OBJECT_UILIMIT_DESKTOP
                | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
                | JOB_OBJECT_UILIMIT_EXITWINDOWS
                | JOB_OBJECT_UILIMIT_GLOBALATOMS
                | JOB_OBJECT_UILIMIT_HANDLES
                | JOB_OBJECT_UILIMIT_READCLIPBOARD
                | JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS
                | JOB_OBJECT_UILIMIT_WRITECLIPBOARD,
        };
        ok(SetInformationJobObject(
            handle.as_raw_handle(),
            JobObjectBasicUIRestrictions,
            std::ptr::from_ref(&ui).cast(),
            size_of_val(&ui) as u32,
        ))?;
        Ok(handle)
    }
}

struct Attributes<'a> {
    words: Vec<usize>,
    lifetime: PhantomData<&'a ()>,
}

impl<'a> Attributes<'a> {
    fn new(count: u32) -> Result<Self> {
        let mut len = 0;
        // SAFETY: sizing call followed by an aligned, initialized buffer.
        unsafe {
            InitializeProcThreadAttributeList(null_mut(), count, 0, &mut len);
            ensure!((1..=65536).contains(&len), "無法初始化隔離程序屬性");
            let mut words = vec![0usize; len.div_ceil(size_of::<usize>())];
            ok(InitializeProcThreadAttributeList(
                words.as_mut_ptr().cast(),
                count,
                0,
                &mut len,
            ))?;
            Ok(Self {
                words,
                lifetime: PhantomData,
            })
        }
    }

    fn raw(&mut self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        self.words.as_mut_ptr().cast()
    }

    fn set<T>(&mut self, kind: u32, value: &'a T) -> Result<()> {
        // SAFETY: the value is retained through list destruction, including
        // the CreateProcessW call that consumes these process attributes.
        unsafe {
            ok(UpdateProcThreadAttribute(
                self.raw(),
                0,
                kind as usize,
                std::ptr::from_ref(value).cast(),
                size_of::<T>(),
                null_mut(),
                null(),
            ))?;
        }
        Ok(())
    }
}

impl Drop for Attributes<'_> {
    fn drop(&mut self) {
        // SAFETY: the initialized backing vector still lives here.
        unsafe { DeleteProcThreadAttributeList(self.raw()) }
    }
}

fn environment() -> Result<Vec<u16>> {
    let mut dir = vec![0u16; 32768];
    // SAFETY: GetSystemWindowsDirectoryW is given the buffer's exact capacity.
    let n = unsafe { GetSystemWindowsDirectoryW(dir.as_mut_ptr(), dir.len() as u32) } as usize;
    ensure!(n > 0 && n < dir.len(), "無法讀取 Windows 系統目錄");
    // Windows resolves an AppContainer's profile using LOCALAPPDATA, even
    // with an explicit current directory. It redirects this variable for
    // the child. Never inherit the full environment of the host process.
    let base = std::env::var_os("LOCALAPPDATA").context("未能找到 Windows 應用程式資料夾")?;
    ensure!(
        Path::new(&base).is_absolute(),
        "Windows 應用程式資料夾路徑無效"
    );
    let system = OsString::from_wide(&dir[..n]);
    let temp = Path::new(&base).join("Temp");
    let mut block = Vec::new();
    for (name, value) in [
        ("LOCALAPPDATA=", base.as_os_str()),
        ("SystemRoot=", system.as_os_str()),
        ("TEMP=", temp.as_os_str()),
        ("TMP=", temp.as_os_str()),
        ("windir=", system.as_os_str()),
    ] {
        let mut entry = OsString::from(name);
        entry.push(value);
        block.extend(wide(entry)?);
    }
    block.push(0);
    Ok(block)
}

pub(in crate::guard) struct Child {
    job: OwnedHandle,
    process: OwnedHandle,
    finished: bool,
}

impl Child {
    pub(in crate::guard) fn start(deployment: &Deployment) -> Result<(Self, File, File)> {
        let exe = deployment.program();
        let program = wide(&exe)?;
        let cwd = wide(exe.parent().context("無法啟動隔離程序")?)?;
        let mut command = wide(format!("RDFGuard.exe {}", crate::guard::SWITCH))?;
        let env = environment()?;
        let (read, output) = pipe(true)?;
        let (write, input) = pipe(false)?;
        let handle_list = [read.as_raw_handle(), write.as_raw_handle()];
        let job = job()?;
        let jobs = [job.as_raw_handle()];
        let capabilities = SECURITY_CAPABILITIES {
            AppContainerSid: deployment.sid,
            ..Default::default()
        };
        let lpac = PROCESS_CREATION_ALL_APPLICATION_PACKAGES_OPT_OUT;
        let children = PROCESS_CREATION_CHILD_PROCESS_RESTRICTED;
        let mut attrs = Attributes::new(5)?;
        attrs.set(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &capabilities)?;
        attrs.set(PROC_THREAD_ATTRIBUTE_ALL_APPLICATION_PACKAGES_POLICY, &lpac)?;
        attrs.set(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, &children)?;
        attrs.set(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, &handle_list)?;
        attrs.set(PROC_THREAD_ATTRIBUTE_JOB_LIST, &jobs)?;
        let startup = STARTUPINFOEXW {
            StartupInfo: STARTUPINFOW {
                cb: size_of::<STARTUPINFOEXW>() as u32,
                dwFlags: STARTF_USESTDHANDLES | STARTF_USESHOWWINDOW,
                hStdInput: handle_list[0],
                hStdOutput: handle_list[1],
                hStdError: handle_list[1],
                ..Default::default()
            },
            lpAttributeList: attrs.raw(),
        };
        let mut info = PROCESS_INFORMATION::default();
        // SAFETY: all buffers and the unique profile SID live through process
        // creation. No user-provided path is in the worker's command line.
        let (process, thread) = unsafe {
            ok(CreateProcessW(
                program.as_ptr(),
                command.as_mut_ptr(),
                null(),
                null(),
                1,
                CREATE_SUSPENDED
                    | CREATE_NO_WINDOW
                    | CREATE_UNICODE_ENVIRONMENT
                    | EXTENDED_STARTUPINFO_PRESENT,
                env.as_ptr().cast(),
                cwd.as_ptr(),
                &startup.StartupInfo,
                &mut info,
            ))
            .context("無法啟動受限制的 Windows 程序")?;
            (own(info.hProcess)?, own(info.hThread)?)
        };
        drop(attrs);
        drop((read, write));
        let child = Self {
            job,
            process,
            finished: false,
        };
        verify_token(
            child.process.as_raw_handle(),
            child.job.as_raw_handle(),
            Some(deployment.sid),
        )?;
        // SAFETY: only the verified suspended child can be resumed here.
        ensure!(
            unsafe { ResumeThread(thread.as_raw_handle()) } == 1,
            "無法啟動已驗證的隔離程序"
        );
        Ok((child, input, output))
    }

    pub(in crate::guard) fn stop(&mut self) -> Result<()> {
        if self.finished {
            return Ok(());
        }
        // SAFETY: this job contains only the renderer, never RDF itself.
        unsafe {
            // The session thread can finish its close record within one poll.
            // An unresponsive renderer must never delay cancellation indefinitely.
            if WaitForSingleObject(self.process.as_raw_handle(), 160) == WAIT_OBJECT_0 {
                #[cfg(test)]
                {
                    let mut code = 0;
                    if GetExitCodeProcess(self.process.as_raw_handle(), &mut code) != 0 {
                        eprintln!("Renderer exit code {code:#x}");
                    }
                }
                self.finished = true;
                return Ok(());
            }
            TerminateJobObject(self.job.as_raw_handle(), 1);
            if WaitForSingleObject(self.process.as_raw_handle(), 2500) != WAIT_OBJECT_0 {
                // Also cover an early failure while confirming assignment.
                TerminateProcess(self.process.as_raw_handle(), 1);
                ensure!(
                    WaitForSingleObject(self.process.as_raw_handle(), 2500) == WAIT_OBJECT_0,
                    "無法停止隔離程序"
                );
            }
        }
        self.finished = true;
        Ok(())
    }

    pub(in crate::guard) fn exited(&self) -> bool {
        // SAFETY: nonblocking check of the live process handle.
        unsafe { WaitForSingleObject(self.process.as_raw_handle(), 0) != WAIT_TIMEOUT }
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        let _ = self.stop();
    }
}

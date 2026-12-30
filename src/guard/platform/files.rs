use super::*;

const PROGRAM: &str = "RDFGuard.exe";
const LIBRARY: &str = "pdfium.dll";

fn drive(path: &Path) -> Result<u8> {
    let mut parts = path.components();
    let Some(Component::Prefix(prefix)) = parts.next() else {
        anyhow::bail!("請選擇本機磁碟上的檔案")
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = prefix.kind() else {
        anyhow::bail!("受限制模式無法開啟網路或裝置路徑")
    };
    ensure!(
        parts.next() == Some(Component::RootDir)
            && parts.all(
                |p| matches!(p,Component::Normal(s) if !s.encode_wide().any(|x|x==b':' as u16))
            ),
        "請使用完整的本機檔案路徑"
    );
    Ok(letter)
}

fn local_drive(path: &Path) -> Result<()> {
    let root = wide(format!("{}:\\", drive(path)? as char))?;
    // SAFETY: root is an absolute NUL-terminated drive path.
    ensure!(
        matches!(
            unsafe { GetDriveTypeW(root.as_ptr()) },
            DRIVE_FIXED | DRIVE_REMOVABLE
        ),
        "受限制閱覽只接受本機磁碟"
    );
    Ok(())
}

fn local_path(path: &Path) -> Result<()> {
    local_drive(path)?;
    let mut part = PathBuf::new();
    for component in path.components() {
        part.push(component);
        if matches!(component, Component::Normal(_)) {
            let attributes = fs::symlink_metadata(&part)?.file_attributes();
            ensure!(
                attributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE) == 0,
                "請先將檔案下載至本機，並選擇實際路徑"
            );
        }
    }
    Ok(())
}

fn disk_file(path: &Path) -> Result<File> {
    local_path(path)?;
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file() && metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT == 0,
        "請選擇一般檔案"
    );
    let mut name = vec![0u16; 32768];
    // SAFETY: File owns this handle and name is writable for the declared length.
    let n = unsafe {
        ensure!(
            GetFileType(file.as_raw_handle()) == FILE_TYPE_DISK,
            "無法確認本機磁碟"
        );
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            name.as_mut_ptr(),
            name.len() as u32,
            FILE_NAME_NORMALIZED | VOLUME_NAME_DOS,
        )
    } as usize;
    ensure!(n > 0 && n < name.len(), "無法確認本機檔案位置");
    local_drive(Path::new(&OsString::from_wide(&name[..n])))?;
    Ok(file)
}

pub(in crate::guard) fn open_local(path: &Path) -> Result<File> {
    let file = disk_file(path)?;
    ensure!(
        (1..=MAX_DOCUMENT as u64).contains(&file.metadata()?.len()),
        "受限制閱覽只接受 128 MiB 以內的非空白檔案"
    );
    Ok(file)
}

fn sid_text(sid: PSID) -> Result<String> {
    let mut text = null_mut();
    // SAFETY: the caller holds the token or AppContainer SID. The successful
    // conversion returns a NUL-terminated system allocation released here.
    unsafe {
        ok(ConvertSidToStringSidW(sid, &mut text))?;
        let mut len = 0;
        while *text.add(len) != 0 {
            len += 1;
        }
        let s = String::from_utf16(std::slice::from_raw_parts(text, len));
        LocalFree(text.cast());
        Ok(s?)
    }
}

fn create_directory(path: &Path, sid: PSID) -> Result<()> {
    let path = wide(path)?;
    let token = process_token(unsafe { GetCurrentProcess() }, TOKEN_QUERY)?;
    let user = token_data(&token, TokenUser)?;
    ensure!(
        size_of_val(user.as_slice()) >= size_of::<TOKEN_USER>(),
        "無法確認本機帳戶"
    );
    // SAFETY: GetTokenInformation writes a TOKEN_USER and its SID into user.
    let owner = sid_text(unsafe { (*user.as_ptr().cast::<TOKEN_USER>()).User.Sid })?;
    let identity = sid_text(sid)?;
    // The new directory alone receives a protected, inheritable DACL.
    // The session LPAC gets read/execute access to its two binary copies.
    let sddl = wide(format!(
        "D:P(A;OICI;FA;;;SY)(A;OICI;FA;;;{owner})(A;OICI;GRGX;;;{identity})"
    ))?;
    let mut descriptor = null_mut();
    // SAFETY: the descriptor lives until CreateDirectoryW returns. This
    // operation can only create a new directory, never alter an existing one.
    unsafe {
        ok(ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ))?;
        let security = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor,
            bInheritHandle: 0,
        };
        let result = ok(CreateDirectoryW(path.as_ptr(), &security));
        LocalFree(descriptor);
        result?;
    }
    Ok(())
}

fn copy_into(mut source: File, path: &Path) -> Result<()> {
    // Stream into a brand new file to inherit the private directory DACL
    // and avoid copying permissions or extra data streams from the source.
    let expected = source.metadata()?.len();
    let mut output = OpenOptions::new().write(true).create_new(true).open(path)?;
    ensure!(
        io::copy(&mut source, &mut output)? == expected && expected != 0,
        "隔離元件副本不完整"
    );
    output.sync_all()?;
    Ok(())
}

pub(in crate::guard) struct Deployment {
    name: Vec<u16>,
    directory: PathBuf,
    profile_created: bool,
    directory_created: bool,
    pub(super) sid: PSID,
}

impl Deployment {
    pub(in crate::guard) fn create(program: &Path, library: &Path, root: &Path) -> Result<Self> {
        let exe = disk_file(program).context("無法開啟 RDF 隔離程式")?;
        let dll = disk_file(library).context("無法開啟 RDF 隨附的 PDFium")?;
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(|_| anyhow::anyhow!("無法建立隔離工作名稱"))?;
        let bytes = u128::from_le_bytes(random);
        let name = format!("RDF.View.{bytes:032x}");
        local_path(root)?;
        let mut env = Self {
            name: wide(&name)?,
            directory: root.join(&name),
            profile_created: false,
            directory_created: false,
            sid: null_mut(),
        };
        let setup = (|| -> Result<()> {
            // SAFETY: create a new random identity with no capabilities.
            // Any collision is an error. Never derive/reuse/delete an existing profile.
            let hr = unsafe {
                CreateAppContainerProfile(
                    env.name.as_ptr(),
                    env.name.as_ptr(),
                    env.name.as_ptr(),
                    null(),
                    0,
                    &mut env.sid,
                )
            };
            ensure!(hr == S_OK, "無法建立臨時 Windows 隔離設定檔 ({hr:#x})");
            env.profile_created = true;
            ensure!(!env.sid.is_null(), "未能建立隔離身分");
            #[cfg(test)]
            eprintln!("RDF temporary profile {name} {}", sid_text(env.sid)?);
            create_directory(&env.directory, env.sid)?;
            env.directory_created = true;
            copy_into(exe, &env.program())?;
            copy_into(dll, &env.directory.join(LIBRARY))?;
            Ok(())
        })();
        if let Err(err) = setup {
            env.cleanup()?;
            return Err(err);
        }
        Ok(env)
    }

    pub(super) fn program(&self) -> PathBuf {
        self.directory.join(PROGRAM)
    }

    fn remove_copies(&mut self) -> io::Result<()> {
        if self.directory_created {
            for file in [PROGRAM, LIBRARY] {
                if let Err(e) = fs::remove_file(self.directory.join(file))
                    && e.kind() != io::ErrorKind::NotFound
                {
                    return Err(e);
                }
            }
            if let Err(e) = fs::remove_dir(&self.directory)
                && e.kind() != io::ErrorKind::NotFound
            {
                return Err(e);
            }
            self.directory_created = false;
        }
        Ok(())
    }

    pub(in crate::guard) fn cleanup(&mut self) -> Result<()> {
        // All process handles must be closed before removing the profile.
        for delay in [0, 50, 150, 400, 800] {
            if !self.directory_created && !self.profile_created {
                return Ok(());
            }
            if delay != 0 {
                std::thread::sleep(std::time::Duration::from_millis(delay));
            }
            let _ = self.remove_copies();
            // SAFETY: this exact profile was created by this session.
            if self.profile_created
                && unsafe { DeleteAppContainerProfile(self.name.as_ptr()) } == S_OK
            {
                self.profile_created = false;
            }
        }
        ensure!(
            !self.directory_created && !self.profile_created,
            "Windows 未能清理臨時隔離環境，請稍後重試。"
        );
        Ok(())
    }
}

impl Drop for Deployment {
    fn drop(&mut self) {
        let _ = self.cleanup();
        if !self.sid.is_null() {
            // SAFETY: CreateAppContainerProfile returns an owned SID.
            unsafe {
                FreeSid(self.sid);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexical_checks_accept_only_absolute_local_paths() {
        assert!(drive(Path::new(r"C:\file.pdf")).is_ok());
        for p in [
            r"\\server\folder\file.pdf",
            r"\\.\device",
            r"C:file.pdf",
            r"file.pdf",
            r"C:\doc.pdf:part",
            r"C:\..\file.pdf",
        ] {
            assert!(drive(Path::new(p)).is_err());
        }
    }
}

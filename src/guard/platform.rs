//! Windows isolation boundary for the dedicated renderer. No executable or
//! permission changes occur on the source paths, the app or the selected PDF.
use super::protocol::MAX_DOCUMENT;
use anyhow::{Context, Result, ensure};
use std::{
    ffi::{OsStr, OsString},
    fs::{self, File, OpenOptions},
    io,
    mem::{size_of, size_of_val},
    os::windows::{
        ffi::{OsStrExt, OsStringExt},
        fs::{MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Component, Path, PathBuf, Prefix},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, Isolation::*, *},
    Storage::FileSystem::*,
    System::{
        Console::*, JobObjects::*, LibraryLoader::*, Pipes::*, SystemInformation::*, Threading::*,
        WindowsProgramming::*,
    },
};

mod files;
mod process;
pub(super) use files::{Deployment, open_local};
pub(super) use process::Child;

fn wide(value: impl AsRef<OsStr>) -> Result<Vec<u16>> {
    let mut s = value.as_ref().encode_wide().collect::<Vec<_>>();
    ensure!(!s.contains(&0), "路徑含有無效字元");
    s.push(0);
    Ok(s)
}

fn ok(value: i32) -> io::Result<()> {
    if value == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}

/// Callers transfer only fresh kernel handles requiring CloseHandle.
unsafe fn own(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the caller passes a valid handle with unique ownership.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

fn process_token(process: HANDLE, access: TOKEN_ACCESS_MASK) -> Result<OwnedHandle> {
    let mut token = null_mut();
    // SAFETY: OpenProcessToken returns an independently owned token handle.
    unsafe {
        ok(OpenProcessToken(process, access, &mut token))?;
        Ok(own(token)?)
    }
}

/// DWORDs and records with pointers both require properly aligned storage.
/// Pointers in a token record point into its own buffer. Keep the buffer alive.
fn token_data(token: &OwnedHandle, class: TOKEN_INFORMATION_CLASS) -> Result<Vec<usize>> {
    let mut n = 0;
    // SAFETY: the first call obtains the byte count and the second writes
    // to a zeroed allocation of at least that size.
    unsafe {
        GetTokenInformation(token.as_raw_handle(), class, null_mut(), 0, &mut n);
        ensure!((4..=65536).contains(&n), "無法確認隔離權杖 ({class})");
        let mut words = vec![0usize; (n as usize).div_ceil(size_of::<usize>())];
        let mut written = 0;
        ok(GetTokenInformation(
            token.as_raw_handle(),
            class,
            words.as_mut_ptr().cast(),
            n,
            &mut written,
        ))?;
        ensure!(written == n, "隔離權杖資料不完整");
        Ok(words)
    }
}

/// Check the effective opt-out in memory on the actual process token. Windows
/// doesn't provide TokenIsLessPrivilegedAppContainer via GetTokenInformation
/// consistently. No ACL is attached to a real object and no thread adopts
/// the token. Only the restricted package bit may pass the package check.
fn verify_package_access(token: &OwnedHandle) -> Result<()> {
    const MAX_ALLOWED: u32 = 0x0200_0000;
    const RESTRICTED: u32 = 2;
    // The normal user check grants both test bits. The restricted check
    // grants bit 1 to all packages, bit 2 to restricted packages.
    let rule = wide("O:SYG:SYD:P(A;;0x3;;;WD)(A;;0x1;;;S-1-15-2-1)(A;;0x2;;;S-1-15-2-2)")?;
    let mut duplicate = null_mut();
    let mut descriptor = null_mut();
    let mut grants = 0;
    let mut status = 0;
    let mapping = GENERIC_MAPPING {
        GenericRead: 1,
        GenericWrite: 2,
        GenericExecute: 1,
        GenericAll: 3,
    };
    let mut privileges = [0usize; 128];
    let mut len = size_of_val(&privileges) as u32;
    // SAFETY: the identification-level duplicate is owned for this call.
    // The local descriptor is freed even when the access check fails.
    unsafe {
        ok(DuplicateToken(
            token.as_raw_handle(),
            SecurityIdentification,
            &mut duplicate,
        ))?;
        let copy = own(duplicate)?;
        ok(ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rule.as_ptr(),
            SDDL_REVISION_1,
            &mut descriptor,
            null_mut(),
        ))?;
        let result = ok(AccessCheck(
            descriptor,
            copy.as_raw_handle(),
            MAX_ALLOWED,
            &mapping,
            privileges.as_mut_ptr().cast(),
            &mut len,
            &mut grants,
            &mut status,
        ));
        LocalFree(descriptor);
        result?;
    }
    #[cfg(test)]
    eprintln!("Windows package access result {status}, mask {grants:#x}");
    ensure!(
        status != 0 && grants == RESTRICTED,
        "未能確認 Windows 已限制套件存取"
    );
    Ok(())
}

#[cfg(test)]
#[test]
fn an_ordinary_process_does_not_pass_the_package_probe() -> Result<()> {
    let token = process_token(
        unsafe { GetCurrentProcess() },
        TOKEN_QUERY | TOKEN_DUPLICATE,
    )?;
    assert!(verify_package_access(&token).is_err());
    Ok(())
}

fn verify_token(process: HANDLE, job: HANDLE, sid: Option<PSID>) -> Result<()> {
    let token = process_token(process, TOKEN_QUERY | TOKEN_DUPLICATE)?;
    let value = |class| -> Result<u32> {
        let words = token_data(&token, class)?;
        Ok(words[0] as u32)
    };
    ensure!(
        value(TokenIsAppContainer)? == 1 && value(TokenCapabilities)? == 0,
        "無法確認零權限的 Windows 隔離環境"
    );
    verify_package_access(&token).context("無法驗證受限制套件權限")?;
    let mut in_job = 0;
    // SAFETY: job is either the parent's live job or null to verify the
    // child's membership in a job. The token owns its SID data.
    unsafe {
        ok(IsProcessInJob(process, job, &mut in_job))?;
        ensure!(in_job != 0, "未能確認隔離工作限制");
        if let Some(expected) = sid {
            let info = token_data(&token, TokenAppContainerSid)?;
            ensure!(
                size_of_val(info.as_slice()) >= size_of::<TOKEN_APPCONTAINER_INFORMATION>(),
                "無法確認隔離身分"
            );
            let actual =
                (*info.as_ptr().cast::<TOKEN_APPCONTAINER_INFORMATION>()).TokenAppContainer;
            ensure!(
                !actual.is_null() && EqualSid(actual, expected) != 0,
                "隔離身分不符"
            );
        }
    }
    Ok(())
}

pub(super) fn child_pipes() -> Result<(File, File)> {
    // SAFETY: this branch is reached before all application initialization.
    // Only the renderer in an LPAC with pipes may proceed to load PDFium.
    unsafe {
        verify_token(GetCurrentProcess(), null_mut(), None).context("worker token")?;
        ok(SetDefaultDllDirectories(
            LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_APPLICATION_DIR,
        ))?;
        let input = GetStdHandle(STD_INPUT_HANDLE);
        let output = GetStdHandle(STD_OUTPUT_HANDLE);
        ensure!(
            input != output
                && GetFileType(input) == FILE_TYPE_PIPE
                && GetFileType(output) == FILE_TYPE_PIPE,
            "無效的隔離通道"
        );
        // Duplicate the standard handles. Do not take ownership of the
        // process-global originals used by the runtime.
        let clone_pipe = |h| -> Result<File> {
            let mut copy = null_mut();
            ok(DuplicateHandle(
                GetCurrentProcess(),
                h,
                GetCurrentProcess(),
                &mut copy,
                0,
                0,
                DUPLICATE_SAME_ACCESS,
            ))?;
            Ok(File::from(own(copy)?))
        };
        Ok((clone_pipe(input)?, clone_pipe(output)?))
    }
}

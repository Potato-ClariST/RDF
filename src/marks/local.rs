//! No automatic persistence. Only explicit confirmation can write a slot.
//! Per-slot files avoid rewriting or revealing other items or a stored image path.
use anyhow::{Context, Result, ensure};
use std::{
    fs,
    io::Read,
    path::{Path, PathBuf},
};
use zeroize::Zeroizing;

type Bytes = Zeroizing<Vec<u8>>;
const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
pub enum Slot {
    #[default]
    Signature,
    Initials,
    Name,
    Phone,
    Email,
    Address,
}

impl Slot {
    pub const CONTACTS: [Self; 4] = [Self::Name, Self::Phone, Self::Email, Self::Address];

    pub fn label(self) -> &'static str {
        match self {
            Self::Signature => "簽名",
            Self::Initials => "簡簽",
            Self::Name => "姓名",
            Self::Phone => "電話",
            Self::Email => "電郵",
            Self::Address => "地址",
        }
    }

    fn filename(self) -> &'static str {
        match self {
            Self::Signature => "signature.dat",
            Self::Initials => "initials.dat",
            Self::Name => "name.dat",
            Self::Phone => "phone.dat",
            Self::Email => "email.dat",
            Self::Address => "address.dat",
        }
    }
}

pub fn read_limited(path: &Path) -> Result<Bytes> {
    let file = fs::File::open(path).context("無法讀取圖片或常用資料")?;
    let mut data = Bytes::default();
    file.take(MAX_BYTES as u64 + 1).read_to_end(&mut data)?;
    ensure!(
        !data.is_empty() && data.len() <= MAX_BYTES,
        "檔案為空白或超過 8 MiB"
    );
    Ok(data)
}

#[derive(Default)]
pub struct Store {
    root: Option<PathBuf>,
    session: [Option<Bytes>; 6],
}

impl Store {
    pub fn new(profile: Option<&Path>) -> Self {
        Self {
            root: profile
                .filter(|_| cfg!(windows))
                .map(|p| p.join("fill-and-sign")),
            ..Self::default()
        }
    }

    pub fn can_save(&self) -> bool {
        self.root.is_some()
    }

    fn path(&self, slot: Slot) -> Option<PathBuf> {
        self.root.as_ref().map(|root| root.join(slot.filename()))
    }

    pub fn contains(&self, slot: Slot) -> bool {
        self.session[slot as usize].is_some() || self.path(slot).is_some_and(|p| p.is_file())
    }

    /// Keep the exact stored bytes even if DPAPI or image decoding fails.
    /// Two different unreadable records must never compare as the same item.
    pub fn snapshot(&self, slot: Slot) -> Result<Option<(Bytes, bool)>> {
        if let Some(path) = self.path(slot)
            && path.try_exists()?
        {
            let encrypted = read_limited(&path)?;
            return Ok(Some((encrypted, true)));
        }
        Ok(self.session[slot as usize]
            .clone()
            .map(|data| (data, false)))
    }

    pub fn reveal(slot: Slot, record: &(Bytes, bool)) -> Result<Bytes> {
        if record.1 {
            dpapi(slot, &record.0, false)
        } else {
            Ok(record.0.clone())
        }
    }

    #[cfg(test)]
    pub fn get(&self, slot: Slot) -> Result<Option<(Bytes, bool)>> {
        self.snapshot(slot)?
            .map(|stored| Ok((Self::reveal(slot, &stored)?, stored.1)))
            .transpose()
    }

    pub fn forget(&mut self, slot: Slot) -> Result<()> {
        if let Some(path) = self.path(slot)
            && let Err(error) = fs::remove_file(path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            return Err(error).context("無法刪除這個項目的本機副本");
        }
        self.session[slot as usize] = None;
        Ok(())
    }

    pub fn put(&mut self, slot: Slot, data: &[u8], remember: bool) -> Result<()> {
        use std::io::Write;
        ensure!(
            !data.is_empty() && data.len() <= MAX_BYTES,
            "項目為空白或超過大小限制"
        );
        if !remember {
            // Clearing the opt-in for an existing slot also removes its prior
            // on-disk copy. Cancelling the dialog never calls this method.
            if let Some(path) = self.path(slot)
                && path.try_exists()?
            {
                self.forget(slot)?;
            }
            self.session[slot as usize] = Some(Zeroizing::new(data.to_vec()));
            return Ok(());
        }
        let root = self.root.as_ref().context("本次執行僅提供暫存")?;
        let encrypted = dpapi(slot, data, true)?;
        ensure!(encrypted.len() <= MAX_BYTES, "本機項目過大");
        fs::create_dir_all(root)?;
        let mut temp = tempfile::NamedTempFile::new_in(root)?;
        temp.write_all(&encrypted)?;
        temp.as_file().sync_all()?;
        temp.persist(root.join(slot.filename()))
            .context("無法更新本機副本")?;
        self.session[slot as usize] = None;
        Ok(())
    }
}

#[cfg(not(windows))]
fn dpapi(_: Slot, _: &[u8], _: bool) -> Result<Bytes> {
    anyhow::bail!("本次執行僅提供暫存")
}

#[cfg(windows)]
fn dpapi(slot: Slot, data: &[u8], protect: bool) -> Result<Bytes> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    use zeroize::Zeroize;
    let blob = |v: &[u8]| CRYPT_INTEGER_BLOB {
        cbData: v.len() as u32,
        pbData: v.as_ptr().cast_mut(),
    };
    let input = blob(data);
    // Bind each file to its purpose so slots cannot be interchanged.
    let context = blob(slot.filename().as_bytes());
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: input, context and result descriptors are valid for the call.
    // DPAPI owns the returned LocalAlloc buffer and never mutates the inputs.
    let ok = unsafe {
        if protect {
            CryptProtectData(
                &input,
                null(),
                &context,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                &context,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        }
    };
    ensure!(
        ok != 0 && !out.pbData.is_null(),
        "此 Windows 帳戶無法儲存或開啟本機項目"
    );
    // SAFETY: successful DPAPI calls return cbData writable bytes. Copy to
    // a zeroizing owner, clear the original, then release it exactly once.
    unsafe {
        let bytes = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let result = Zeroizing::new(bytes.to_vec());
        bytes.zeroize();
        LocalFree(out.pbData.cast());
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_only_never_creates_settings_or_falls_back_to_plaintext() -> Result<()> {
        let mut temp = Store::new(None);
        assert!(!temp.can_save());
        temp.put(Slot::Name, b"Example", false)?;
        assert!(temp.contains(Slot::Name));
        assert!(temp.put(Slot::Name, b"Never write", true).is_err());
        let (text, stored) = temp.get(Slot::Name)?.unwrap();
        assert!(!stored);
        assert_eq!(text.as_slice(), b"Example");
        temp.forget(Slot::Name)?;
        assert!(!temp.contains(Slot::Name));
        Ok(())
    }

    #[cfg(windows)]
    #[test]
    fn windows_saved_slots_are_independent_opt_in_and_removable() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let profile = Some(dir.path());
        let mut store = Store::new(profile);
        store.put(Slot::Phone, b"Fake phone", false)?;
        assert_eq!(fs::read_dir(dir.path())?.count(), 0);
        let example = b"Example Person - synthetic fixture only";
        store.put(Slot::Name, example, true)?;
        store.put(Slot::Initials, b"demo", true)?;
        let path = store.path(Slot::Name).unwrap();
        let data = fs::read(&path)?;
        assert!(!data.windows(example.len()).any(|chunk| chunk == example));
        let mut next = Store::new(profile);
        assert!(next.get(Slot::Phone)?.is_none());
        let (clear, saved) = next.get(Slot::Name)?.unwrap();
        assert!(saved);
        assert_eq!(clear.as_slice(), example);
        next.put(Slot::Name, b"Session", false)?;
        assert!(!path.exists());
        assert!(Store::new(profile).get(Slot::Name)?.is_none());
        assert_eq!(next.get(Slot::Name)?.unwrap().0.as_slice(), b"Session");
        fs::write(next.path(Slot::Initials).unwrap(), b"unreadable")?;
        assert!(next.get(Slot::Initials).is_err());
        next.forget(Slot::Initials)?;
        assert!(!next.contains(Slot::Initials));
        assert_eq!(fs::read_dir(dir.path().join("fill-and-sign"))?.count(), 0);
        Ok(())
    }
}

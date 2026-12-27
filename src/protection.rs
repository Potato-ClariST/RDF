//! Keep the security handler separate from the editable, in-memory working PDF.
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use lopdf::encryption::crypt_filters::{Aes256CryptFilter, CryptFilter};
use lopdf::{Document, EncryptionState, EncryptionVersion, LoadOptions, Object, Permissions};
use pdfium_render::prelude::{Pdfium, PdfiumLibraryBindingsAccessor};
use zeroize::Zeroizing;

pub type Secret = Zeroizing<String>;

#[derive(Clone, Copy, Debug)]
pub struct Access {
    pub protected: bool,
    pub signed: bool,
    pub edit: bool,
    pub fill: bool,
    pub copy: bool,
    #[cfg(windows)]
    pub print: bool,
}

impl Default for Access {
    fn default() -> Self {
        Self {
            protected: false,
            signed: false,
            edit: true,
            fill: true,
            copy: true,
            #[cfg(windows)]
            print: true,
        }
    }
}

impl Access {
    pub fn read_only(&self) -> bool {
        !self.edit && !self.fill
    }

    pub fn restrict_to_view(&mut self) {
        self.edit = false;
        self.fill = false;
    }

    pub fn for_password(engine: &Pdfium, source: &[u8], password: &str) -> Result<Self> {
        let bindings = engine.bindings();
        // SAFETY: the input outlives this temporary document. The native API gives
        // effective permissions (including owner access) even for revisions 5/6.
        let permissions = unsafe {
            let pdf = bindings.FPDF_LoadMemDocument64(source, Some(password));
            ensure!(!pdf.is_null(), "無法確認 PDF 權限");
            let flags = bindings.FPDF_GetDocPermissions(pdf);
            bindings.FPDF_CloseDocument(pdf);
            // PDF permission flags occupy 32 bits. The FFI uses platform c_ulong.
            #[allow(clippy::unnecessary_cast)]
            Permissions::from_bits_retain(flags as u64)
        };
        Ok(Self {
            protected: true,
            signed: false,
            // The general editor also permits annotation and page changes.
            edit: permissions.contains(
                Permissions::MODIFIABLE | Permissions::ANNOTABLE | Permissions::ASSEMBLABLE,
            ),
            fill: permissions.intersects(Permissions::ANNOTABLE | Permissions::FILLABLE),
            copy: permissions.contains(Permissions::COPYABLE),
            #[cfg(windows)]
            print: permissions
                .contains(Permissions::PRINTABLE | Permissions::PRINTABLE_IN_HIGH_QUALITY),
        })
    }
}

pub struct Protection {
    state: EncryptionState,
    id: Option<Object>,
}

impl Protection {
    pub fn unlock(source: &[u8], password: &str) -> Result<(Self, Vec<u8>)> {
        let mut clear =
            Document::load_mem_with_options(source, LoadOptions::with_password(password))?;
        let state = clear
            .encryption_state
            .take()
            .context("無法保留原始保護設定")?;
        // Only standard handlers with matching supported stream and string
        // encryption can be round-tripped. Never silently emit cleartext.
        let supported = match state.revision() {
            4 => b"AESV2".as_slice(),
            5 | 6 => b"AESV3".as_slice(),
            _ => anyhow::bail!("僅支援儲存 AES 保護的 PDF"),
        };
        ensure!(
            state.get_stream_filter().method() == supported
                && state.get_string_filter().method() == supported,
            "不支援此加密方式"
        );
        let id = clear.trailer.get(b"ID").ok().cloned();
        ensure!(
            state.revision() >= 5 || id.is_some(),
            "找不到原始 PDF 的識別碼"
        );
        let mut data = Vec::new();
        clear.save_to(&mut data)?;
        Ok((Self { state, id }, data))
    }

    pub fn new(password: &str) -> Result<Self> {
        ensure!(
            !password.trim().is_empty() && password.len() <= 127 && !password.contains('\0'),
            "密碼不可空白或超過 127 個 UTF-8 位元組"
        );
        let mut key = Zeroizing::new([0u8; 32]);
        getrandom::fill(&mut *key).map_err(|_| anyhow::anyhow!("無法建立加密金鑰"))?;
        let filter: Arc<dyn CryptFilter> = Arc::new(Aes256CryptFilter);
        let state = EncryptionState::try_from(EncryptionVersion::V5 {
            encrypt_metadata: true,
            crypt_filters: [(b"StdCF".to_vec(), filter)].into(),
            file_encryption_key: &*key,
            stream_filter: b"StdCF".to_vec(),
            string_filter: b"StdCF".to_vec(),
            owner_password: password,
            user_password: password,
            permissions: Permissions::all(),
        })?;
        Ok(Self { state, id: None })
    }

    pub fn seal(&self, source: &[u8]) -> Result<Vec<u8>> {
        let mut working = Document::load_mem(source)?;
        ensure!(
            !working.is_encrypted() && working.encryption_state.is_none(),
            "無法重複加密"
        );
        if let Some(id) = &self.id {
            working.trailer.set("ID", id.clone());
        }
        if self.state.revision() >= 5 && working.version.as_str() < "1.7" {
            working.version = "1.7".to_owned();
        }
        working.encrypt(&self.state)?;
        let encryption = working.trailer.get(b"Encrypt")?.as_reference()?;
        // P is a signed 32-bit value in PDF even on 64-bit platforms.
        working
            .get_dictionary_mut(encryption)?
            .set("P", self.state.permissions().bits() as i32);
        let mut bytes = Vec::new();
        working.save_to(&mut bytes)?;
        Ok(bytes)
    }
}

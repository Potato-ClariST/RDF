//! Windows CMS signing and offline verification. PFX keys are imported only
//! into an in-memory certificate store for the duration of the signing call.
use std::mem::size_of;
use std::ptr::{null, null_mut};

use anyhow::{Context, Result, ensure};
use windows_sys::Win32::Security::Cryptography::*;
use zeroize::Zeroizing;

const ENCODING: u32 = X509_ASN_ENCODING | PKCS_7_ASN_ENCODING;

struct Store(HCERTSTORE);
impl Drop for Store {
    fn drop(&mut self) {
        // SAFETY: owned handle from PFXImportCertStore.
        unsafe { CertCloseStore(self.0, 0) };
    }
}

struct Certificate(*mut CERT_CONTEXT);
impl Drop for Certificate {
    fn drop(&mut self) {
        // SAFETY: one reference from the store search or signature verification.
        unsafe { CertFreeCertificateContext(self.0) };
    }
}

pub struct Identity {
    pub name: String,
    pub chain_ok: bool,
    pub current: bool,
}

impl Certificate {
    fn current(&self) -> bool {
        // SAFETY: this certificate owns its CERT_INFO until Drop.
        unsafe { CertVerifyTimeValidity(null(), (*self.0).pCertInfo) == 0 }
    }

    fn name(&self) -> Result<String> {
        // SAFETY: ask for the UTF-16 length including NUL, then allocate that much.
        unsafe {
            let len = CertGetNameStringW(
                self.0,
                CERT_NAME_SIMPLE_DISPLAY_TYPE,
                0,
                null(),
                null_mut(),
                0,
            );
            ensure!((2..=32768).contains(&len), "無法讀取憑證名稱");
            let mut output = vec![0; len as usize];
            let n = CertGetNameStringW(
                self.0,
                CERT_NAME_SIMPLE_DISPLAY_TYPE,
                0,
                null(),
                output.as_mut_ptr(),
                len,
            );
            ensure!(n == len, "無法讀取憑證名稱");
            Ok(String::from_utf16_lossy(&output[..output.len() - 1])
                .chars()
                .filter(|c| !c.is_control())
                .take(120)
                .collect())
        }
    }

    // This is only local chain building, not a revocation or timestamp check.
    fn chain_ok(&self) -> bool {
        let params = CERT_CHAIN_PARA {
            cbSize: size_of::<CERT_CHAIN_PARA>() as u32,
            ..Default::default()
        };
        let mut chain = null_mut();
        let flags = CERT_CHAIN_CACHE_ONLY_URL_RETRIEVAL
            | CERT_CHAIN_DISABLE_AIA
            | CERT_CHAIN_DISABLE_AUTH_ROOT_AUTO_UPDATE;
        // SAFETY: the context and its source store remain live for the call.
        unsafe {
            if CertGetCertificateChain(
                null_mut(),
                self.0,
                null(),
                (*self.0).hCertStore,
                &params,
                flags,
                null(),
                &mut chain,
            ) == 0
                || chain.is_null()
            {
                return false;
            }
            let ok = (*chain).TrustStatus.dwErrorStatus == 0;
            CertFreeCertificateChain(chain);
            ok
        }
    }
}

struct Parts {
    data: [*const u8; 2],
    sizes: [u32; 2],
}

impl Parts {
    fn new(parts: [&[u8]; 2]) -> Result<Self> {
        Ok(Self {
            data: [parts[0].as_ptr(), parts[1].as_ptr()],
            sizes: [parts[0].len().try_into()?, parts[1].len().try_into()?],
        })
    }
}

pub fn sign(parts: [&[u8]; 2], pfx: &mut [u8], password: &str) -> Result<Vec<u8>> {
    ensure!(!password.contains('\0'), "密碼含有無效字元");
    let mut password = Zeroizing::new(password.encode_utf16().collect::<Vec<_>>());
    password.push(0);
    let input = CRYPT_INTEGER_BLOB {
        cbData: pfx.len().try_into()?,
        pbData: pfx.as_mut_ptr(),
    };
    // SAFETY: input bytes and the terminated password are stable during import.
    let store = unsafe {
        PFXImportCertStore(
            &input,
            password.as_ptr(),
            PKCS12_NO_PERSIST_KEY | PKCS12_PREFER_CNG_KSP,
        )
    };
    ensure!(!store.is_null(), "無法開啟憑證，請確認檔案和密碼");
    let store = Store(store);
    // SAFETY: one live certificate-store handle, no previous context to free.
    let cert = unsafe {
        CertFindCertificateInStore(
            store.0,
            ENCODING,
            0,
            CERT_FIND_HAS_PRIVATE_KEY,
            null(),
            null(),
        )
    };
    ensure!(!cert.is_null(), "憑證檔案中沒有可用的私密金鑰");
    let signer = Certificate(cert);
    // CertFindCertificateInStore consumes the previous reference, even when
    // it reaches the end. Reserve the owned signer for CryptSignMessage.
    // SAFETY: both the original context and its store live throughout the search.
    let additional = unsafe {
        let previous = CertDuplicateCertificateContext(signer.0);
        ensure!(!previous.is_null(), "無法讀取簽署憑證");
        CertFindCertificateInStore(
            store.0,
            ENCODING,
            0,
            CERT_FIND_HAS_PRIVATE_KEY,
            null(),
            previous,
        )
    };
    if !additional.is_null() {
        drop(Certificate(additional));
        anyhow::bail!("憑證檔含有多個私密金鑰，請選擇只有一個簽署身分的檔案");
    }
    ensure!(
        std::io::Error::last_os_error().raw_os_error()
            == Some(windows_sys::Win32::Foundation::CRYPT_E_NOT_FOUND),
        "無法確認簽署身分"
    );
    ensure!(signer.current(), "簽署憑證已過期或尚未生效");
    let mut certs = [signer.0];
    let params = CRYPT_SIGN_MESSAGE_PARA {
        cbSize: size_of::<CRYPT_SIGN_MESSAGE_PARA>() as u32,
        dwMsgEncodingType: ENCODING,
        pSigningCert: signer.0,
        HashAlgorithm: CRYPT_ALGORITHM_IDENTIFIER {
            pszObjId: szOID_NIST_sha256.cast_mut(),
            ..Default::default()
        },
        cMsgCert: 1,
        rgpMsgCert: certs.as_mut_ptr(),
        ..Default::default()
    };
    let slices = Parts::new(parts)?;
    let mut output = vec![0u8; super::RESERVED];
    let mut len = output.len() as u32;
    // SAFETY: both input slices, signer, and output buffer cover the supplied sizes.
    let ok = unsafe {
        CryptSignMessage(
            &params,
            1,
            2,
            slices.data.as_ptr(),
            slices.sizes.as_ptr(),
            output.as_mut_ptr(),
            &mut len,
        )
    };
    if ok == 0 {
        return Err(std::io::Error::last_os_error()).context("Windows 無法使用此憑證簽署文件");
    }
    ensure!(len > 0 && (len as usize) <= output.len(), "簽章大小異常");
    output.truncate(len as usize);
    Ok(output)
}

pub fn verify(parts: [&[u8]; 2], cms: &[u8]) -> Result<Identity> {
    let params = CRYPT_VERIFY_MESSAGE_PARA {
        cbSize: size_of::<CRYPT_VERIFY_MESSAGE_PARA>() as u32,
        dwMsgAndCertEncodingType: ENCODING,
        ..Default::default()
    };
    let slices = Parts::new(parts)?;
    let mut signer = null_mut();
    let len = cms.len().try_into()?;
    // SAFETY: the two source ranges and CMS blob are kept alive. On success
    // Crypt32 transfers a certificate reference to the caller.
    let ok = unsafe {
        CryptVerifyDetachedMessageSignature(
            &params,
            0,
            cms.as_ptr(),
            len,
            2,
            slices.data.as_ptr(),
            slices.sizes.as_ptr(),
            &mut signer,
        )
    };
    ensure!(
        ok != 0 && !signer.is_null(),
        "簽章驗證失敗，內容已變更或簽章無效"
    );
    let signer = Certificate(signer);
    Ok(Identity {
        name: signer.name()?,
        current: signer.current(),
        chain_ok: signer.chain_ok(),
    })
}

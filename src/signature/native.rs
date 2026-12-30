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
        // SAFETY: a single owned handle, released after the last use.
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

mod chain;
mod message;
mod timestamp;

pub use chain::{Chain, Policy, Revocation};
pub use timestamp::Evidence;

#[derive(Debug)]
pub struct Identity {
    pub name: String,
    pub current: bool,
    pub chain_ok: bool,
    pub chain: Chain,
    pub digest: &'static str,
    pub timestamp: Evidence,
    pub historical: bool,
}

fn clean(s: &str) -> String {
    s.chars().filter(|c|!c.is_control() && !matches!(*c,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{2028}'..='\u{202e}'|'\u{2066}'..='\u{2069}')).take(120).collect()
}

impl Certificate {
    fn current(&self) -> bool {
        // SAFETY: this certificate owns its CERT_INFO until Drop.
        unsafe { CertVerifyTimeValidity(null(), (*self.0).pCertInfo) == 0 }
    }

    fn name(&self) -> String {
        chain::display_name(self.0, 0)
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

pub fn verify(parts: [&[u8]; 2], cms: &[u8], policy: &Policy) -> Result<Identity> {
    let message = message::Details::read(cms)?;
    let params = CRYPT_VERIFY_MESSAGE_PARA {
        cbSize: size_of::<CRYPT_VERIFY_MESSAGE_PARA>() as u32,
        dwMsgAndCertEncodingType: ENCODING,
        ..Default::default()
    };
    let slices = Parts::new(parts)?;
    let mut signer = null_mut();
    // SAFETY: the two source ranges and CMS blob are kept alive. On success
    // Crypt32 transfers a certificate reference to the caller.
    let ok = unsafe {
        CryptVerifyDetachedMessageSignature(
            &params,
            0,
            cms.as_ptr(),
            cms.len().try_into()?,
            2,
            slices.data.as_ptr(),
            slices.sizes.as_ptr(),
            &mut signer,
        )
    };
    if ok == 0 || signer.is_null() {
        use windows_sys::Win32::Foundation::{CRYPT_E_UNKNOWN_ALGO, NTE_BAD_ALGID};
        let code = std::io::Error::last_os_error()
            .raw_os_error()
            .unwrap_or_default();
        if matches!(code, CRYPT_E_UNKNOWN_ALGO | NTE_BAD_ALGID) {
            anyhow::bail!("Windows 不支援此簽章演算法");
        }
        anyhow::bail!("簽章無效或已簽署的內容被修改");
    }
    let signer = Certificate(signer);
    let store = Store::from_message(cms)?;
    let timestamp = timestamp::inspect(&message, &store, policy);
    let reference = timestamp.trusted_time();
    let chain = policy.inspect(&signer, &store, reference, false);
    Ok(Identity {
        name: signer.name(),
        current: signer.current(),
        chain_ok: chain.trusted() && message.digest.strong(),
        chain,
        digest: message.digest.label(),
        historical: reference.is_some(),
        timestamp,
    })
}

impl Store {
    fn from_message(bytes: &[u8]) -> Result<Self> {
        // SAFETY: the buffer stays alive for the call. The resulting in-memory
        // store is a source of certificate and CRL evidence, never trust anchors.
        let store = unsafe {
            CryptGetMessageCertificates(ENCODING, 0, 0, bytes.as_ptr(), bytes.len().try_into()?)
        };
        ensure!(!store.is_null(), "無法讀取簽章附帶的憑證");
        Ok(Self(store))
    }
}

pub fn document_stamp(parts: [&[u8]; 2], token: &[u8], policy: &Policy) -> Result<Identity> {
    let size = parts[0]
        .len()
        .checked_add(parts[1].len())
        .context("時間戳涵蓋範圍過大")?;
    ensure!(
        size <= 128 * 1024 * 1024,
        "獨立文件時間戳僅支援 128 MiB 以內的文件"
    );
    // CryptVerifyTimeStampSignature expects one contiguous array.
    timestamp::document(token, &parts.concat(), policy)
}

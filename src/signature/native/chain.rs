//! Windows chain selection, base policy and separate per-certificate revocation.
//! No caller can promote a document-supplied certificate to a trust anchor.
use super::*;
use std::ffi::CStr;
use std::slice;
use windows_sys::Win32::Foundation::{
    CERT_E_REVOKED, CRYPT_E_REVOCATION_OFFLINE, CRYPT_E_REVOKED, FILETIME,
};
use windows_sys::Win32::System::Time::FileTimeToSystemTime;

const LOCAL: u32 = CERT_CHAIN_CACHE_ONLY_URL_RETRIEVAL
    | CERT_CHAIN_DISABLE_AIA
    | CERT_CHAIN_DISABLE_AUTH_ROOT_AUTO_UPDATE
    | CERT_CHAIN_DISABLE_MY_PEER_TRUST
    | CERT_CHAIN_REVOCATION_CHECK_CACHE_ONLY;
const UNKNOWN: &str = "無法核實憑證鏈";

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Revocation {
    NotChecked,
    Clear,
    Unknown,
    Offline,
    Revoked,
}
impl Revocation {
    pub fn label(self) -> &'static str {
        match self {
            Self::NotChecked => "未檢查",
            Self::Clear => "未撤銷（本機證據）",
            Self::Unknown => "未知，缺少有效的離線證據",
            Self::Offline => "未知，離線無法更新撤銷資料",
            Self::Revoked => "已撤銷",
        }
    }
    fn merge(self, other: Self) -> Self {
        use Revocation::*;
        match (self, other) {
            (Revoked, _) | (_, Revoked) => Revoked,
            (Offline, _) | (_, Offline) => Offline,
            (Unknown, _) | (_, Unknown) => Unknown,
            (Clear, _) | (_, Clear) => Clear,
            _ => NotChecked,
        }
    }
}

#[derive(Debug)]
pub struct Link {
    pub subject: String,
    pub issuer: String,
    pub validity: String,
    pub fingerprint: String,
    pub status: u32,
    pub revocation: Revocation,
    pub revocation_error: u32,
}

#[derive(Debug)]
pub struct Chain {
    pub path: Vec<Link>,
    pub problems: Vec<&'static str>,
    pub status: u32,
    pub policy: u32,
    pub revocation: Revocation,
}

impl Chain {
    pub fn trusted(&self) -> bool {
        !self.path.is_empty()
            && self.problems.is_empty()
            && self.status == 0
            && self.policy == 0
            && self.revocation == Revocation::Clear
    }
    pub fn summary(&self) -> &'static str {
        if self.revocation == Revocation::Revoked {
            return "憑證已撤銷";
        }
        if let Some(reason) = self.problems.first() {
            return reason;
        }
        if self.trusted() {
            "Windows 信任鏈通過"
        } else {
            "憑證鏈通過，撤銷狀態未確認"
        }
    }
}

#[derive(Default)]
pub struct Policy {
    #[cfg(test)]
    isolated: Option<test_engine::PrivateEngine>,
}

struct OwnedChain(*mut CERT_CHAIN_CONTEXT);
impl Drop for OwnedChain {
    fn drop(&mut self) {
        // SAFETY: ownership was transferred by CertGetCertificateChain.
        unsafe { CertFreeCertificateChain(self.0) }
    }
}

impl Policy {
    fn engine(&self) -> HCERTCHAINENGINE {
        #[cfg(test)]
        if let Some(engine) = &self.isolated {
            return engine.handle;
        }
        null_mut()
    }

    pub(super) fn inspect(
        &self,
        cert: &Certificate,
        store: &Store,
        time: Option<FILETIME>,
        tsa: bool,
    ) -> Chain {
        self.check(cert, store, time, tsa)
            .unwrap_or_else(|_| Chain {
                path: vec![],
                problems: vec![UNKNOWN],
                status: 0,
                policy: 0,
                revocation: Revocation::Unknown,
            })
    }

    fn check(
        &self,
        cert: &Certificate,
        store: &Store,
        time: Option<FILETIME>,
        tsa: bool,
    ) -> Result<Chain> {
        // Document signing accepts the general RFC 9336 EKU and the Windows
        // document-signing EKU. Time stamping has its own exclusive EKU.
        let mut oids = if tsa {
            vec![szOID_PKIX_KP_TIMESTAMP_SIGNING.cast_mut()]
        } else {
            vec![
                c"1.3.6.1.5.5.7.3.36".as_ptr().cast_mut().cast(),
                szOID_KP_DOCUMENT_SIGNING.cast_mut(),
            ]
        };
        // CERT_STRONG_SIGN_PARA.pszOID is LPSTR. The corresponding
        // windows-sys OS_CURRENT constant is UTF-16, so use its narrow OID.
        let mut strong = CERT_STRONG_SIGN_PARA {
            cbSize: size_of::<CERT_STRONG_SIGN_PARA>() as u32,
            dwInfoChoice: CERT_STRONG_SIGN_OID_INFO_CHOICE,
            Anonymous: CERT_STRONG_SIGN_PARA_0 {
                pszOID: c"1.3.6.1.4.1.311.72.1.1".as_ptr().cast_mut().cast(),
            },
        };
        let params = CERT_CHAIN_PARA {
            cbSize: size_of::<CERT_CHAIN_PARA>() as u32,
            pStrongSignPara: &mut strong,
            RequestedUsage: CERT_USAGE_MATCH {
                dwType: USAGE_MATCH_TYPE_OR,
                Usage: CTL_USAGE {
                    cUsageIdentifier: oids.len() as u32,
                    rgpszUsageIdentifier: oids.as_mut_ptr(),
                },
            },
            ..Default::default()
        };
        let mut handle = null_mut();
        // SAFETY: cert, store, time and each OID remain valid for the call.
        // Revocation runs separately on the exact chain selected here.
        unsafe {
            ensure!(
                CertGetCertificateChain(
                    self.engine(),
                    cert.0,
                    time.as_ref().map_or(null(), std::ptr::from_ref),
                    store.0,
                    &params,
                    LOCAL,
                    null(),
                    &mut handle
                ) != 0
                    && !handle.is_null(),
                UNKNOWN
            );
        }
        let chain = OwnedChain(handle);
        let request = CERT_CHAIN_POLICY_PARA {
            cbSize: size_of::<CERT_CHAIN_POLICY_PARA>() as u32,
            ..Default::default()
        };
        let mut result = CERT_CHAIN_POLICY_STATUS {
            cbSize: size_of::<CERT_CHAIN_POLICY_STATUS>() as u32,
            ..Default::default()
        };
        // SAFETY: Windows owns the live context and receives a sized output.
        // A successful API call can still report a failing policy in dwError.
        let ctx = unsafe {
            ensure!(
                CertVerifyCertificateChainPolicy(
                    CERT_CHAIN_POLICY_BASE,
                    chain.0,
                    &request,
                    &mut result
                ) != 0,
                UNKNOWN
            );
            &*chain.0
        };
        let status = ctx.TrustStatus.dwErrorStatus;
        let mut problems = problems(status, result.dwError);
        if !key_usage(cert, tsa)? {
            problems.push(if tsa {
                "時間戳憑證用途不符"
            } else {
                "不允許簽署文件"
            })
        }
        let mut path = vec![];
        let mut revocation = Revocation::NotChecked;
        ensure!(
            (1..=16).contains(&ctx.cChain) && !ctx.rgpChain.is_null(),
            UNKNOWN
        );
        // SAFETY: the chain handle owns all counted arrays, elements and
        // certificate contexts. All data returned to the UI are owned copies.
        for simple in unsafe { slice::from_raw_parts(ctx.rgpChain, ctx.cChain as usize) } {
            let simple = unsafe { simple.as_ref() }.context(UNKNOWN)?;
            ensure!(
                (1..=64).contains(&simple.cElement) && !simple.rgpElement.is_null(),
                UNKNOWN
            );
            // SAFETY: the nonempty array and count come from this chain.
            let elements =
                unsafe { slice::from_raw_parts(simple.rgpElement, simple.cElement as usize) };
            for (i, element) in elements.iter().enumerate() {
                // SAFETY: pointers are borrowed from the counted array above.
                let item = unsafe { element.as_ref() }.context(UNKNOWN)?;
                let raw = item.pCertContext;
                ensure!(!raw.is_null(), UNKNOWN);
                let (checked, code) = if let Some(issuer) = elements.get(i + 1) {
                    // SAFETY: Windows orders leaf, issuer and trust anchor.
                    let issuer = unsafe { issuer.as_ref() }.context(UNKNOWN)?.pCertContext;
                    ensure!(!issuer.is_null(), UNKNOWN);
                    verify_revocation(raw, issuer, store, time)
                } else if item.TrustStatus.dwInfoStatus & CERT_TRUST_IS_SELF_SIGNED != 0 {
                    (Revocation::NotChecked, 0)
                } else {
                    (Revocation::Unknown, 0)
                };
                revocation = revocation.merge(checked);
                // SAFETY: raw belongs to the chain kept alive until return.
                let info = unsafe { (*raw).pCertInfo.as_ref() }.context(UNKNOWN)?;
                path.push(Link {
                    subject: display_name(raw, 0),
                    issuer: display_name(raw, CERT_NAME_ISSUER_FLAG),
                    validity: format!("{} – {}", utc(&info.NotBefore), utc(&info.NotAfter)),
                    fingerprint: fingerprint(raw),
                    status: item.TrustStatus.dwErrorStatus,
                    revocation: checked,
                    revocation_error: code,
                });
            }
        }
        if status & CERT_TRUST_IS_REVOKED != 0 {
            revocation = Revocation::Revoked
        }
        Ok(Chain {
            path,
            problems,
            status,
            policy: result.dwError,
            revocation,
        })
    }
}

fn problems(status: u32, policy: u32) -> Vec<&'static str> {
    let mut problems = Vec::new();
    for (flag, issue) in [
        (CERT_TRUST_IS_EXPLICIT_DISTRUST, "Windows 明確不信任此憑證"),
        (CERT_TRUST_HAS_WEAK_SIGNATURE, "憑證使用弱式演算法"),
        (CERT_TRUST_IS_NOT_SIGNATURE_VALID, "憑證簽章無效"),
        (CERT_TRUST_IS_NOT_TIME_VALID, "憑證過期或尚未生效"),
        (CERT_TRUST_IS_NOT_VALID_FOR_USAGE, "憑證用途不符"),
        (CERT_TRUST_IS_PARTIAL_CHAIN, "缺少簽發者憑證，信任鏈不完整"),
        (CERT_TRUST_IS_UNTRUSTED_ROOT, "Windows 不信任根憑證"),
    ] {
        if status & flag != 0 {
            problems.push(issue)
        }
    }
    if problems.is_empty() && (status != 0 || policy != 0) {
        problems.push("Windows 憑證原則未通過")
    }
    problems
}

fn verify_revocation(
    subject: *const CERT_CONTEXT,
    issuer: *const CERT_CONTEXT,
    store: &Store,
    mut time: Option<FILETIME>,
) -> (Revocation, u32) {
    let handles = &mut [store.0];
    let params = CERT_REVOCATION_PARA {
        cbSize: size_of::<CERT_REVOCATION_PARA>() as u32,
        pIssuerCert: issuer,
        cCertStore: 1,
        rgCertStore: handles.as_mut_ptr(),
        hCrlStore: store.0,
        pftTimeToUse: time.as_mut().map_or(null_mut(), std::ptr::from_mut),
    };
    let mut status = CERT_REVOCATION_STATUS {
        cbSize: size_of::<CERT_REVOCATION_STATUS>() as u32,
        ..Default::default()
    };
    // SAFETY: subject and issuer are a pair in a live chain. The supplied
    // store contains embedded certificates/CRLs and permits no URL fetches.
    let ok = unsafe {
        CertVerifyRevocation(
            ENCODING,
            CERT_CONTEXT_REVOCATION_TYPE,
            1,
            &subject.cast(),
            CERT_VERIFY_CACHE_ONLY_BASED_REVOCATION,
            &params,
            &mut status,
        )
    };
    let state = match status.dwError as i32 {
        0 if ok != 0 => Revocation::Clear,
        CRYPT_E_REVOKED | CERT_E_REVOKED => Revocation::Revoked,
        CRYPT_E_REVOCATION_OFFLINE => Revocation::Offline,
        _ => Revocation::Unknown,
    };
    (state, status.dwError)
}

fn key_usage(certificate: &Certificate, tsa: bool) -> Result<bool> {
    // SAFETY: all extension bytes belong to the live certificate. The output
    // for the EKU is a pointer-aligned buffer of the size requested by Crypt32.
    unsafe {
        let info = (*certificate.0).pCertInfo.as_ref().context(UNKNOWN)?;
        if !CertFindExtension(szOID_KEY_USAGE, info.cExtension, info.rgExtension).is_null() {
            let mut usage = [0; 2];
            if CertGetIntendedKeyUsage(ENCODING, info, usage.as_mut_ptr(), 2) == 0
                || usage[0]
                    & (CERT_DIGITAL_SIGNATURE_KEY_USAGE | CERT_NON_REPUDIATION_KEY_USAGE) as u8
                    == 0
            {
                return Ok(false);
            }
        }
        if !tsa {
            return Ok(true);
        }
        // RFC 3161 section 2.3 requires a critical, timestamp-only EKU.
        let ext = CertFindExtension(szOID_ENHANCED_KEY_USAGE, info.cExtension, info.rgExtension);
        if ext.as_ref().is_none_or(|v| v.fCritical == 0) {
            return Ok(false);
        }
        let mut bytes = 0;
        let flag = CERT_FIND_EXT_ONLY_ENHKEY_USAGE_FLAG;
        ensure!(
            CertGetEnhancedKeyUsage(certificate.0, flag, null_mut(), &mut bytes) != 0
                && (size_of::<CTL_USAGE>()..=65536).contains(&(bytes as usize)),
            UNKNOWN
        );
        let mut storage = vec![0usize; (bytes as usize).div_ceil(size_of::<usize>())];
        let ptr = storage.as_mut_ptr().cast::<CTL_USAGE>();
        ensure!(
            CertGetEnhancedKeyUsage(certificate.0, flag, ptr, &mut bytes) != 0,
            UNKNOWN
        );
        let value = &*ptr;
        Ok(value.cUsageIdentifier == 1
            && !value.rgpszUsageIdentifier.is_null()
            && !(*value.rgpszUsageIdentifier).is_null()
            && CStr::from_ptr((*value.rgpszUsageIdentifier).cast())
                == CStr::from_ptr(szOID_PKIX_KP_TIMESTAMP_SIGNING.cast()))
    }
}

pub(super) fn utc(time: &FILETIME) -> String {
    let mut s = Default::default();
    // SAFETY: sized input and output live through the conversion.
    if unsafe { FileTimeToSystemTime(time, &mut s) } == 0 {
        return "日期不明".into();
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
        s.wYear, s.wMonth, s.wDay, s.wHour, s.wMinute, s.wSecond
    )
}

pub(super) fn display_name(raw: *const CERT_CONTEXT, flags: u32) -> String {
    // SAFETY: the caller provides a live context. Query the UTF-16 length
    // before passing a buffer with space for the trailing NUL.
    unsafe {
        let len = CertGetNameStringW(
            raw,
            CERT_NAME_SIMPLE_DISPLAY_TYPE,
            flags,
            null(),
            null_mut(),
            0,
        );
        if (2..=32768).contains(&len) {
            let mut data = vec![0; len as usize];
            if CertGetNameStringW(
                raw,
                CERT_NAME_SIMPLE_DISPLAY_TYPE,
                flags,
                null(),
                data.as_mut_ptr(),
                len,
            ) == len
            {
                let text = clean(&String::from_utf16_lossy(&data[..len as usize - 1]));
                if !text.trim().is_empty() {
                    return text;
                }
            }
        }
    }
    "未提供名稱".into()
}

fn fingerprint(raw: *const CERT_CONTEXT) -> String {
    let mut data = [0u8; 32];
    let mut size = data.len() as u32;
    // SAFETY: the live context is borrowed and output size matches SHA-256.
    if unsafe {
        CertGetCertificateContextProperty(
            raw,
            CERT_SHA256_HASH_PROP_ID,
            data.as_mut_ptr().cast(),
            &mut size,
        )
    } == 0
        || size != 32
    {
        return "無法讀取".into();
    }
    data.iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod test_engine {
    use super::*;
    pub(super) struct PrivateEngine {
        pub handle: HCERTCHAINENGINE,
        _roots: Store,
    }
    impl Drop for PrivateEngine {
        fn drop(&mut self) {
            // SAFETY: the exclusive engine is freed before its memory store.
            unsafe { CertFreeCertificateChainEngine(self.handle) }
        }
    }
    impl Policy {
        pub(crate) fn isolated(der: &[u8]) -> Result<Self> {
            // SAFETY: these test-only handles point exclusively to synthetic
            // certificates in memory. Never open a system store for writing.
            unsafe {
                let store = CertOpenStore(CERT_STORE_PROV_MEMORY, 0, 0, 0, null());
                ensure!(!store.is_null(), UNKNOWN);
                let roots = Store(store);
                ensure!(
                    CertAddEncodedCertificateToStore(
                        roots.0,
                        ENCODING,
                        der.as_ptr(),
                        der.len().try_into()?,
                        CERT_STORE_ADD_NEW,
                        null_mut()
                    ) != 0,
                    UNKNOWN
                );
                let config = CERT_CHAIN_ENGINE_CONFIG {
                    cbSize: size_of::<CERT_CHAIN_ENGINE_CONFIG>() as u32,
                    hExclusiveRoot: roots.0,
                    dwFlags: CERT_CHAIN_CACHE_ONLY_URL_RETRIEVAL,
                    ..Default::default()
                };
                let mut handle = null_mut();
                ensure!(
                    CertCreateCertificateChainEngine(&config, &mut handle) != 0
                        && !handle.is_null(),
                    UNKNOWN
                );
                Ok(Self {
                    isolated: Some(PrivateEngine {
                        handle,
                        _roots: roots,
                    }),
                })
            }
        }
    }
}

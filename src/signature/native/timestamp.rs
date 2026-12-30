//! RFC 3161 signature timestamps and PDF document timestamps are distinct.
//! For the former, Windows verifies the token against the CMS signature value.
//! For the latter, it verifies the byte ranges of the document itself.
use super::*;
use message::{Details, Digest, Token};
use std::ffi::CStr;
use windows_sys::Win32::{
    Foundation::FILETIME, System::SystemInformation::GetSystemTimeAsFileTime,
};

#[derive(Debug)]
pub enum Evidence {
    Missing,
    Rejected(String),
    Attached(Box<Stamp>),
    Document {
        date: String,
        policy: String,
        reason: &'static str,
    },
}

#[derive(Debug)]
pub struct Stamp {
    pub date: String,
    pub policy: String,
    pub authority: String,
    pub digest: &'static str,
    pub chain: Chain,
    pub accepted: bool,
    pub reason: &'static str,
    current: bool,
    ticks: u64,
}

impl Evidence {
    pub(super) fn trusted_time(&self) -> Option<FILETIME> {
        match self {
            Self::Attached(value) if value.accepted => Some(FILETIME {
                dwLowDateTime: value.ticks as u32,
                dwHighDateTime: (value.ticks >> 32) as u32,
            }),
            _ => None,
        }
    }
}

struct TimestampContext(*mut CRYPT_TIMESTAMP_CONTEXT);
impl Drop for TimestampContext {
    fn drop(&mut self) {
        // SAFETY: the timestamp API allocated this block with CryptMemAlloc.
        unsafe { CryptMemFree(self.0.cast()) }
    }
}

pub(super) fn inspect(message: &Details, store: &Store, policy: &Policy) -> Evidence {
    match &message.token {
        Token::Missing => Evidence::Missing,
        Token::Unsupported(issue) => Evidence::Rejected(issue.to_string()),
        Token::Present(token) => match verify(token, &message.signature, Some(store), policy) {
            Ok(stamp) => Evidence::Attached(Box::new(stamp)),
            Err(error) => Evidence::Rejected(error.to_string()),
        },
    }
}

pub(super) fn document(token: &[u8], data: &[u8], policy: &Policy) -> Result<Identity> {
    let stamp = verify(token, data, None, policy)?;
    Ok(Identity {
        name: stamp.authority,
        current: stamp.current,
        chain_ok: stamp.accepted,
        chain: stamp.chain,
        digest: stamp.digest,
        historical: false,
        timestamp: Evidence::Document {
            date: stamp.date,
            policy: stamp.policy,
            reason: stamp.reason,
        },
    })
}

fn verify(token: &[u8], data: &[u8], additional: Option<&Store>, policy: &Policy) -> Result<Stamp> {
    let cms = Details::read(token)?;
    let mut context = null_mut();
    let mut signer = null_mut();
    let mut store = null_mut();
    let extra = additional.map_or(null_mut(), |s| s.0);
    // SAFETY: the token and the exact signed input remain alive through
    // verification. All three returned allocations are immediately owned.
    let valid = unsafe {
        CryptVerifyTimeStampSignature(
            token.as_ptr(),
            token.len().try_into()?,
            data.as_ptr(),
            data.len().try_into()?,
            extra,
            &mut context,
            &mut signer,
            &mut store,
        )
    };
    let context = (!context.is_null()).then(|| TimestampContext(context));
    let signer = (!signer.is_null()).then(|| Certificate(signer));
    let store = (!store.is_null()).then(|| Store(store));
    ensure!(valid != 0, "時間戳簽章無效或涵蓋的內容不符");
    let context = context.context("未取得時間戳資訊")?;
    let cert = signer.context("未取得時間戳機構憑證")?;
    let authorities = store.context("未取得時間戳附帶憑證")?;
    // SAFETY: the context owns the decoded information and all of its strings.
    let (at, identifier, hash) = unsafe {
        let info = (*context.0)
            .pTimeStamp
            .as_ref()
            .context("時間戳資料不完整")?;
        ensure!(
            info.dwVersion == 1 && !info.pszTSAPolicyId.is_null(),
            "時間戳版本或原則不符"
        );
        let id = CStr::from_ptr(info.pszTSAPolicyId.cast()).to_str()?;
        ensure!(
            !id.is_empty()
                && id.len() <= 128
                && id.bytes().all(|c| c.is_ascii_digit() || c == b'.'),
            "時間戳原則無效"
        );
        (
            info.ftTime,
            id.to_owned(),
            Digest::read(info.HashAlgorithm.pszObjId),
        )
    };
    let mut now = FILETIME::default();
    // SAFETY: destination is an initialized FILETIME.
    unsafe { GetSystemTimeAsFileTime(&mut now) };
    let ticks = |f: &FILETIME| u64::from(f.dwHighDateTime) << 32 | u64::from(f.dwLowDateTime);
    ensure!(
        ticks(&at) != 0 && ticks(&at) <= ticks(&now),
        "時間戳日期無效或晚於系統時間"
    );
    // A read-only collection lets Crypt32 see CRLs embedded in the
    // parent SignedData as well as the token's supporting certificates.
    let evidence = collection(&authorities, additional)?;
    let chain = policy.inspect(&cert, &evidence, Some(at), true);
    let accepted = chain.trusted() && hash.strong() && cms.digest.strong();
    let reason = if chain.revocation == Revocation::Revoked {
        "時間戳機構憑證已撤銷，未採用此時間"
    } else if !hash.strong() || !cms.digest.strong() {
        "時間戳摘要演算法未受信任"
    } else if accepted {
        "時間戳已核實"
    } else if chain.problems.is_empty() {
        "時間戳內容吻合，撤銷狀態未知"
    } else {
        "時間戳內容吻合，時間來源未獲信任"
    };
    Ok(Stamp {
        date: chain::utc(&at),
        policy: identifier,
        authority: cert.name(),
        current: cert.current(),
        chain,
        accepted,
        reason,
        digest: hash.label(),
        ticks: ticks(&at),
    })
}

fn collection(store: &Store, additional: Option<&Store>) -> Result<Store> {
    let error = "無法讀取離線時間戳證據";
    // SAFETY: this process-local collection owns references to both open
    // stores. A zero update flag excludes writes through the collection.
    unsafe {
        let raw = CertOpenStore(CERT_STORE_PROV_COLLECTION, 0, 0, 0, null());
        ensure!(!raw.is_null(), error);
        let result = Store(raw);
        for source in std::iter::once(store).chain(additional) {
            ensure!(
                CertAddStoreToCollection(result.0, source.0, 0, 0) != 0,
                error
            );
        }
        Ok(result)
    }
}

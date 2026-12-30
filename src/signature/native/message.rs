//! Access the signer fields decoded by Windows, including unsigned timestamp
//! attributes. Never treat CMS signingTime or the PDF /M field as a timestamp.
use super::*;
use std::ffi::{CStr, c_void};
use std::slice;

const MAX: usize = 8 * 1024 * 1024;
const ERROR: &str = "無法解析 CMS 簽章資料";
struct Message(*mut c_void);
impl Drop for Message {
    fn drop(&mut self) {
        // SAFETY: one open CryptMsgOpenToDecode handle.
        unsafe { CryptMsgClose(self.0) };
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Digest {
    Sha256,
    Sha384,
    Sha512,
    Sha1,
    Other,
}

impl Digest {
    // SAFETY: the caller holds a live, decoded Windows object with a NUL-terminated OID.
    pub(super) unsafe fn read(oid: *const u8) -> Self {
        if oid.is_null() {
            return Self::Other;
        }
        // SAFETY: see the function contract.
        match unsafe { CStr::from_ptr(oid.cast()) }.to_bytes() {
            b"2.16.840.1.101.3.4.2.1" => Self::Sha256,
            b"2.16.840.1.101.3.4.2.2" => Self::Sha384,
            b"2.16.840.1.101.3.4.2.3" => Self::Sha512,
            b"1.3.14.3.2.26" => Self::Sha1,
            _ => Self::Other,
        }
    }
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Sha256 => "SHA-256",
            Self::Sha384 => "SHA-384",
            Self::Sha512 => "SHA-512",
            Self::Sha1 => "SHA-1（舊式演算法）",
            Self::Other => "未核實的摘要演算法",
        }
    }
    pub(super) fn strong(self) -> bool {
        matches!(self, Self::Sha256 | Self::Sha384 | Self::Sha512)
    }
}

pub(super) enum Token {
    Missing,
    Present(Vec<u8>),
    Unsupported(&'static str),
}

pub(super) struct Details {
    pub digest: Digest,
    pub signature: Vec<u8>,
    pub token: Token,
}

impl Details {
    pub(super) fn read(bytes: &[u8]) -> Result<Self> {
        ensure!(
            !bytes.is_empty() && bytes.len() <= MAX,
            "CMS 簽章過大或不完整"
        );
        // SAFETY: no callbacks or pointers retained beyond the call.
        let handle = unsafe { CryptMsgOpenToDecode(ENCODING, 0, 0, 0, null(), null()) };
        ensure!(!handle.is_null(), ERROR);
        let msg = Message(handle);
        let mut count = 0u32;
        let mut size = size_of::<u32>() as u32;
        // SAFETY: input is bounded above and count has the exact expected size.
        unsafe {
            ensure!(
                CryptMsgUpdate(msg.0, bytes.as_ptr(), bytes.len() as u32, 1) != 0,
                ERROR
            );
            ensure!(
                CryptMsgGetParam(
                    msg.0,
                    CMSG_SIGNER_COUNT_PARAM,
                    0,
                    (&mut count as *mut u32).cast(),
                    &mut size
                ) != 0
                    && size == 4,
                ERROR
            );
        }
        ensure!(count == 1, "僅支援每份 CMS 含一個簽署者");
        size = 0;
        // SAFETY: query the required byte count before allocating an aligned buffer.
        unsafe {
            ensure!(
                CryptMsgGetParam(msg.0, CMSG_SIGNER_INFO_PARAM, 0, null_mut(), &mut size) != 0,
                ERROR
            )
        }
        ensure!(
            (size_of::<CMSG_SIGNER_INFO>()..=MAX * 2).contains(&(size as usize)),
            ERROR
        );
        let mut storage = vec![0usize; (size as usize).div_ceil(size_of::<usize>())];
        let address = storage.as_mut_ptr();
        // SAFETY: CMSG_SIGNER_INFO needs at most pointer alignment. Its nested
        // pointers remain valid until storage is dropped, so copy both blobs now.
        unsafe {
            ensure!(
                CryptMsgGetParam(msg.0, CMSG_SIGNER_INFO_PARAM, 0, address.cast(), &mut size) != 0
                    && size as usize >= size_of::<CMSG_SIGNER_INFO>(),
                ERROR
            );
            let info = &*address.cast::<CMSG_SIGNER_INFO>();
            let hash = &info.EncryptedHash;
            ensure!(
                (1..=65536).contains(&hash.cbData) && !hash.pbData.is_null(),
                ERROR
            );
            let signature = slice::from_raw_parts(hash.pbData, hash.cbData as usize).to_vec();
            let digest = Digest::read(info.HashAlgorithm.pszObjId);
            let token = timestamp_token(&info.UnauthAttrs)?;
            Ok(Self {
                digest,
                signature,
                token,
            })
        }
    }
}

// SAFETY: the backing CryptMsgGetParam buffer must remain valid for the call.
unsafe fn timestamp_token(attrs: &CRYPT_ATTRIBUTES) -> Result<Token> {
    if attrs.cAttr == 0 {
        return Ok(Token::Missing);
    }
    ensure!(attrs.cAttr <= 256 && !attrs.rgAttr.is_null(), ERROR);
    let mut token = None;
    let mut legacy = false;
    // SAFETY: Windows returns a counted attribute array in the live buffer.
    for attribute in unsafe { slice::from_raw_parts(attrs.rgAttr, attrs.cAttr as usize) } {
        ensure!(!attribute.pszObjId.is_null(), ERROR);
        // SAFETY: OIDs from Windows are NUL terminated.
        match unsafe { CStr::from_ptr(attribute.pszObjId.cast()) }.to_bytes() {
            // id-aa-signatureTimeStampToken and Microsoft's RFC 3161 attribute.
            b"1.2.840.113549.1.9.16.2.14" | b"1.3.6.1.4.1.311.3.3.1" => {}
            b"1.2.840.113549.1.9.6" => {
                legacy = true;
                continue;
            }
            _ => continue,
        }
        if token.is_some() || attribute.cValue != 1 {
            return Ok(Token::Unsupported("有多個或不完整的時間戳記，未採用"));
        }
        // SAFETY: the single CRYPT_ATTR_BLOB is valid within the decoded buffer.
        let blob = unsafe { attribute.rgValue.as_ref() }.context(ERROR)?;
        ensure!(
            (1..=MAX).contains(&(blob.cbData as usize)) && !blob.pbData.is_null(),
            ERROR
        );
        // SAFETY: a counted byte array from the same live message.
        token = Some(unsafe { slice::from_raw_parts(blob.pbData, blob.cbData as usize) }.to_vec());
    }
    Ok(match token {
        Some(bytes) => Token::Present(bytes),
        None if legacy => Token::Unsupported("不支援舊式副署時間，未採用"),
        None => Token::Missing,
    })
}

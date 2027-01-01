//! Secret-store boundary. Windows production implementation uses Credential Manager.

use thiserror::Error;

const GEMINI_TARGET: &str = "Noxium/Gemini/APIKey";

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("secret storage is only available on Windows in this build")]
    UnsupportedPlatform,
    #[error("credential manager operation failed: {0}")]
    CredentialManager(String),
}

pub trait SecretStore {
    fn store_gemini_key(&self, key: &str) -> Result<(), SecretError>;
    fn read_gemini_key(&self) -> Result<Option<String>, SecretError>;
    fn delete_gemini_key(&self) -> Result<(), SecretError>;
}

#[cfg(windows)]
pub struct WindowsCredentialStore;

#[cfg(windows)]
impl SecretStore for WindowsCredentialStore {
    fn store_gemini_key(&self, key: &str) -> Result<(), SecretError> {
        use windows_sys::Win32::Security::Credentials::{CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC};
        use std::{ffi::OsStr, os::windows::ffi::OsStrExt};
        let target: Vec<u16> = OsStr::new(GEMINI_TARGET).encode_wide().chain(Some(0)).collect();
        let blob = key.as_bytes();
        let mut credential: CREDENTIALW = unsafe { std::mem::zeroed() };
        credential.Type = CRED_TYPE_GENERIC;
        credential.TargetName = target.as_ptr() as *mut u16;
        credential.CredentialBlobSize = blob.len() as u32;
        credential.CredentialBlob = blob.as_ptr() as *mut u8;
        credential.Persist = CRED_PERSIST_LOCAL_MACHINE;
        let ok = unsafe { CredWriteW(&credential, 0) };
        if ok == 0 { Err(SecretError::CredentialManager(std::io::Error::last_os_error().to_string())) } else { Ok(()) }
    }
    fn read_gemini_key(&self) -> Result<Option<String>, SecretError> {
        use windows_sys::Win32::Security::Credentials::{CredReadW, CredFree, PCREDENTIALW, CRED_TYPE_GENERIC};
        use std::os::windows::ffi::OsStrExt;
        let target: Vec<u16> = std::ffi::OsStr::new(GEMINI_TARGET).encode_wide().chain(Some(0)).collect();
        let mut ptr: PCREDENTIALW = std::ptr::null_mut();
        let ok = unsafe { CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr) };
        if ok == 0 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(1168) { return Ok(None); }
            return Err(SecretError::CredentialManager(err.to_string()));
        }
        let credential = unsafe { &*ptr };
        let bytes = unsafe { std::slice::from_raw_parts(credential.CredentialBlob, credential.CredentialBlobSize as usize) };
        let value = String::from_utf8(bytes.to_vec()).map_err(|e| SecretError::CredentialManager(e.to_string()));
        unsafe { CredFree(ptr as *mut _) };
        value.map(Some)
    }
    fn delete_gemini_key(&self) -> Result<(), SecretError> {
        use windows_sys::Win32::Security::Credentials::CredDeleteW;
        use std::os::windows::ffi::OsStrExt;
        let target: Vec<u16> = std::ffi::OsStr::new(GEMINI_TARGET).encode_wide().chain(Some(0)).collect();
        let ok = unsafe { CredDeleteW(target.as_ptr(), 1, 0) };
        if ok == 0 { Err(SecretError::CredentialManager(std::io::Error::last_os_error().to_string())) } else { Ok(()) }
    }
}

#[cfg(not(windows))]
impl SecretStore for () {
    fn store_gemini_key(&self, _: &str) -> Result<(), SecretError> { Err(SecretError::UnsupportedPlatform) }
    fn read_gemini_key(&self) -> Result<Option<String>, SecretError> { Err(SecretError::UnsupportedPlatform) }
    fn delete_gemini_key(&self) -> Result<(), SecretError> { Err(SecretError::UnsupportedPlatform) }
}

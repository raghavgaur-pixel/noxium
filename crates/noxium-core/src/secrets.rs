//! Secret-store boundary. Windows production implementation uses Credential Manager.

use thiserror::Error;

#[cfg(windows)]
const GEMINI_TARGET: &str = "Noxium/Gemini/APIKey";
const MAX_GEMINI_KEY_BYTES: usize = 2560;

#[derive(Debug, Error)]
pub enum SecretError {
    #[error("secret storage is only available on Windows in this build")]
    UnsupportedPlatform,
    #[error("Gemini API key cannot be empty")]
    EmptyKey,
    #[error("Gemini API key exceeds the Windows Credential Manager size limit")]
    KeyTooLarge,
    #[error("credential manager operation failed: {0}")]
    CredentialManager(String),
}

pub trait SecretStore {
    fn store_gemini_key(&self, key: &str) -> Result<(), SecretError>;
    fn read_gemini_key(&self) -> Result<Option<String>, SecretError>;
    fn delete_gemini_key(&self) -> Result<(), SecretError>;
}

fn validate_key(key: &str) -> Result<&str, SecretError> {
    let key = key.trim();
    if key.is_empty() {
        return Err(SecretError::EmptyKey);
    }
    if key.len() > MAX_GEMINI_KEY_BYTES {
        return Err(SecretError::KeyTooLarge);
    }
    Ok(key)
}

#[cfg(windows)]
pub struct WindowsCredentialStore;

#[cfg(windows)]
impl SecretStore for WindowsCredentialStore {
    fn store_gemini_key(&self, key: &str) -> Result<(), SecretError> {
        use std::{ffi::OsStr, os::windows::ffi::OsStrExt};
        use windows_sys::Win32::Security::Credentials::{
            CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC,
        };

        let key = validate_key(key)?;
        let target: Vec<u16> = OsStr::new(GEMINI_TARGET)
            .encode_wide()
            .chain(Some(0))
            .collect();
        let blob = key.as_bytes();

        let mut credential: CREDENTIALW = unsafe { std::mem::zeroed() };
        credential.Type = CRED_TYPE_GENERIC;
        credential.TargetName = target.as_ptr() as *mut u16;
        credential.CredentialBlobSize = blob.len() as u32;
        credential.CredentialBlob = blob.as_ptr() as *mut u8;
        credential.Persist = CRED_PERSIST_LOCAL_MACHINE;

        let success = unsafe { CredWriteW(&credential, 0) };
        if success == 0 {
            Err(SecretError::CredentialManager(
                std::io::Error::last_os_error().to_string(),
            ))
        } else {
            Ok(())
        }
    }

    fn read_gemini_key(&self) -> Result<Option<String>, SecretError> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Security::Credentials::{
            CredFree, CredReadW, CREDENTIALW, CRED_TYPE_GENERIC,
        };

        let target: Vec<u16> = std::ffi::OsStr::new(GEMINI_TARGET)
            .encode_wide()
            .chain(Some(0))
            .collect();
        let mut credential: *mut CREDENTIALW = std::ptr::null_mut();

        let success = unsafe {
            CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential)
        };
        if success == 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(1168) {
                return Ok(None); // ERROR_NOT_FOUND
            }
            return Err(SecretError::CredentialManager(error.to_string()));
        }

        if credential.is_null() {
            return Err(SecretError::CredentialManager(
                "Credential Manager returned a null credential".into(),
            ));
        }

        let result = unsafe {
            let credential_ref = &*credential;
            if credential_ref.CredentialBlobSize == 0 || credential_ref.CredentialBlob.is_null() {
                Err(SecretError::EmptyKey)
            } else {
                let bytes = std::slice::from_raw_parts(
                    credential_ref.CredentialBlob,
                    credential_ref.CredentialBlobSize as usize,
                );
                String::from_utf8(bytes.to_vec())
                    .map(Some)
                    .map_err(|error| SecretError::CredentialManager(error.to_string()))
            }
        };

        unsafe { CredFree(credential.cast()) };
        result
    }

    fn delete_gemini_key(&self) -> Result<(), SecretError> {
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Security::Credentials::{CredDeleteW, CRED_TYPE_GENERIC};

        let target: Vec<u16> = std::ffi::OsStr::new(GEMINI_TARGET)
            .encode_wide()
            .chain(Some(0))
            .collect();

        let success = unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if success == 0 {
            let error = std::io::Error::last_os_error();
            if error.raw_os_error() == Some(1168) {
                return Ok(());
            }
            Err(SecretError::CredentialManager(error.to_string()))
        } else {
            Ok(())
        }
    }
}

#[cfg(not(windows))]
impl SecretStore for () {
    fn store_gemini_key(&self, key: &str) -> Result<(), SecretError> {
        let _ = validate_key(key)?;
        Err(SecretError::UnsupportedPlatform)
    }

    fn read_gemini_key(&self) -> Result<Option<String>, SecretError> {
        Err(SecretError::UnsupportedPlatform)
    }

    fn delete_gemini_key(&self) -> Result<(), SecretError> {
        Err(SecretError::UnsupportedPlatform)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_empty_and_whitespace_keys() {
        assert!(matches!(validate_key(""), Err(SecretError::EmptyKey)));
        assert!(matches!(validate_key("   "), Err(SecretError::EmptyKey)));
    }

    #[test]
    fn trims_accidental_outer_whitespace() {
        assert_eq!(validate_key("  test-key\n").unwrap(), "test-key");
    }
}

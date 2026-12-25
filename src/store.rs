//! Files in the user's local app folder. Secrets are encrypted by Windows (DPAPI).
use std::{fs, path::PathBuf, ptr::null};

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Cryptography::*;
use windows_sys::Win32::System::JobObjects::*;

/// Windows ends this helper program when the app ends, even after a crash.
pub fn close_with_us(child: &std::process::Child) {
    static JOB: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    let job = *JOB.get_or_init(|| {
        // SAFETY: plain calls; the handle stays open on purpose until the app ends.
        unsafe {
            let job = CreateJobObjectW(null(), null());
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = size_of_val(&limits) as u32;
            SetInformationJobObject(job, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size);
            job as usize
        }
    });
    // SAFETY: both handles are open.
    unsafe { AssignProcessToJobObject(job as _, std::os::windows::io::AsRawHandle::as_raw_handle(child)) };
}

pub fn dir() -> Result<PathBuf, String> {
    let base = std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is not set")?;
    let dir = PathBuf::from(base).join(crate::APP_ID);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn crypt(data: &[u8], seal: bool) -> Result<Vec<u8>, String> {
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut out = CRYPT_INTEGER_BLOB { cbData: 0, pbData: std::ptr::null_mut() };
    // SAFETY: input outlives the call; Windows allocates out, which is copied and freed.
    unsafe {
        let ok = if seal {
            CryptProtectData(&input, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        } else {
            CryptUnprotectData(&input, std::ptr::null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut out)
        };
        if ok == 0 {
            return Err(format!("Windows encryption: {}", std::io::Error::last_os_error()));
        }
        let bytes = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(bytes)
    }
}

pub fn read_secret(name: &str) -> Result<Option<Vec<u8>>, String> {
    match fs::read(dir()?.join(name)) {
        Ok(bytes) => crypt(&bytes, false).map(Some),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

pub fn write_secret(name: &str, data: &[u8]) -> Result<(), String> {
    let path = dir()?.join(name);
    let temp = path.with_extension("tmp");
    fs::write(&temp, crypt(data, true)?).and_then(|_| fs::rename(&temp, &path)).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn secrets_round_trip_encrypted() {
        let sealed = super::crypt(b"token", true).unwrap();
        assert!(!sealed.windows(5).any(|w| w == b"token"));
        assert_eq!(super::crypt(&sealed, false).unwrap(), b"token");
    }
}

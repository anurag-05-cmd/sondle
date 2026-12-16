// Credential blobs never enter the library, exports or logs.
use std::ptr::{null, null_mut};
use windows_sys::Win32::Security::Credentials::*;

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

pub(super) fn browser(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "https"
        || !matches!(
            parsed.host_str(),
            Some(
                "github.com"
                    | "dash.cloudflare.com"
                    | "accounts.spotify.com"
                    | "accounts.google.com"
                    | "open.spotify.com"
                    | "www.tunemymusic.com"
                    | "soundiiz.com"
                    | "developer.spotify.com"
                    | "console.cloud.google.com"
            )
        )
    {
        return false;
    }
    // SAFETY: ShellExecuteW borrows the two null-terminated strings during this call.
    unsafe {
        windows_sys::Win32::UI::Shell::ShellExecuteW(
            null_mut(),
            wide("open").as_ptr(),
            wide(url).as_ptr(),
            null(),
            null(),
            1,
        ) as isize
            > 32
    }
}
pub(super) fn store(name: &str, data: &[u8]) -> bool {
    if data.is_empty() || data.len() > 2560 {
        return false;
    }
    let mut target = wide(name);
    let mut user = wide("Sondle");
    let mut bytes = data.to_vec();
    let credential = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: target.as_mut_ptr(),
        UserName: user.as_mut_ptr(),
        CredentialBlobSize: bytes.len() as u32,
        CredentialBlob: bytes.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    // SAFETY: All fields point to live buffers of the indicated sizes.
    unsafe { CredWriteW(&credential, 0) != 0 }
}
pub(super) fn read(name: &str) -> Option<Vec<u8>> {
    let mut p = null_mut();
    // SAFETY: Copy the returned blob while the CredRead allocation is live, then free it once.
    unsafe {
        if CredReadW(wide(name).as_ptr(), CRED_TYPE_GENERIC, 0, &mut p) == 0 {
            return None;
        }
        let n = (*p).CredentialBlobSize as usize;
        let data = (!(*p).CredentialBlob.is_null() && (1..=2560).contains(&n))
            .then(|| std::slice::from_raw_parts((*p).CredentialBlob, n).to_vec());
        CredFree(p.cast());
        data
    }
}
pub(super) fn forget(name: &str) {
    // SAFETY: Target is null terminated and valid for this call.
    unsafe {
        CredDeleteW(wide(name).as_ptr(), CRED_TYPE_GENERIC, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn credential_round_trip_and_removal() {
        let name = format!(
            "Sondle/Test/{}/{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        assert!(read(&name).is_none());
        assert!(store(&name, b"fixture-only"));
        let value = read(&name);
        forget(&name);
        assert_eq!(value.as_deref(), Some(b"fixture-only".as_slice()));
        assert!(read(&name).is_none());
    }
}

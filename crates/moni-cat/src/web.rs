//! 连网、打开网页，以及把 AI 的 token 存进系统的凭据管理器。

use std::ffi::c_void;

use windows::Win32::Foundation::FILETIME;
use windows::Win32::Networking::WinHttp::{
    INTERNET_DEFAULT_HTTPS_PORT, WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_FLAG_SECURE,
    WINHTTP_QUERY_FLAG_NUMBER, WINHTTP_QUERY_STATUS_CODE, WinHttpCloseHandle, WinHttpConnect,
    WinHttpOpen, WinHttpOpenRequest, WinHttpQueryHeaders, WinHttpReadData, WinHttpReceiveResponse,
    WinHttpSendRequest, WinHttpSetTimeouts,
};
use windows::Win32::Security::Credentials::{
    CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree, CredReadW,
    CredWriteW,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
use windows::core::{PCWSTR, PWSTR, w};

/// 下载的东西最大多少，再大就当作不对。
const LARGEST: usize = 8 << 20;
const TIMEOUT_MS: i32 = 60_000;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 用完自动关掉的 WinHTTP 句柄。
struct Handle(*mut c_void);

impl Handle {
    fn new(h: *mut c_void) -> Option<Self> {
        (!h.is_null()).then_some(Self(h))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: 句柄有效，而且只关这一次。
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// 把 `https://主机/路径` 拆开；别的网址一律不连。
fn split(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix("https://")?;
    let cut = rest.find('/').unwrap_or(rest.len());
    (cut > 0).then(|| rest.split_at(cut))
}

/// 发一个请求并等到回复，返回状态码和内容；连不上返回 `None`。在后台线程用。
pub fn fetch(url: &str, headers: &[(&str, String)], body: Option<&str>) -> Option<(u16, Vec<u8>)> {
    let (host, path) = split(url)?;
    let (host, path) = (wide(host), wide(if path.is_empty() { "/" } else { path }));
    let lines: String = headers
        .iter()
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect();
    let lines: Vec<u16> = lines.encode_utf16().collect();
    let method = if body.is_some() {
        w!("POST")
    } else {
        w!("GET")
    };
    let body = body.unwrap_or_default().as_bytes();
    let len = u32::try_from(body.len()).ok()?;
    // SAFETY: 字符串都以零结尾，缓冲区都活到调用结束，句柄由 `Handle` 关闭。
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("MoniCat/1.0"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, TIMEOUT_MS, TIMEOUT_MS).ok()?;
        let connect = Handle::new(WinHttpConnect(
            session.0,
            PCWSTR(host.as_ptr()),
            INTERNET_DEFAULT_HTTPS_PORT,
            0,
        ))?;
        let request = Handle::new(WinHttpOpenRequest(
            connect.0,
            method,
            PCWSTR(path.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        WinHttpSendRequest(
            request.0,
            (!lines.is_empty()).then_some(&lines[..]),
            (len > 0).then_some(body.as_ptr().cast()),
            len,
            len,
            0,
        )
        .ok()?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).ok()?;
        let (mut status, mut size) = (0u32, 4u32);
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            PCWSTR::null(),
            Some((&raw mut status).cast()),
            &mut size,
            std::ptr::null_mut(),
        )
        .ok()?;
        let mut got = Vec::new();
        let mut part = vec![0u8; 32 << 10];
        loop {
            let mut read = 0;
            WinHttpReadData(
                request.0,
                part.as_mut_ptr().cast(),
                part.len() as u32,
                &mut read,
            )
            .ok()?;
            if read == 0 {
                break;
            }
            got.extend_from_slice(part.get(..read as usize)?);
            if got.len() > LARGEST {
                return None;
            }
        }
        Some((u16::try_from(status).ok()?, got))
    }
}

/// 下载一个文件；不是成功的回复就不要。
pub fn download(url: &str) -> Option<Vec<u8>> {
    fetch(url, &[], None)
        .filter(|(status, _)| *status == 200)
        .map(|(_, data)| data)
}

/// 用默认浏览器打开网页，或者打开系统设置的某一页。
pub fn browse(url: &str) {
    let url = wide(url);
    // SAFETY: 字符串以零结尾。
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(url.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
}

fn target(account: &str) -> String {
    format!("MoniCat AI/{account}")
}

pub fn saved_key(account: &str) -> Option<String> {
    saved_secret(&target(account))
}

/// 照名字从系统的凭据管理器里取。
pub fn saved_secret(name: &str) -> Option<String> {
    let name = wide(name);
    let mut found: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: 读到的内容在 `CredFree` 之前有效，这里先抄一份。
    unsafe {
        CredReadW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None, &mut found).ok()?;
        let c = &*found;
        let blob = if c.CredentialBlobSize == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec()
        };
        CredFree(found.cast());
        String::from_utf8(blob).ok()
    }
}

/// 存在这台电脑上，由系统加密，只有这个用户读得到。
pub fn save_key(account: &str, key: &str) -> Result<(), String> {
    save_secret(&target(account), key)
}

pub fn save_secret(name: &str, secret: &str) -> Result<(), String> {
    let mut name = wide(name);
    let mut blob = secret.as_bytes().to_vec();
    let made = CREDENTIALW {
        Type: CRED_TYPE_GENERIC,
        TargetName: PWSTR(name.as_mut_ptr()),
        LastWritten: FILETIME::default(),
        CredentialBlobSize: blob.len() as u32,
        CredentialBlob: blob.as_mut_ptr(),
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        ..Default::default()
    };
    // SAFETY: `made` 指到的内容都还活着。
    unsafe { CredWriteW(&made, 0) }.map_err(|e| e.to_string())
}

/// 本来就没有也算删好了。
pub fn forget_key(account: &str) {
    forget_secret(&target(account));
}

pub fn forget_secret(name: &str) {
    let name = wide(name);
    // SAFETY: 字符串以零结尾。
    let _ = unsafe { CredDeleteW(PCWSTR(name.as_ptr()), CRED_TYPE_GENERIC, None) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_addresses_are_split() {
        assert_eq!(split("https://a.b/c?d=e"), Some(("a.b", "/c?d=e")));
        assert_eq!(split("https://a.b"), Some(("a.b", "")));
        assert_eq!(split("http://a.b/c"), None);
        assert_eq!(split("https:///c"), None);
    }

    #[test]
    fn keys_are_kept_and_forgotten() {
        let account = format!("test-{}", std::process::id());
        assert_eq!(saved_key(&account), None);
        save_key(&account, "k-1").unwrap();
        save_key(&account, "k-2").unwrap();
        assert_eq!(saved_key(&account).as_deref(), Some("k-2"));
        forget_key(&account);
        assert_eq!(saved_key(&account), None);
    }

    /// 两家都连得上，而且不认假的 token：`cargo test -- --ignored`。
    #[test]
    #[ignore = "需要网络"]
    fn both_services_reject_a_made_up_key() {
        use moni_core::ai::{Provider, Trouble, Turn, Who, reply, request};
        for provider in Provider::ALL {
            let turns = [Turn {
                who: Who::User,
                text: "OK?".to_owned(),
            }];
            let model = provider.models(moni_core::ai::MODELS)[0].id.clone();
            for search in [false, true] {
                let r = request(provider, &model, "made-up", "OK", &turns, search);
                let mut headers = r.headers;
                headers.push(("Content-Type", "application/json".to_owned()));
                let (status, body) = fetch(&r.url, &headers, Some(&r.body)).expect("连得上");
                let got = reply(provider, status, &String::from_utf8_lossy(&body));
                assert!(matches!(got, Err(Trouble::BadKey)), "{provider:?} {got:?}");
            }
        }
    }
}

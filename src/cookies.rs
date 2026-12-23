use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn is_login_required(error: &str) -> bool {
    let error = error.to_lowercase();
    error.contains("sign in to confirm you’re not a bot")
        || error.contains("sign in to confirm you're not a bot")
        || error.contains("fresh cookies (not necessarily logged in) are needed")
}

pub fn site_home_url(video_url: &str) -> Option<String> {
    let (scheme, rest) = video_url.trim().split_once("://")?;
    if scheme != "http" && scheme != "https" {
        return None;
    }
    let authority = rest.split('/').next()?;
    let host = authority
        .rsplit('@')
        .next()?
        .trim_matches(['[', ']'])
        .split(':')
        .next()?
        .to_lowercase();
    if host.is_empty() {
        return None;
    }
    if host == "youtu.be" || host == "youtube.com" || host.ends_with(".youtube.com") {
        Some("https://www.youtube.com/".to_owned())
    } else if host == "douyin.com" || host.ends_with(".douyin.com") {
        Some("https://www.douyin.com/".to_owned())
    } else {
        Some(format!("{scheme}://{authority}/"))
    }
}

pub fn netscape_cookie_line(
    domain: &str,
    path: &str,
    secure: bool,
    expires: Option<i64>,
    http_only: bool,
    name: &str,
    value: &str,
) -> Option<String> {
    if domain.is_empty()
        || name.is_empty()
        || path.is_empty()
        || [domain, path, name, value]
            .iter()
            .any(|field| field.contains(['\t', '\r', '\n']))
    {
        return None;
    }
    let include_subdomains = domain.starts_with('.');
    let domain = if http_only {
        format!("#HttpOnly_{domain}")
    } else {
        domain.to_owned()
    };
    Some(format!(
        "{domain}\t{}\t{path}\t{}\t{}\t{name}\t{value}",
        if include_subdomains { "TRUE" } else { "FALSE" },
        if secure { "TRUE" } else { "FALSE" },
        expires.filter(|value| *value > 0).unwrap_or(0),
    ))
}

pub fn export_netscape(cookies: &[cookie::Cookie<'static>]) -> Result<String, String> {
    let mut output = String::from("# Netscape HTTP Cookie File\n");
    let mut exported = 0;
    for cookie in cookies {
        let Some(domain) = cookie.domain() else {
            continue;
        };
        // The cookie crate normalizes domain cookies by removing the leading dot.
        // Netscape format needs that dot to send the cookie to subdomains too.
        let domain = if domain.starts_with('.') {
            domain.to_owned()
        } else {
            format!(".{domain}")
        };
        let expires = cookie
            .expires()
            .and_then(|expires| expires.datetime())
            .map(|datetime| datetime.unix_timestamp());
        if let Some(line) = netscape_cookie_line(
            &domain,
            cookie.path().unwrap_or("/"),
            cookie.secure().unwrap_or(false),
            expires,
            cookie.http_only().unwrap_or(false),
            cookie.name(),
            cookie.value(),
        ) {
            output.push_str(&line);
            output.push('\n');
            exported += 1;
        }
    }
    if exported == 0 {
        Err("没有读取到可用于下载的 cookies，请确认已完成登录".to_owned())
    } else {
        Ok(output)
    }
}

pub fn with_cookie_arg(args: &mut Vec<std::ffi::OsString>, cookie_file: Option<&Path>) {
    if let Some(path) = cookie_file {
        args.push("--cookies".into());
        args.push(path.as_os_str().into());
    }
}

#[derive(Clone, Debug)]
pub struct CookieStore {
    directory: PathBuf,
}

impl CookieStore {
    pub fn user() -> Result<Self, String> {
        let base = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .ok_or("无法定位当前用户的数据目录")?;
        Ok(Self::at(base.join("YT-Downloader")))
    }

    pub fn at(directory: PathBuf) -> Self {
        Self { directory }
    }

    pub fn webview_directory(&self) -> PathBuf {
        self.directory.join("webview")
    }

    pub fn save(&self, contents: &str) -> Result<(), String> {
        fs::create_dir_all(&self.directory)
            .map_err(|error| format!("无法创建 cookies 保存目录：{error}"))?;
        let encrypted = protect(contents.as_bytes())?;
        fs::write(self.directory.join("cookies.dat"), encrypted)
            .map_err(|error| format!("无法保存 cookies：{error}"))
    }

    pub fn materialize(&self) -> Result<Option<CookieFile>, String> {
        let stored = self.directory.join("cookies.dat");
        if !stored.exists() {
            return Ok(None);
        }
        let encrypted = fs::read(stored).map_err(|error| format!("无法读取 cookies：{error}"))?;
        let decrypted = unprotect(&encrypted)?;
        let contents = String::from_utf8(decrypted)
            .map_err(|_| "已保存的 cookies 格式无效，请重新登录".to_owned())?;
        fs::create_dir_all(&self.directory)
            .map_err(|error| format!("无法创建 cookies 临时目录：{error}"))?;
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let path = self
            .directory
            .join(format!("yt-dlp-{}-{nonce}.cookies.txt", std::process::id()));
        fs::write(&path, contents).map_err(|error| format!("无法准备 cookies：{error}"))?;
        Ok(Some(CookieFile { path }))
    }
}

#[derive(Debug)]
pub struct CookieFile {
    path: PathBuf,
}

impl CookieFile {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for CookieFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[cfg(windows)]
fn protect(data: &[u8]) -> Result<Vec<u8>, String> {
    crypt(data, true)
}

#[cfg(windows)]
fn unprotect(data: &[u8]) -> Result<Vec<u8>, String> {
    crypt(data, false)
}

#[cfg(not(windows))]
fn protect(_data: &[u8]) -> Result<Vec<u8>, String> {
    Err("当前系统暂不支持安全保存 cookies".to_owned())
}

#[cfg(not(windows))]
fn unprotect(_data: &[u8]) -> Result<Vec<u8>, String> {
    Err("当前系统暂不支持读取已保存的 cookies".to_owned())
}

#[cfg(windows)]
fn crypt(data: &[u8], protect: bool) -> Result<Vec<u8>, String> {
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CryptProtectData, CryptUnprotectData, CRYPTPROTECT_UI_FORBIDDEN, CRYPT_INTEGER_BLOB,
    };

    let length = u32::try_from(data.len()).map_err(|_| "cookies 数据过大".to_owned())?;
    let input = CRYPT_INTEGER_BLOB {
        cbData: length,
        pbData: data.as_ptr().cast_mut(),
    };
    let mut output = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    unsafe {
        let succeeded = if protect {
            CryptProtectData(
                &input,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if succeeded == 0 {
            return Err(format!(
                "Windows cookies 加密/解密失败：{}",
                std::io::Error::last_os_error()
            ));
        }
        let result = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        LocalFree(output.pbData.cast());
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_youtube_bot_login_error_without_matching_other_errors() {
        assert!(is_login_required("ERROR: [youtube] mUbTvXQBqIk: Sign in to confirm you’re not a bot. Use --cookies-from-browser or --cookies"));
        assert!(is_login_required("Sign in to confirm you're not a bot"));
        assert!(!is_login_required("ERROR: Video unavailable"));
    }

    #[test]
    fn recognizes_douyin_fresh_cookie_error() {
        assert!(is_login_required(
            "ERROR: [Douyin] 7707257961332215091: Fresh cookies (not necessarily logged in) are needed"
        ));
        assert!(!is_login_required(
            "WARNING: [Douyin] Failed to download web detail JSON: HTTP Error 403: Forbidden"
        ));
    }

    #[test]
    fn login_browser_opens_the_video_site() {
        assert_eq!(
            site_home_url("https://youtu.be/mUbTvXQBqIk").as_deref(),
            Some("https://www.youtube.com/")
        );
        assert_eq!(
            site_home_url("https://www.bilibili.com/video/BV1xx").as_deref(),
            Some("https://www.bilibili.com/")
        );
        assert_eq!(
            site_home_url("https://v.douyin.com/abc123/").as_deref(),
            Some("https://www.douyin.com/")
        );
        assert_eq!(site_home_url("not a url"), None);
    }

    #[test]
    fn netscape_cookie_preserves_http_only_and_expiry() {
        assert_eq!(
            netscape_cookie_line(
                ".youtube.com",
                "/",
                true,
                Some(2_000_000_000),
                true,
                "SID",
                "secret"
            )
            .as_deref(),
            Some("#HttpOnly_.youtube.com	TRUE	/	TRUE	2000000000	SID	secret")
        );
        assert!(
            netscape_cookie_line(".youtube.com", "/", true, None, false, "BAD	NAME", "value")
                .is_none()
        );
    }

    #[test]
    fn webview_cookie_collection_exports_yt_dlp_format() {
        let cookie = cookie::Cookie::build(("SID", "secret"))
            .domain(".youtube.com")
            .path("/")
            .secure(true)
            .http_only(true)
            .expires(cookie::time::OffsetDateTime::from_unix_timestamp(2_000_000_000).unwrap())
            .build();
        let exported = export_netscape(&[cookie]).unwrap();
        assert!(exported.starts_with("# Netscape HTTP Cookie File\n"));
        assert!(
            exported.contains("#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t2000000000\tSID\tsecret"),
            "{exported:?}"
        );
    }

    #[cfg(windows)]
    #[test]
    fn saved_cookies_are_encrypted_and_temporary_file_is_removed() {
        let directory = std::env::temp_dir().join(format!(
            "yt-cookie-store-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let store = CookieStore::at(directory.clone());
        let contents = "# Netscape HTTP Cookie File\n.youtube.com\tTRUE\t/\tTRUE\t0\tSID\tsecret\n";
        store.save(contents).unwrap();
        let persisted = std::fs::read(directory.join("cookies.dat")).unwrap();
        assert!(!String::from_utf8_lossy(&persisted).contains("secret"));
        let temporary = store.materialize().unwrap().expect("saved cookies");
        assert_eq!(std::fs::read_to_string(temporary.path()).unwrap(), contents);
        let temporary_path = temporary.path().to_owned();
        drop(temporary);
        assert!(!temporary_path.exists());
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn yt_dlp_receives_cookie_file_only_when_available() {
        let mut args = vec!["--version".into()];
        with_cookie_arg(&mut args, Some(Path::new(r"C:\private\cookies.txt")));
        assert_eq!(
            args,
            vec![
                std::ffi::OsString::from("--version"),
                "--cookies".into(),
                r"C:\private\cookies.txt".into()
            ]
        );
        let mut without = vec!["--version".into()];
        with_cookie_arg(&mut without, None);
        assert_eq!(without, vec![std::ffi::OsString::from("--version")]);
    }
}

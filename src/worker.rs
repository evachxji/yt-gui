use crate::{
    best_quality_format, cookies::CookieStore, custom_format, download_args_with_cookies,
    highest_1080_format, is_valid_pe, parse_metadata, parse_progress, DownloadProgress, Quality,
    VideoMetadata,
};
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

const UPDATE_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe";
const LATEST_URL: &str = "https://github.com/yt-dlp/yt-dlp/releases/latest";

#[derive(Clone, Debug)]
pub enum TaskEvent {
    Metadata {
        title: String,
        format_label: String,
    },
    ProbeFinished(VideoMetadata),
    Thumbnail(Vec<u8>),
    Log(String),
    DownloadProgress(DownloadProgress),
    UpdateProgress {
        received: u64,
        total: Option<u64>,
    },
    DownloadFinished {
        result: Result<(), String>,
        cancelled: bool,
    },
    UpdateFinished(Result<String, String>),
}

fn silent(command: &mut Command) {
    command
        .env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000);
    }
}

fn decode_output(bytes: &[u8]) -> String {
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    #[cfg(windows)]
    {
        decode_code_page(bytes, windows_sys::Win32::Globalization::CP_ACP)
    }
    #[cfg(not(windows))]
    {
        String::from_utf8_lossy(bytes).into_owned()
    }
}

#[cfg(windows)]
fn decode_code_page(bytes: &[u8], code_page: u32) -> String {
    use windows_sys::Win32::Globalization::MultiByteToWideChar;

    if bytes.is_empty() {
        return String::new();
    }
    unsafe {
        let length = MultiByteToWideChar(
            code_page,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            std::ptr::null_mut(),
            0,
        );
        if length <= 0 {
            return String::from_utf8_lossy(bytes).into_owned();
        }
        let mut wide = vec![0_u16; length as usize];
        let written = MultiByteToWideChar(
            code_page,
            0,
            bytes.as_ptr(),
            bytes.len() as i32,
            wide.as_mut_ptr(),
            length,
        );
        if written <= 0 {
            return String::from_utf8_lossy(bytes).into_owned();
        }
        String::from_utf16_lossy(&wide[..written as usize])
    }
}

fn agent(timeout: u64) -> ureq::Agent {
    ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(20))
        .timeout_read(Duration::from_secs(timeout))
        .user_agent("YT-Downloader/1.0")
        .build()
}

pub fn tool_version(tool: &Path) -> Result<String, String> {
    let mut command = Command::new(tool);
    command
        .arg("--version")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    silent(&mut command);
    let output = command
        .output()
        .map_err(|error| format!("无法启动 yt-dlp：{error}"))?;
    if !output.status.success() {
        return Err(decode_output(&output.stderr).trim().to_owned());
    }
    Ok(decode_output(&output.stdout).trim().to_owned())
}

pub fn spawn_version_check() -> Receiver<Result<String, String>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let result = agent(20)
            .head(LATEST_URL)
            .call()
            .map_err(|error| format!("检查更新失败：{error}"))
            .and_then(|response| {
                let final_url = response.get_url();
                let tag = final_url.rsplit('/').next().unwrap_or_default();
                if tag.is_empty() || tag == "latest" {
                    Err(format!("无法从发布页地址读取版本：{final_url}"))
                } else {
                    Ok(tag.to_owned())
                }
            });
        let _ = sender.send(result);
    });
    receiver
}

fn forward_output<R: Read + Send + 'static>(
    reader: R,
    sender: Sender<TaskEvent>,
    progress: bool,
) -> JoinHandle<()> {
    thread::spawn(move || {
        let mut reader = BufReader::new(reader);
        let mut bytes = Vec::new();
        loop {
            bytes.clear();
            match reader.read_until(b'\n', &mut bytes) {
                Ok(0) => break,
                Ok(_) => {
                    let line = decode_output(&bytes).trim().to_owned();
                    if line.is_empty() {
                        continue;
                    }
                    if progress {
                        if let Some(value) = parse_progress(&line) {
                            let _ = sender.send(TaskEvent::DownloadProgress(value));
                        }
                    }
                    let _ = sender.send(TaskEvent::Log(line));
                }
                Err(_) => break,
            }
        }
    })
}

fn wait_for_child(
    child: &mut Child,
    cancel: &AtomicBool,
) -> Result<(std::process::ExitStatus, bool), String> {
    loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let status = child
                .wait()
                .map_err(|error| format!("无法结束下载进程：{error}"))?;
            return Ok((status, true));
        }
        match child.try_wait() {
            Ok(Some(status)) => return Ok((status, false)),
            Ok(None) => thread::sleep(Duration::from_millis(60)),
            Err(error) => return Err(format!("无法读取下载进程状态：{error}")),
        }
    }
}

fn probe_video(
    tool: &Path,
    node: &Path,
    runtime_dir: &Path,
    url: &str,
) -> Result<crate::VideoMetadata, String> {
    let cookie_file = CookieStore::user()?.materialize()?;
    let mut args = vec![
        "--dump-single-json".into(),
        "--no-playlist".into(),
        "--no-colors".into(),
        "--js-runtimes".into(),
        format!("node:{}", node.display()).into(),
    ];
    crate::cookies::with_cookie_arg(
        &mut args,
        cookie_file.as_ref().map(crate::cookies::CookieFile::path),
    );
    args.push(url.into());
    let mut command = Command::new(tool);
    command
        .args(args)
        .current_dir(runtime_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    silent(&mut command);
    let output = command
        .output()
        .map_err(|error| format!("无法读取视频信息：{error}"))?;
    if !output.status.success() {
        return Err(format!(
            "无法读取视频信息：{}",
            decode_output(&output.stderr).trim()
        ));
    }
    parse_metadata(&output.stdout)
}

fn download_thumbnail(url: String) -> Option<Vec<u8>> {
    let response = agent(15).get(&url).call().ok()?;
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(12 * 1024 * 1024)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.is_empty() {
        None
    } else {
        Some(bytes)
    }
}

fn spawn_thumbnail(metadata: &VideoMetadata, sender: &Sender<TaskEvent>) {
    if let Some(thumbnail_url) = metadata.thumbnail_url.clone() {
        let thumbnail_sender = sender.clone();
        thread::spawn(move || {
            if let Some(bytes) = download_thumbnail(thumbnail_url) {
                let _ = thumbnail_sender.send(TaskEvent::Thumbnail(bytes));
            }
        });
    }
}

struct DownloadContext {
    tool: PathBuf,
    ffmpeg: PathBuf,
    node: PathBuf,
    runtime_dir: PathBuf,
    output_dir: PathBuf,
    url: String,
}

fn execute_download(
    context: DownloadContext,
    format: String,
    cancel: Arc<AtomicBool>,
    sender: Sender<TaskEvent>,
) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err(String::new());
    }
    let DownloadContext {
        tool,
        ffmpeg,
        node,
        runtime_dir,
        output_dir,
        url,
    } = context;
    let cookie_file = CookieStore::user()?.materialize()?;
    let mut command = Command::new(&tool);
    command
        .args(download_args_with_cookies(
            &format,
            &url,
            &output_dir,
            &ffmpeg,
            &node,
            cookie_file.as_ref().map(crate::cookies::CookieFile::path),
        ))
        .current_dir(runtime_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    silent(&mut command);
    let mut child = command
        .spawn()
        .map_err(|error| format!("无法启动 yt-dlp：{error}"))?;
    let stdout = child.stdout.take().ok_or("无法读取下载输出")?;
    let stderr = child.stderr.take().ok_or("无法读取错误输出")?;
    let stdout_reader = forward_output(stdout, sender.clone(), true);
    let stderr_reader = forward_output(stderr, sender.clone(), true);
    let (status, cancelled) = wait_for_child(&mut child, &cancel)?;
    let _ = stdout_reader.join();
    let _ = stderr_reader.join();
    if cancelled {
        return Err(String::new());
    }
    if !status.success() {
        return Err(match status.code() {
            Some(code) => format!("yt-dlp 已退出（代码 {code}）"),
            None => "yt-dlp 意外结束".to_owned(),
        });
    }
    Ok(())
}

fn finish_download(result: Result<(), String>, cancel: &AtomicBool, sender: &Sender<TaskEvent>) {
    let cancelled = cancel.load(Ordering::Relaxed);
    let _ = sender.send(TaskEvent::DownloadFinished { result, cancelled });
}

pub fn spawn_download(
    tool: PathBuf,
    ffmpeg: PathBuf,
    node: PathBuf,
    runtime_dir: PathBuf,
    output_dir: PathBuf,
    url: String,
    quality: Quality,
) -> (Receiver<TaskEvent>, Arc<AtomicBool>) {
    let (sender, receiver) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    thread::spawn(move || {
        let result = (|| {
            let metadata = probe_video(&tool, &node, &runtime_dir, &url)?;
            let has_1080 = metadata.heights.iter().any(|height| *height >= 1080);
            let (format_label, format) = match quality {
                Quality::Highest1080 => (
                    if has_1080 {
                        "智能选择 · 1080P"
                    } else {
                        "低于 1080P · 已选最高画质"
                    },
                    highest_1080_format(&metadata.heights),
                ),
                Quality::Highest => ("已选最高画质", best_quality_format().to_owned()),
                Quality::Custom => unreachable!("custom quality uses the probe flow"),
            };
            let _ = sender.send(TaskEvent::Metadata {
                title: metadata.title.clone(),
                format_label: format_label.to_owned(),
            });
            spawn_thumbnail(&metadata, &sender);
            execute_download(
                DownloadContext {
                    tool,
                    ffmpeg,
                    node,
                    runtime_dir,
                    output_dir,
                    url,
                },
                format,
                Arc::clone(&worker_cancel),
                sender.clone(),
            )
        })();
        finish_download(result, &worker_cancel, &sender);
    });
    (receiver, cancel)
}

pub fn spawn_probe(
    tool: PathBuf,
    node: PathBuf,
    runtime_dir: PathBuf,
    url: String,
) -> (Receiver<TaskEvent>, Arc<AtomicBool>) {
    let (sender, receiver) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    thread::spawn(
        move || match probe_video(&tool, &node, &runtime_dir, &url) {
            Ok(metadata) => {
                if let Some(url) = metadata.thumbnail_url.clone() {
                    if let Some(bytes) = download_thumbnail(url) {
                        let _ = sender.send(TaskEvent::Thumbnail(bytes));
                    }
                }
                let _ = sender.send(TaskEvent::ProbeFinished(metadata));
            }
            Err(error) => finish_download(Err(error), &worker_cancel, &sender),
        },
    );
    (receiver, cancel)
}

pub fn spawn_custom_download(
    tool: PathBuf,
    ffmpeg: PathBuf,
    node: PathBuf,
    runtime_dir: PathBuf,
    output_dir: PathBuf,
    url: String,
    height: u32,
) -> (Receiver<TaskEvent>, Arc<AtomicBool>) {
    let (sender, receiver) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    thread::spawn(move || {
        let result = execute_download(
            DownloadContext {
                tool,
                ffmpeg,
                node,
                runtime_dir,
                output_dir,
                url,
            },
            custom_format(height),
            Arc::clone(&worker_cancel),
            sender.clone(),
        );
        finish_download(result, &worker_cancel, &sender);
    });
    (receiver, cancel)
}

pub fn install_update(tool: &Path, new_file: &Path, backup: &Path) -> Result<(), String> {
    let bytes = fs::read(new_file).map_err(|error| format!("无法读取更新文件：{error}"))?;
    if !is_valid_pe(&bytes) {
        return Err("下载的文件不是有效的 Windows 程序，旧版本未更改".to_owned());
    }
    if tool.exists() {
        fs::copy(tool, backup).map_err(|error| format!("备份旧版本失败：{error}"))?;
        fs::remove_file(tool)
            .map_err(|error| format!("无法替换 yt-dlp，请关闭正在下载的任务后重试：{error}"))?;
    }
    if let Err(error) = fs::rename(new_file, tool) {
        if backup.exists() {
            let _ = fs::copy(backup, tool);
        }
        return Err(format!("安装更新失败，已尝试恢复旧版本：{error}"));
    }
    Ok(())
}

fn finish_update(
    tool: &Path,
    new_file: &Path,
    backup: &Path,
    file: fs::File,
) -> Result<String, String> {
    drop(file);
    if let Err(error) = install_update(tool, new_file, backup) {
        let _ = fs::remove_file(new_file);
        return Err(error);
    }
    tool_version(tool)
}

pub fn spawn_update(tool: PathBuf) -> Receiver<TaskEvent> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let result = (|| {
            let app_dir = tool.parent().ok_or("无法定位工具目录")?;
            let new_file = app_dir.join("yt-dlp.exe.new");
            let backup = app_dir.join("yt-dlp.exe.bak");
            if new_file.exists() {
                let _ = fs::remove_file(&new_file);
            }
            let response = agent(60)
                .get(UPDATE_URL)
                .call()
                .map_err(|error| format!("下载更新失败：{error}"))?;
            let total = response
                .header("Content-Length")
                .and_then(|value| value.parse::<u64>().ok());
            let mut reader = response.into_reader();
            let mut file = fs::File::create(&new_file)
                .map_err(|error| format!("无法创建更新文件：{error}"))?;
            let mut received = 0_u64;
            let mut buffer = [0_u8; 64 * 1024];
            let download_result = (|| {
                loop {
                    let count = reader
                        .read(&mut buffer)
                        .map_err(|error| format!("读取更新数据失败：{error}"))?;
                    if count == 0 {
                        break;
                    }
                    file.write_all(&buffer[..count])
                        .map_err(|error| format!("写入更新文件失败：{error}"))?;
                    received += count as u64;
                    let _ = sender.send(TaskEvent::UpdateProgress { received, total });
                }
                file.sync_all()
                    .map_err(|error| format!("保存更新文件失败：{error}"))
            })();
            if let Err(error) = download_result {
                let _ = fs::remove_file(&new_file);
                return Err(error);
            }
            finish_update(&tool, &new_file, &backup, file)
        })();
        let _ = sender.send(TaskEvent::UpdateFinished(result));
    });
    receiver
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn test_dir(name: &str) -> PathBuf {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "yt-downloader-{name}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn utf8_output_is_preserved() {
        assert_eq!(
            decode_output("下载失败：you’re".as_bytes()),
            "下载失败：you’re"
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_ansi_output_is_decoded_without_replacement_characters() {
        let bytes = b"\xB4\xED\xCE\xF3\xA3\xBAyou\xA1\xAFre";
        assert_eq!(decode_code_page(bytes, 936), "错误：you’re");
    }

    #[test]
    fn update_replaces_tool_and_keeps_backup() {
        let dir = test_dir("replace");
        let tool = dir.join("yt-dlp.exe");
        let new_file = dir.join("yt-dlp.exe.new");
        let backup = dir.join("yt-dlp.exe.bak");
        fs::write(&tool, b"MZ-old").unwrap();
        fs::write(&new_file, b"MZ-new").unwrap();
        install_update(&tool, &new_file, &backup).unwrap();
        assert_eq!(fs::read(&tool).unwrap(), b"MZ-new");
        assert_eq!(fs::read(&backup).unwrap(), b"MZ-old");
        assert!(!new_file.exists());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn invalid_update_leaves_existing_tool_unchanged() {
        let dir = test_dir("invalid");
        let tool = dir.join("yt-dlp.exe");
        let new_file = dir.join("yt-dlp.exe.new");
        let backup = dir.join("yt-dlp.exe.bak");
        fs::write(&tool, b"MZ-old").unwrap();
        fs::write(&new_file, b"<html>not a tool</html>").unwrap();
        assert!(install_update(&tool, &new_file, &backup).is_err());
        assert_eq!(fs::read(&tool).unwrap(), b"MZ-old");
        assert!(!backup.exists());
        let _ = fs::remove_file(new_file);
        fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn downloaded_update_is_closed_before_install_and_version_check() {
        let dir = test_dir("release-handle");
        let tool = dir.join("yt-dlp.exe");
        let new_file = dir.join("yt-dlp.exe.new");
        let backup = dir.join("yt-dlp.exe.bak");
        fs::write(&tool, b"MZ-old").unwrap();
        let bytes = fs::read("yt-dlp.exe").unwrap();
        let mut file = fs::File::create(&new_file).unwrap();
        file.write_all(&bytes).unwrap();
        file.sync_all().unwrap();

        let result = finish_update(&tool, &new_file, &backup, file);

        let version = result.unwrap();
        assert!(version.chars().any(|character| character.is_ascii_digit()));
        assert_eq!(fs::read(&backup).unwrap(), b"MZ-old");
        fs::remove_dir_all(dir).unwrap();
    }
}

use std::path::PathBuf;

pub struct Runtime {
    pub dir: PathBuf,
    pub tool: PathBuf,
    pub ffmpeg: PathBuf,
    pub node: PathBuf,
}

const YT_DLP: &[u8] = include_bytes!("../yt-dlp.exe");
const FFMPEG: &[u8] = include_bytes!("../ffmpeg.exe");
const NODE: &[u8] = include_bytes!("../node/node.exe");

fn extract_if_needed(path: &PathBuf, bytes: &[u8]) -> Result<(), String> {
    let current = std::fs::metadata(path)
        .ok()
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    if current == bytes.len() as u64 {
        return Ok(());
    }
    let temporary = path.with_extension("extracting");
    std::fs::write(&temporary, bytes)
        .map_err(|error| format!("无法释放 {}：{error}", path.display()))?;
    if path.exists() {
        std::fs::remove_file(path).map_err(|error| format!("无法更新运行时文件：{error}"))?;
    }
    std::fs::rename(&temporary, path).map_err(|error| format!("无法保存运行时文件：{error}"))
}

pub fn prepare_runtime() -> Result<Runtime, String> {
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("YT Downloader").join("runtime");
    std::fs::create_dir_all(&dir).map_err(|error| format!("无法创建运行时目录：{error}"))?;
    let runtime = Runtime {
        tool: dir.join("yt-dlp.exe"),
        ffmpeg: dir.join("ffmpeg.exe"),
        node: dir.join("node.exe"),
        dir,
    };
    extract_if_needed(&runtime.ffmpeg, FFMPEG)?;
    extract_if_needed(&runtime.node, NODE)?;
    if !runtime.tool.exists() {
        extract_if_needed(&runtime.tool, YT_DLP)?;
    }
    Ok(runtime)
}

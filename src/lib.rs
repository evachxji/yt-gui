use std::ffi::OsString;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Quality {
    #[default]
    Highest1080,
    Highest,
    Custom,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DownloadProgress {
    pub fraction: f32,
    pub total: String,
    pub speed: String,
    pub eta: String,
}

pub fn validate_url(raw: &str) -> Result<&str, &'static str> {
    let url = raw.trim();
    if url.is_empty() {
        return Err("请先输入视频链接");
    }
    if !url.starts_with("http://") && !url.starts_with("https://") {
        return Err("请输入以 http:// 或 https:// 开头的链接");
    }
    Ok(url)
}

pub fn download_args(
    format: &str,
    url: &str,
    output_dir: &Path,
    ffmpeg: &Path,
    node: &Path,
) -> Vec<OsString> {
    vec![
        "-f".into(),
        format.into(),
        "--merge-output-format".into(),
        "mp4".into(),
        "--newline".into(),
        "--no-colors".into(),
        "--paths".into(),
        format!("home:{}", output_dir.display()).into(),
        "--ffmpeg-location".into(),
        ffmpeg.as_os_str().into(),
        "--js-runtimes".into(),
        format!("node:{}", node.display()).into(),
        url.into(),
    ]
}

pub fn download_args_with_cookies(
    format: &str,
    url: &str,
    output_dir: &Path,
    ffmpeg: &Path,
    node: &Path,
    cookie_file: Option<&Path>,
) -> Vec<OsString> {
    let mut args = download_args(format, url, output_dir, ffmpeg, node);
    let url = args.pop();
    crate::cookies::with_cookie_arg(&mut args, cookie_file);
    args.extend(url);
    args
}

pub fn parse_progress(line: &str) -> Option<DownloadProgress> {
    if !line.starts_with("[download]") {
        return None;
    }
    let words: Vec<&str> = line.split_whitespace().collect();
    let percent_at = words.iter().position(|word| word.ends_with('%'))?;
    let fraction = words[percent_at]
        .trim_end_matches('%')
        .parse::<f32>()
        .ok()?
        / 100.0;
    let of_at = words.iter().position(|word| *word == "of")?;
    let at_at = words.iter().position(|word| *word == "at")?;
    let eta_at = words.iter().position(|word| *word == "ETA")?;
    if !(percent_at < of_at && of_at < at_at && at_at < eta_at && eta_at + 1 < words.len()) {
        return None;
    }
    Some(DownloadProgress {
        fraction: fraction.clamp(0.0, 1.0),
        total: words[of_at + 1..at_at].join(" "),
        speed: words[at_at + 1..eta_at].join(" "),
        eta: words[eta_at + 1].to_owned(),
    })
}

pub fn parse_destination(line: &str) -> Option<PathBuf> {
    if let Some(path) = line.strip_prefix("[download] Destination: ") {
        return Some(PathBuf::from(path.trim()));
    }
    line.strip_prefix("[Merger] Merging formats into ")
        .map(|path| PathBuf::from(path.trim().trim_matches('"')))
}

pub fn is_valid_pe(bytes: &[u8]) -> bool {
    bytes.starts_with(b"MZ")
}

#[derive(Clone, Debug, PartialEq)]
pub struct VideoMetadata {
    pub title: String,
    pub thumbnail_url: Option<String>,
    pub heights: Vec<u32>,
    pub formats: Vec<VideoFormat>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VideoFormat {
    pub format_id: String,
    pub height: Option<u32>,
    pub filesize: Option<u64>,
    pub approximate: bool,
    pub has_audio: bool,
    pub has_video: bool,
    pub tbr: Option<f64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ResolutionOption {
    pub height: u32,
    pub format_id: String,
    pub size: Option<u64>,
    pub approximate: bool,
}

pub fn resolution_options(metadata: &VideoMetadata) -> Vec<ResolutionOption> {
    use std::collections::BTreeMap;

    let best_audio = metadata
        .formats
        .iter()
        .filter(|format| !format.has_video && format.has_audio)
        .max_by(|left, right| left.tbr.unwrap_or(0.0).total_cmp(&right.tbr.unwrap_or(0.0)));
    let mut by_height: BTreeMap<u32, &VideoFormat> = BTreeMap::new();
    for format in metadata.formats.iter().filter(|format| format.has_video) {
        let Some(height) = format.height else {
            continue;
        };
        if by_height
            .get(&height)
            .is_none_or(|current| current.tbr.unwrap_or(0.0) <= format.tbr.unwrap_or(0.0))
        {
            by_height.insert(height, format);
        }
    }
    by_height
        .into_iter()
        .rev()
        .map(|(height, video)| {
            let size = if video.has_audio {
                video.filesize
            } else {
                match (video.filesize, best_audio.and_then(|audio| audio.filesize)) {
                    (Some(video_size), Some(audio_size)) => Some(video_size + audio_size),
                    _ => None,
                }
            };
            ResolutionOption {
                height,
                format_id: video.format_id.clone(),
                size,
                approximate: video.approximate
                    || (!video.has_audio && best_audio.is_some_and(|audio| audio.approximate)),
            }
        })
        .collect()
}

pub fn custom_format(height: u32) -> String {
    format!("bestvideo[height={height}]+bestaudio/best[height={height}]")
}

pub fn best_quality_format() -> &'static str {
    "bestvideo+bestaudio/best"
}

pub fn highest_1080_format(heights: &[u32]) -> String {
    if heights.iter().any(|height| *height >= 1080) {
        "bestvideo[height=1080]+bestaudio/bestvideo[height<=1080]+bestaudio/best[height<=1080]"
            .to_owned()
    } else {
        "bestvideo+bestaudio/best".to_owned()
    }
}

pub fn parse_metadata(json: &[u8]) -> Result<VideoMetadata, String> {
    let value: serde_json::Value =
        serde_json::from_slice(json).map_err(|error| format!("无法解析视频信息：{error}"))?;
    let title = value
        .get("title")
        .and_then(|value| value.as_str())
        .unwrap_or("未命名视频")
        .to_owned();
    let thumbnail_url = value
        .get("thumbnail")
        .and_then(|value| value.as_str())
        .map(str::to_owned);
    let heights = value
        .get("formats")
        .and_then(|value| value.as_array())
        .map(|formats| {
            formats
                .iter()
                .filter_map(|format| format.get("height")?.as_u64())
                .map(|height| height as u32)
                .collect()
        })
        .unwrap_or_default();
    let duration = value.get("duration").and_then(|value| value.as_f64());
    let formats = value
        .get("formats")
        .and_then(|value| value.as_array())
        .map(|formats| {
            formats
                .iter()
                .map(|format| {
                    let tbr = format.get("tbr").and_then(|value| value.as_f64());
                    let exact_size = format.get("filesize").and_then(|value| value.as_u64());
                    let approximate_size = format
                        .get("filesize_approx")
                        .and_then(|value| value.as_u64())
                        .or_else(|| match (tbr, duration) {
                            (Some(tbr), Some(duration)) => {
                                Some((tbr * 1000.0 * duration / 8.0) as u64)
                            }
                            _ => None,
                        });
                    let has_video = format
                        .get("vcodec")
                        .and_then(|value| value.as_str())
                        .is_some_and(|codec| codec != "none");
                    VideoFormat {
                        format_id: format
                            .get("format_id")
                            .and_then(|value| value.as_str())
                            .unwrap_or_default()
                            .to_owned(),
                        height: format
                            .get("height")
                            .and_then(|value| value.as_u64())
                            .map(|height| height as u32),
                        filesize: exact_size.or(approximate_size),
                        approximate: exact_size.is_none() && approximate_size.is_some(),
                        has_audio: format
                            .get("acodec")
                            .and_then(|value| value.as_str())
                            .map(|codec| codec != "none")
                            .unwrap_or(true),
                        has_video,
                        tbr,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    Ok(VideoMetadata {
        title,
        thumbnail_url,
        heights,
        formats,
    })
}

pub fn update_available(current: &str, latest: &str) -> bool {
    let latest = latest.trim().trim_start_matches('v');
    !latest.is_empty() && current.trim() != latest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_1080_when_1080_or_higher_exists() {
        let format = highest_1080_format(&[2160, 1440, 1080, 720]);
        assert!(format.contains("height=1080"));
    }

    #[test]
    fn selects_best_when_video_has_no_1080_or_higher() {
        assert_eq!(highest_1080_format(&[720, 480]), "bestvideo+bestaudio/best");
    }

    #[test]
    fn highest_quality_always_uses_best_video_and_audio() {
        assert_eq!(best_quality_format(), "bestvideo+bestaudio/best");
        assert!(!best_quality_format().contains("height="));
    }

    #[test]
    fn reads_title_thumbnail_and_format_heights() {
        let metadata = parse_metadata(br#"{"title":"A video","thumbnail":"https://img.test/cover.jpg","formats":[{"height":360},{"height":1080}]}"#).unwrap();
        assert_eq!(metadata.title, "A video");
        assert_eq!(
            metadata.thumbnail_url.as_deref(),
            Some("https://img.test/cover.jpg")
        );
        assert_eq!(metadata.heights, vec![360, 1080]);
    }

    #[test]
    fn custom_resolution_options_include_audio_size_and_sort_descending() {
        let metadata = parse_metadata(br#"{"title":"Video","duration":100,"formats":[{"format_id":"360","height":360,"filesize":1000,"vcodec":"avc1","acodec":"none"},{"format_id":"1080-low","height":1080,"filesize":5000,"tbr":100,"vcodec":"avc1","acodec":"none"},{"format_id":"1080-best","height":1080,"filesize":9000,"tbr":500,"vcodec":"avc1","acodec":"none"},{"format_id":"audio","filesize":2000,"vcodec":"none","acodec":"mp4a"}]}"#).unwrap();
        let options = resolution_options(&metadata);
        assert_eq!(options.len(), 2);
        assert_eq!(options[0].height, 1080);
        assert_eq!(options[0].format_id, "1080-best");
        assert_eq!(options[0].size, Some(11000));
        assert_eq!(options[1].height, 360);
        assert_eq!(options[1].size, Some(3000));
    }

    #[test]
    fn custom_format_targets_the_confirmed_height() {
        let format = custom_format(1440);
        assert!(format.contains("height=1440"));
        assert!(format.contains("bestaudio"));
    }

    #[test]
    fn only_different_latest_version_requires_update() {
        assert!(!update_available("2026.12.12", "2026.12.12"));
        assert!(update_available("2026.12.12", "2026.12.20"));
        assert!(!update_available("2026.12.12", ""));
    }

    #[test]
    fn url_must_not_be_empty() {
        assert_eq!(validate_url("  "), Err("请先输入视频链接"));
    }

    #[test]
    fn url_must_use_http_or_https() {
        assert_eq!(
            validate_url("not a url"),
            Err("请输入以 http:// 或 https:// 开头的链接")
        );
        assert_eq!(
            validate_url("  https://youtu.be/abc  "),
            Ok("https://youtu.be/abc")
        );
    }

    #[test]
    fn default_arguments_include_mp4_output_and_local_runtimes() {
        let args = download_args(
            &highest_1080_format(&[1080]),
            "https://youtu.be/abc",
            Path::new("D:\\videos"),
            Path::new("D:\\yt\\ffmpeg.exe"),
            Path::new("D:\\yt\\node.exe"),
        );
        let args: Vec<String> = args
            .into_iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(args
            .windows(2)
            .any(|pair| pair[0] == "-f" && pair[1].contains("height=1080")));
        assert!(args
            .windows(2)
            .any(|pair| pair == ["--merge-output-format", "mp4"]));
        assert!(args
            .windows(2)
            .any(|pair| pair == ["--paths", "home:D:\\videos"]));
        assert!(args
            .windows(2)
            .any(|pair| pair == ["--ffmpeg-location", "D:\\yt\\ffmpeg.exe"]));
        assert_eq!(
            args.last().map(String::as_str),
            Some("https://youtu.be/abc")
        );
    }

    #[test]
    fn download_cookie_argument_precedes_the_video_url() {
        let args = download_args_with_cookies(
            "best",
            "https://youtu.be/abc",
            Path::new(r"D:\videos"),
            Path::new(r"D:\yt\ffmpeg.exe"),
            Path::new(r"D:\yt\node.exe"),
            Some(Path::new(r"C:\private\cookies.txt")),
        );
        let args: Vec<String> = args
            .into_iter()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        let cookie_at = args.iter().position(|arg| arg == "--cookies").unwrap();
        assert_eq!(args[cookie_at + 1], r"C:\private\cookies.txt");
        assert!(cookie_at + 2 < args.len());
        assert_eq!(args.last().unwrap(), "https://youtu.be/abc");
    }

    #[test]
    fn parses_standard_download_progress() {
        let progress =
            parse_progress("[download]  42.3% of   10.00MiB at    1.25MiB/s ETA 00:08").unwrap();
        assert!((progress.fraction - 0.423).abs() < f32::EPSILON);
        assert_eq!(progress.total, "10.00MiB");
        assert_eq!(progress.speed, "1.25MiB/s");
        assert_eq!(progress.eta, "00:08");
    }

    #[test]
    fn ignores_non_progress_lines() {
        assert_eq!(parse_progress("[youtube] abc: Downloading webpage"), None);
        assert_eq!(parse_progress("[download] Destination: video.mp4"), None);
    }

    #[test]
    fn parses_download_and_merge_destinations() {
        assert_eq!(
            parse_destination("[download] Destination: D:\\videos\\my video.mp4"),
            Some(PathBuf::from("D:\\videos\\my video.mp4"))
        );
        assert_eq!(
            parse_destination("[Merger] Merging formats into \"D:\\videos\\my video.mp4\""),
            Some(PathBuf::from("D:\\videos\\my video.mp4"))
        );
    }

    #[test]
    fn update_validation_rejects_html_and_accepts_pe() {
        assert!(is_valid_pe(b"MZ\0\0"));
        assert!(!is_valid_pe(b"<html>error</html>"));
        assert!(!is_valid_pe(b"M"));
    }
}

pub mod worker;

pub mod cookies;

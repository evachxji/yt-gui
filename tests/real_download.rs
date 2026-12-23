use std::path::PathBuf;
use std::time::{Duration, Instant};
use yt_downloader::worker::{spawn_download, TaskEvent};
use yt_downloader::Quality;

#[test]
#[ignore = "uses network access and downloads a real short video"]
fn downloads_direct_video_with_best_available_quality() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let output =
        std::env::temp_dir().join(format!("yt-downloader-real-test-{}", std::process::id()));
    std::fs::create_dir_all(&output).unwrap();
    let (receiver, _cancel) = spawn_download(
        root.join("yt-dlp.exe"),
        root.join("ffmpeg.exe"),
        root.join("node/node.exe"),
        root.clone(),
        output.clone(),
        "https://www.w3schools.com/html/mov_bbb.mp4".to_owned(),
        Quality::Highest1080,
    );
    let started = Instant::now();
    let mut format_label = String::new();
    let mut saw_progress = false;
    let mut succeeded = false;
    while started.elapsed() < Duration::from_secs(240) && !succeeded {
        let event = receiver
            .recv_timeout(Duration::from_secs(60))
            .expect("timed out waiting for worker event");
        println!("{event:?}");
        match event {
            TaskEvent::Metadata {
                title,
                format_label: label,
            } => {
                assert!(!title.is_empty());
                format_label = label;
            }
            TaskEvent::Thumbnail(bytes) => {
                assert!(image::load_from_memory(&bytes).is_ok());
            }
            TaskEvent::DownloadProgress(_) => saw_progress = true,
            TaskEvent::DownloadFinished { result, cancelled } => {
                assert!(!cancelled);
                result.unwrap();
                succeeded = true;
            }
            _ => {}
        }
    }
    assert!(succeeded, "download did not finish within 240 seconds");
    assert_eq!(format_label, "低于 1080P · 已选最高画质");
    assert!(saw_progress, "no download progress was reported");
    assert!(std::fs::read_dir(&output)
        .unwrap()
        .flatten()
        .any(|entry| entry.path().extension().is_some_and(|ext| ext == "mp4")));
    std::fs::remove_dir_all(output).unwrap();
}

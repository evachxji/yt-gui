use std::path::PathBuf;
use std::time::{Duration, Instant};
use yt_downloader::worker::{spawn_download, TaskEvent};
use yt_downloader::Quality;

#[test]
#[ignore = "uses network access and downloads two real short videos"]
fn accepts_two_download_workers_at_the_same_time() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let output =
        std::env::temp_dir().join(format!("yt-downloader-multi-test-{}", std::process::id()));
    let first_output = output.join("first");
    let second_output = output.join("second");
    std::fs::create_dir_all(&first_output).unwrap();
    std::fs::create_dir_all(&second_output).unwrap();
    let spawn = |target: PathBuf| {
        spawn_download(
            root.join("yt-dlp.exe"),
            root.join("ffmpeg.exe"),
            root.join("node/node.exe"),
            root.clone(),
            target,
            "https://www.w3schools.com/html/mov_bbb.mp4".to_owned(),
            Quality::Highest1080,
        )
    };
    let (first, _cancel_first) = spawn(first_output);
    let (second, _cancel_second) = spawn(second_output);
    let started = Instant::now();
    let mut first_done = false;
    let mut second_done = false;
    while started.elapsed() < Duration::from_secs(240) && !(first_done && second_done) {
        while let Ok(event) = first.try_recv() {
            println!("first: {event:?}");
            if let TaskEvent::DownloadFinished { result, .. } = event {
                result.unwrap();
                first_done = true;
            }
        }
        while let Ok(event) = second.try_recv() {
            println!("second: {event:?}");
            if let TaskEvent::DownloadFinished { result, .. } = event {
                result.unwrap();
                second_done = true;
            }
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(
        first_done && second_done,
        "both independently submitted tasks should complete"
    );
    std::fs::remove_dir_all(output).unwrap();
}

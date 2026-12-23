use std::path::PathBuf;
use std::time::Duration;
use yt_downloader::resolution_options;
use yt_downloader::worker::{spawn_custom_download, spawn_probe, TaskEvent};

#[test]
#[ignore = "uses network access to probe and download a real video"]
fn custom_flow_probes_sizes_then_downloads_confirmed_height() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let url = "https://www.bilibili.com/video/BV1GJ411x7h7/".to_owned();
    let (probe, _probe_cancel) = spawn_probe(
        root.join("yt-dlp.exe"),
        root.join("node/node.exe"),
        root.clone(),
        url.clone(),
    );
    let mut options = None;
    for _ in 0..20 {
        match probe.recv_timeout(Duration::from_secs(60)).unwrap() {
            TaskEvent::ProbeFinished(metadata) => {
                let parsed = resolution_options(&metadata);
                assert!(!parsed.is_empty());
                assert!(parsed
                    .windows(2)
                    .all(|pair| pair[0].height >= pair[1].height));
                assert!(parsed.iter().all(|option| option.size.is_some()));
                options = Some(parsed);
                break;
            }
            TaskEvent::DownloadFinished { result, .. } => panic!("probe failed: {result:?}"),
            _ => {}
        }
    }
    let options = options.expect("metadata was not received");
    let height = options.last().unwrap().height;
    let output =
        std::env::temp_dir().join(format!("yt-downloader-custom-test-{}", std::process::id()));
    std::fs::create_dir_all(&output).unwrap();
    let (download, _cancel) = spawn_custom_download(
        root.join("yt-dlp.exe"),
        root.join("ffmpeg.exe"),
        root.join("node/node.exe"),
        root,
        output.clone(),
        url,
        height,
    );
    let mut completed = false;
    for _ in 0..100 {
        if let TaskEvent::DownloadFinished { result, .. } =
            download.recv_timeout(Duration::from_secs(60)).unwrap()
        {
            result.unwrap();
            completed = true;
            break;
        }
    }
    assert!(completed);
    assert!(std::fs::read_dir(&output)
        .unwrap()
        .flatten()
        .any(|entry| entry.path().extension().is_some_and(|ext| ext == "mp4")));
    std::fs::remove_dir_all(output).unwrap();
}

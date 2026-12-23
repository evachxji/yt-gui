use std::time::Duration;
use yt_downloader::worker::spawn_version_check;

#[test]
#[ignore = "uses GitHub network access"]
fn checks_latest_yt_dlp_release() {
    let receiver = spawn_version_check();
    let result = receiver.recv_timeout(Duration::from_secs(35)).unwrap();
    println!("{result:?}");
    assert!(result.is_ok());
}

//! Opt-in live test. No authentication secrets or signed links in diagnostics.
#![cfg(windows)]

#[test]
#[ignore = "requires an authorized YouTube Music recording"]
fn native_youtube_audio() {
    let id = std::env::var("VELOCE_YOUTUBE_VIDEO_ID").expect("set authorized video ID");
    let result = std::process::Command::new(env!("CARGO_BIN_EXE_veloce"))
        .args(["engine-headless", &format!("yt:{id}")])
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert!(result.status.success(), "native live playback failed");
    assert!(String::from_utf8_lossy(&result.stderr).contains("playback_provider=innertube"));
    assert!(String::from_utf8_lossy(&result.stdout).lines().any(|s| {
        let row: serde_json::Value = serde_json::from_str(s).unwrap();
        row["event"] == "track_complete"
            && row["duration_verified"] == true
            && row["samples"].as_u64().is_some_and(|v| v > 4096)
    }));
}

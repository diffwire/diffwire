//! The app's own program as a parse worker, started without its window.
#![cfg(windows)]

use std::{
    io::Write,
    os::windows::process::CommandExt,
    process::{Command, Stdio},
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[test]
fn the_app_answers_as_a_worker_and_ends_with_its_input() {
    let folder = tempfile::tempdir().unwrap();
    let mut worker = Command::new(env!("CARGO_BIN_EXE_diffwire"))
        .arg("parse-worker")
        .env("LOCALAPPDATA", folder.path())
        .env("RUST_LOG", "trace")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .unwrap();
    let request = br#"{"ListDirectory":{"raw":"[]"}}"#;
    let mut requests = worker.stdin.take().unwrap();
    for _ in 0..2 {
        let length = u32::try_from(request.len()).unwrap().to_le_bytes();
        requests.write_all(&length).unwrap();
        requests.write_all(request).unwrap();
    }
    drop(requests);
    let output = worker.wait_with_output().unwrap();
    assert!(output.status.success());
    // Nothing but "ready", then for each job "read" and the reply: a log line would break the
    // protocol.
    let (ready, replies) = output.stdout.split_at(4);
    assert_eq!(ready, [0; 4]);
    assert_eq!(replies, b"\0\0\0\0\x09\0\0\0{\"Ok\":[]}".repeat(2));
    assert!(output.stderr.is_empty());
    assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 0);
}

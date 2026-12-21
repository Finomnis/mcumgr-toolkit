//! `--json-progress` of the CLI against the simulated device of the library's tests

use std::io::Write;
use std::process::{Command, Output, Stdio};

use serde_json::{Value, json};
use sim::SimDevice;
use sim::image::ImageBuilder;
use sim::udp::UdpServer;

#[allow(dead_code, clippy::collapsible_if)]
#[path = "../../mcumgr-toolkit/tests/zephyr_sim/sim/mod.rs"]
mod sim;

const REMOTE_FILE: &str = "/lfs1/file.bin";

/// Runs `mcumgrctl` over UDP against `device`, with `stdin` as input
fn mcumgrctl(device: SimDevice, args: &[&str], stdin: &[u8]) -> Output {
    let server = UdpServer::start(device);

    let mut child = Command::new(env!("CARGO_BIN_EXE_mcumgrctl"))
        .args(["--udp", &server.addr().to_string()])
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(stdin).unwrap();

    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    output
}

/// Runs `mcumgrctl` with `--json-progress` and returns the printed messages
fn progress_messages(device: SimDevice, args: &[&str], stdin: &[u8]) -> Vec<Value> {
    let output = mcumgrctl(device, &[&["--json-progress"], args].concat(), stdin);
    assert!(output.stdout.is_empty());

    parse_messages(output.stderr)
}

fn parse_messages(stderr: Vec<u8>) -> Vec<Value> {
    String::from_utf8(stderr)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

#[track_caller]
fn assert_transfer_messages(messages: &[Value], total: usize) {
    assert!(messages.len() > 1);
    for message in messages {
        let current = &message["current"];
        assert!(current.is_u64());
        assert_eq!(
            message,
            &json!({"type": "progress", "current": current, "total": total})
        );
    }
    assert_eq!(messages.last().unwrap()["current"], total);
}

fn test_image() -> Vec<u8> {
    ImageBuilder::new((2, 0, 0, 0))
        .body(vec![0x10; 3000])
        .build()
}

#[test]
fn image_upload() {
    let image = test_image();
    let messages = progress_messages(
        SimDevice::with_firmware(),
        &["image", "upload", "-"],
        &image,
    );
    assert_transfer_messages(&messages, image.len());
}

#[test]
fn fs_upload() {
    let data = vec![0x10; 3000];
    let messages = progress_messages(
        SimDevice::with_firmware(),
        &["fs", "upload", "-", REMOTE_FILE],
        &data,
    );
    assert_transfer_messages(&messages, data.len());
}

#[test]
fn fs_download() {
    let data = vec![0x10; 3000];
    let device = SimDevice::with_firmware();
    device
        .lock()
        .fs
        .files
        .insert(REMOTE_FILE.into(), data.clone());

    let local = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("json_progress_download");
    let messages = progress_messages(
        device,
        &["fs", "download", REMOTE_FILE, local.to_str().unwrap()],
        &[],
    );

    assert_transfer_messages(&messages, data.len());
    assert_eq!(std::fs::read(local).unwrap(), data);
}

#[test]
fn fs_download_to_stdout_is_not_mixed_with_progress() {
    let data = vec![0x10; 3000];
    let device = SimDevice::with_firmware();
    device
        .lock()
        .fs
        .files
        .insert(REMOTE_FILE.into(), data.clone());

    let output = mcumgrctl(
        device,
        &["--json-progress", "fs", "download", REMOTE_FILE, "-"],
        &[],
    );

    assert_eq!(output.stdout, data);
    assert_transfer_messages(&parse_messages(output.stderr), data.len());
}

#[test]
fn firmware_update() {
    let image = test_image();
    let messages = progress_messages(
        SimDevice::with_firmware(),
        &["firmware", "update", "-"],
        &image,
    );

    assert_eq!(
        messages[0],
        json!({"type": "progress", "step": "Detecting bootloader ..."})
    );
    assert!(messages.contains(&json!({
        "type": "progress",
        "step": "Uploading new firmware ...",
        "current": image.len(),
        "total": image.len(),
    })));
    assert_eq!(
        messages.last().unwrap(),
        &json!({"type": "progress", "step": "Triggering device reboot ..."})
    );
}

#[test]
fn no_progress_messages_without_the_flag() {
    let output = mcumgrctl(
        SimDevice::with_firmware(),
        &["--json", "image", "upload", "-"],
        &test_image(),
    );

    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
}

//! `--progress-lines` of the CLI against the simulated device of the library's tests

use std::io::Write;
use std::process::{Command, Output, Stdio};

use sim::SimDevice;
use sim::image::ImageBuilder;
use sim::udp::UdpServer;

#[allow(dead_code, clippy::collapsible_if)]
#[path = "../../mcumgr-toolkit/tests/zephyr_sim/sim/mod.rs"]
mod sim;

/// Uploads `image` with `mcumgrctl image upload -` over UDP
fn upload_image(image: &[u8], args: &[&str]) -> Output {
    let server = UdpServer::start(SimDevice::with_firmware());

    let mut child = Command::new(env!("CARGO_BIN_EXE_mcumgrctl"))
        .args(["--udp", &server.addr().to_string()])
        .args(args)
        .args(["image", "upload", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(image).unwrap();

    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    output
}

#[test]
fn progress_lines_are_printed_to_stderr() {
    let image = ImageBuilder::new((2, 0, 0, 0))
        .body(vec![0x10; 3000])
        .build();
    let len = image.len();

    let output = upload_image(&image, &["--progress-lines"]);

    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8(output.stderr).unwrap();
    let lines: Vec<&str> = stderr.lines().collect();
    assert!(lines.len() > 1);
    assert!(
        lines
            .iter()
            .all(|line| line.starts_with("progress: ") && line.ends_with(&format!(" {len}")))
    );
    assert_eq!(
        lines.last(),
        Some(&format!("progress: {len} {len}").as_str())
    );
}

#[test]
fn no_progress_output_without_the_flag() {
    let image = ImageBuilder::new((2, 0, 0, 0)).build();

    let output = upload_image(&image, &[]);

    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
}

use std::process::Command;

fn bto_ir() -> Command {
    Command::new(env!("CARGO_BIN_EXE_bto-ir"))
}

#[test]
fn help_lists_the_main_workflows() {
    let output = bto_ir().arg("--help").output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains("send"));
    assert!(stdout.contains("capture"));
    assert!(stdout.contains("device"));
    assert!(stdout.contains("--device <PATH>"));
    assert!(!stdout.contains("BUS:ADDR"));

    let output = bto_ir().args(["device", "--help"]).output().unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("check"));
}

#[test]
fn relative_hidraw_path_is_rejected_before_open() {
    let output = bto_ir()
        .args(["--device", "hidraw3", "device", "check"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("絶対path"));
}

#[test]
fn busy_device_fails_before_hid_io_even_through_an_alias() {
    use std::fs::{self, File};
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::{DirBuilderExt, symlink};
    use std::sync::mpsc;
    use std::time::Duration;

    // An ordinary file cannot pass HID validation, even if locking regresses.
    let root = std::env::temp_dir().join(format!("bto-ir-lock-{}", std::process::id()));
    fs::DirBuilder::new().mode(0o700).create(&root).unwrap();
    let node = root.join("fixture");
    let alias = root.join("alias");
    let holder = File::create_new(&node).unwrap();
    symlink(&node, &alias).unwrap();
    // SAFETY: holder owns the fd. A shared lock also catches accidental
    // use of LOCK_SH instead of LOCK_EX in the transport.
    let rc = unsafe { libc::flock(holder.as_raw_fd(), libc::LOCK_SH | libc::LOCK_NB) };
    assert_eq!(rc, 0);
    let (release, wait) = mpsc::channel();
    let watchdog = std::thread::spawn(move || {
        // Bound the test even if the transport regresses to blocking mode.
        let _ = wait.recv_timeout(Duration::from_secs(5));
        drop(holder);
    });

    let run = |args: &[&str]| {
        bto_ir()
            .arg("--device")
            .arg(&alias)
            .args(args)
            .output()
            .unwrap()
    };
    for args in [
        &["device", "check"][..],
        &["device", "info"],
        &["capture", "record"],
        &["send", "code", "A1B2C3D4", "--format", "nec"],
    ] {
        let output = run(args);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("使用中"));
    }
    assert!(matches!(
        bto_ir::Device::open_path(&node),
        Err(bto_ir::Error::Device(message)) if message.contains("使用中")
    ));
    let preview = run(&["send", "code", "A1B2C3D4", "--format", "nec", "--dry-run"]);
    assert!(preview.status.success());
    release.send(()).unwrap();
    watchdog.join().unwrap();

    // Two independent opens reach identification: failed validation must
    // release the lock too.
    for _ in 0..2 {
        let output = run(&["device", "check"]);
        assert!(!output.status.success());
        assert!(String::from_utf8_lossy(&output.stderr).contains("HID identity"));
    }
    fs::remove_file(alias).unwrap();
    fs::remove_file(node).unwrap();
    fs::remove_dir(root).unwrap();
}

#[test]
fn code_dry_run_does_not_need_hardware() {
    let output = bto_ir()
        .args(["send", "code", "A1B2C3D4", "--format", "nec", "--dry-run"])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.contains(r#""operation": "send-code""#));
    assert!(stdout.contains(r#""pulse_count": 34"#));
}

#[test]
fn malformed_code_fails_before_usb_access() {
    let output = bto_ir()
        .args(["send", "code", "xyz", "--format", "nec"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("コードが不正"));
}

#[test]
fn raw_dry_run_accepts_stdin() {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = bto_ir()
        .args(["send", "raw", "--dry-run"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"0x00,0x28,0x00,0x15")
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(r#""pulse_count": 1"#));
    assert!(stdout.contains(r#""frequency_hz": 38000"#));
}

#[test]
fn raw_json_uses_embedded_frequency_unless_overridden() {
    let document = r#"{"format":"bto-ir-raw","version":1,"frequency_hz":40000,"data":[0,40,0,21]}"#;
    let output = bto_ir()
        .args(["send", "raw", document, "--dry-run"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains(r#""frequency_hz": 40000"#));

    let output = bto_ir()
        .args(["send", "raw", document, "--frequency", "38000", "--dry-run"])
        .output()
        .unwrap();
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains(r#""frequency_hz": 38000"#));
}

#[test]
fn timings_dry_run_accepts_stdin_and_frequency_override() {
    use std::io::Write;
    use std::process::Stdio;

    let document = r#"{
        "format":"bto-ir-timings",
        "version":1,
        "frequency_hz":40000,
        "pulses_us":[[1010,520],[315,710]]
    }"#;
    let mut child = bto_ir()
        .args(["send", "timings", "--frequency", "38000", "--dry-run"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(document.as_bytes())
        .unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(r#""operation": "send-timings""#));
    assert!(stdout.contains(r#""frequency_hz": 38000"#));
    assert!(stdout.contains(r#""duration_us": 2555"#));
    assert!(stdout.contains(r#""pulse_count": 2"#));
}

#[test]
fn malformed_timings_fail_before_usb_access() {
    let document = r#"{"format":"bto-ir-timings","version":1,"pulses_us":[[0,0]]}"#;
    let output = bto_ir()
        .args(["send", "timings", document, "--dry-run"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("タイミングデータが不正"));
}

use std::fs;
use std::io::{self, IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use bto_ir::protocol::encode_code;
use bto_ir::{
    Controller, DEFAULT_FREQUENCY, HidrawTransport, IrFormat, format_legacy_raw, list_devices,
    parse_hex_code, parse_raw_signal, parse_timing_signal, raw_bytes_to_pulses, timings_to_pulses,
    validate_frequency,
};
use clap::{Args, Parser, Subcommand, ValueEnum};
use serde::Serialize;
use serde_json::json;

#[derive(Debug, Parser)]
#[command(
    name = "bto-ir",
    version,
    about = "USB赤外線リモコンアドバンスで赤外線信号を学習・送信するCLI",
    long_about = "Bit Trade One USB IR Remote Controller Advance (22ea:003a) で、赤外線コードの送信・学習・再生を行います。",
    arg_required_else_help = true,
    propagate_version = true
)]
struct Cli {
    /// 使用するhidraw deviceまたはudevの安定symlink（`device list`で確認）
    #[arg(long, value_name = "PATH", global = true)]
    device: Option<PathBuf>,

    /// 実行内容を詳しく表示（-vv も指定可能）
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    verbose: u8,

    /// 成功メッセージを表示しない
    #[arg(short, long, global = true)]
    quiet: bool,

    #[command(subcommand)]
    command: TopCommand,
}

#[derive(Debug, Subcommand)]
enum TopCommand {
    /// 赤外線を送信する
    Send(SendArgs),
    /// 赤外線を学習（受信）する
    Capture(CaptureArgs),
    /// 接続中のUSBデバイスを調べる
    Device(DeviceArgs),
}

#[derive(Debug, Args)]
struct SendArgs {
    #[command(subcommand)]
    command: SendCommand,
}

#[derive(Debug, Subcommand)]
enum SendCommand {
    /// AEHA/NEC/SONY/MITSUBISHIコードを送信
    Code(SendCodeArgs),
    /// 学習済み生データをそのまま送信
    Raw(SendRawArgs),
    /// マイクロ秒単位のMARK／SPACE列を送信
    Timings(SendTimingsArgs),
}

#[derive(Debug, Args)]
struct SendCodeArgs {
    /// 16進コード（例: A1B2C3D4、0xA1:0xB2:0xC3:0xD4）
    code: String,

    /// 赤外線フォーマット
    #[arg(short = 't', long, value_enum)]
    format: CliIrFormat,

    /// キャリア周波数 (Hz)
    #[arg(short = 'f', long, default_value_t = DEFAULT_FREQUENCY, value_parser = parse_frequency_arg)]
    frequency: u32,

    /// 送信回数
    #[arg(short, long, default_value_t = 1, value_parser = parse_repeat)]
    repeat: u16,

    /// USBへ送信せず、生成内容だけ表示
    #[arg(long)]
    dry_run: bool,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum CliIrFormat {
    /// 家電製品協会 (AEHA) フォーマット
    Aeha,
    /// NEC フォーマット
    Nec,
    /// Sony SIRC フォーマット
    Sony,
    /// 三菱フォーマット
    Mitsubishi,
}

impl From<CliIrFormat> for IrFormat {
    fn from(value: CliIrFormat) -> Self {
        match value {
            CliIrFormat::Aeha => Self::Aeha,
            CliIrFormat::Nec => Self::Nec,
            CliIrFormat::Sony => Self::Sony,
            CliIrFormat::Mitsubishi => Self::Mitsubishi,
        }
    }
}

#[derive(Debug, Args)]
struct SendRawArgs {
    /// `0x00,0x28,...` またはJSON配列。省略時は標準入力から読む
    #[arg(value_name = "DATA", conflicts_with = "file")]
    data: Option<String>,

    /// 生データをファイルから読む
    #[arg(short = 'i', long, value_name = "PATH", conflicts_with = "data")]
    file: Option<PathBuf>,

    /// キャリア周波数 (Hz)。省略時はJSON内の値、なければ38000
    #[arg(short = 'f', long, value_parser = parse_frequency_arg)]
    frequency: Option<u32>,

    /// 送信回数
    #[arg(short, long, default_value_t = 1, value_parser = parse_repeat)]
    repeat: u16,

    /// USBへ送信せず、解析結果だけ表示
    #[arg(long)]
    dry_run: bool,
}

#[derive(Debug, Args)]
struct SendTimingsArgs {
    /// `bto-ir-timings` JSON。省略時は標準入力から読む
    #[arg(value_name = "JSON", conflicts_with = "file")]
    data: Option<String>,

    /// タイミングJSONをファイルから読む
    #[arg(short = 'i', long, value_name = "PATH", conflicts_with = "data")]
    file: Option<PathBuf>,

    /// キャリア周波数 (Hz)。省略時はJSON内の値、なければ38000
    #[arg(short = 'f', long, value_parser = parse_frequency_arg)]
    frequency: Option<u32>,

    /// 送信回数
    #[arg(short, long, default_value_t = 1, value_parser = parse_repeat)]
    repeat: u16,

    /// USBへ送信せず、変換結果だけ表示
    #[arg(long)]
    dry_run: bool,
}

#[derive(Debug, Args)]
struct CaptureArgs {
    #[command(subcommand)]
    command: CaptureCommand,
}

#[derive(Debug, Subcommand)]
enum CaptureCommand {
    /// 学習を開始する（停止するまでデバイス内に記録）
    Start(CaptureStartArgs),
    /// 学習を停止する
    Stop,
    /// 最後に学習した生データを読み出す
    Read(CaptureReadArgs),
    /// 開始・待機・停止・読み出しを1コマンドで行う
    Record(CaptureRecordArgs),
}

#[derive(Debug, Args)]
struct CaptureStartArgs {
    /// キャリア周波数 (Hz)
    #[arg(short = 'f', long, default_value_t = DEFAULT_FREQUENCY, value_parser = parse_frequency_arg)]
    frequency: u32,
}

#[derive(Debug, Args)]
struct CaptureReadArgs {
    /// 読み出す前に受信を停止する
    #[arg(long)]
    stop: bool,

    /// 学習開始時のキャリア周波数 (Hz)。JSONメタデータに保存
    #[arg(short = 'f', long, default_value_t = DEFAULT_FREQUENCY, value_parser = parse_frequency_arg)]
    frequency: u32,

    #[command(flatten)]
    output: CaptureOutputArgs,
}

#[derive(Debug, Args)]
struct CaptureRecordArgs {
    /// 受信を待つ秒数（0.1〜300）
    #[arg(short, long, default_value_t = 3.0, value_parser = parse_duration)]
    duration: f64,

    /// キャリア周波数 (Hz)
    #[arg(short = 'f', long, default_value_t = DEFAULT_FREQUENCY, value_parser = parse_frequency_arg)]
    frequency: u32,

    #[command(flatten)]
    output: CaptureOutputArgs,
}

#[derive(Debug, Args)]
struct CaptureOutputArgs {
    /// 出力形式
    #[arg(long, value_enum, default_value_t = OutputFormat::Legacy)]
    format: OutputFormat,

    /// 結果を書き込むファイル（省略時は標準出力）
    #[arg(short, long, value_name = "PATH")]
    output: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, ValueEnum)]
enum OutputFormat {
    /// 旧C版と互換の `0x00,0x01,...`
    Legacy,
    /// メタデータ付きJSON
    Json,
}

#[derive(Debug, Args)]
struct DeviceArgs {
    #[command(subcommand)]
    command: DeviceCommand,
}

#[derive(Debug, Subcommand)]
enum DeviceCommand {
    /// 接続中の対応デバイスを列挙
    List {
        /// JSONで出力
        #[arg(long)]
        json: bool,
    },
    /// 選択したデバイスとファームウェアの情報を表示
    Info {
        /// JSONで出力
        #[arg(long)]
        json: bool,
    },
    /// 選択したdeviceを開いてidentityを検証（USB commandは送信しない）
    Check {
        /// JSONで出力
        #[arg(long)]
        json: bool,
    },
}

#[derive(Serialize)]
struct CaptureDocument<'a> {
    format: &'static str,
    version: u8,
    frequency_hz: u32,
    pulse_count: usize,
    byte_count: usize,
    data: &'a [u8],
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    ensure_not_setid()?;
    let cli = Cli::parse();
    match cli.command {
        TopCommand::Send(args) => run_send(args, cli.device, cli.verbose, cli.quiet),
        TopCommand::Capture(args) => run_capture(args, cli.device, cli.verbose, cli.quiet),
        TopCommand::Device(args) => run_device(args, cli.device, cli.verbose),
    }
}

/// Refuse accidental setuid/setgid installation. Device access should be granted by udev.
fn ensure_not_setid() -> Result<()> {
    let Ok(status) = fs::read_to_string("/proc/self/status") else {
        return Ok(());
    };
    for field in ["Uid:", "Gid:"] {
        let Some(line) = status.lines().find(|line| line.starts_with(field)) else {
            continue;
        };
        let mut values = line.split_whitespace().skip(1);
        let real = values.next();
        let effective = values.next();
        if real.is_some() && effective.is_some() && real != effective {
            bail!(
                "setuid/setgidでは実行できません。通常ユーザー権限とudevルールを使用してください"
            );
        }
    }
    Ok(())
}

fn run_send(args: SendArgs, device: Option<PathBuf>, verbose: u8, quiet: bool) -> Result<()> {
    match args.command {
        SendCommand::Code(args) => {
            let code = parse_hex_code(&args.code)?;
            let format = IrFormat::from(args.format);
            let pulses = encode_code(format, &code)?;
            if args.dry_run {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "operation": "send-code",
                        "format": format.to_string(),
                        "code": code.iter().map(|byte| format!("{byte:02x}")).collect::<String>(),
                        "frequency_hz": args.frequency,
                        "repeat": args.repeat,
                        "pulse_count": pulses.len(),
                    }))?
                );
                return Ok(());
            }

            let mut controller = open_controller(device.as_deref(), verbose)?;
            for index in 0..args.repeat {
                if verbose > 1 {
                    eprintln!("送信 {}/{}", index + 1, args.repeat);
                }
                controller.send_pulses(&pulses, args.frequency)?;
            }
            status(
                quiet,
                format!(
                    "{} コード（{}バイト）を {} Hz で送信しました",
                    format,
                    code.len(),
                    args.frequency
                ),
            );
        }
        SendCommand::Raw(args) => {
            let input = read_input(args.data.as_deref(), args.file.as_deref(), "生データ")?;
            let signal = parse_raw_signal(&input)?;
            let frequency = args
                .frequency
                .or(signal.frequency_hz)
                .unwrap_or(DEFAULT_FREQUENCY);
            let data = signal.data;
            let pulses = raw_bytes_to_pulses(&data)?;
            if args.dry_run {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "operation": "send-raw",
                        "frequency_hz": frequency,
                        "repeat": args.repeat,
                        "byte_count": data.len(),
                        "pulse_count": pulses.len(),
                    }))?
                );
                return Ok(());
            }

            let mut controller = open_controller(device.as_deref(), verbose)?;
            for index in 0..args.repeat {
                if verbose > 1 {
                    eprintln!("送信 {}/{}", index + 1, args.repeat);
                }
                controller.send_pulses(&pulses, frequency)?;
            }
            status(
                quiet,
                format!(
                    "生データ（{}パルス）を {} Hz で送信しました",
                    pulses.len(),
                    frequency
                ),
            );
        }
        SendCommand::Timings(args) => {
            let input = read_input(args.data.as_deref(), args.file.as_deref(), "タイミングJSON")?;
            let signal = parse_timing_signal(&input)?;
            let frequency = args
                .frequency
                .or(signal.frequency_hz)
                .unwrap_or(DEFAULT_FREQUENCY);
            let duration_us = signal.pulses_us.iter().fold(0_u64, |total, pulse| {
                total + u64::from(pulse.mark_us) + u64::from(pulse.space_us)
            });
            let pulses = timings_to_pulses(&signal.pulses_us, frequency)?;
            if args.dry_run {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "operation": "send-timings",
                        "frequency_hz": frequency,
                        "repeat": args.repeat,
                        "duration_us": duration_us,
                        "pulse_count": pulses.len(),
                    }))?
                );
                return Ok(());
            }

            let mut controller = open_controller(device.as_deref(), verbose)?;
            for index in 0..args.repeat {
                if verbose > 1 {
                    eprintln!("送信 {}/{}", index + 1, args.repeat);
                }
                controller.send_pulses(&pulses, frequency)?;
            }
            status(
                quiet,
                format!(
                    "タイミングデータ（{}パルス、{} us）を {} Hz で送信しました",
                    pulses.len(),
                    duration_us,
                    frequency
                ),
            );
        }
    }
    Ok(())
}

fn run_capture(args: CaptureArgs, device: Option<PathBuf>, verbose: u8, quiet: bool) -> Result<()> {
    let mut controller = open_controller(device.as_deref(), verbose)?;
    match args.command {
        CaptureCommand::Start(args) => {
            controller.capture_start(args.frequency)?;
            status(quiet, format!("{} Hz で受信を開始しました", args.frequency));
        }
        CaptureCommand::Stop => {
            controller.capture_stop()?;
            status(quiet, "受信を停止しました");
        }
        CaptureCommand::Read(args) => {
            if args.stop {
                controller.capture_stop()?;
            }
            let data = controller.capture_read()?;
            emit_capture(&data, args.frequency, &args.output)?;
            if verbose > 0 {
                eprintln!(
                    "{}パルス（{}バイト）を読み出しました",
                    data.len() / 4,
                    data.len()
                );
            }
        }
        CaptureCommand::Record(args) => {
            controller.capture_start(args.frequency)?;
            if !quiet {
                eprintln!(
                    "受信中です。{:.1}秒以内にリモコンのボタンを押してください…",
                    args.duration
                );
            }
            thread::sleep(Duration::from_secs_f64(args.duration));
            controller.capture_stop()?;
            let data = controller.capture_read()?;
            emit_capture(&data, args.frequency, &args.output)?;
            if verbose > 0 {
                eprintln!(
                    "{}パルス（{}バイト）を読み出しました",
                    data.len() / 4,
                    data.len()
                );
            }
        }
    }
    Ok(())
}

fn run_device(args: DeviceArgs, device_path: Option<PathBuf>, verbose: u8) -> Result<()> {
    match args.command {
        DeviceCommand::List { json } => {
            let devices = list_devices()?;
            if json {
                println!("{}", serde_json::to_string_pretty(&devices)?);
            } else if devices.is_empty() {
                println!("対応デバイスは接続されていません");
            } else {
                println!("PATH          VID:PID    IFACE");
                for device in devices {
                    println!(
                        "{:<13} {:04x}:{:04x} {:02x}",
                        device.path.display(),
                        device.vendor_id,
                        device.product_id,
                        device.interface_number
                    );
                }
            }
        }
        DeviceCommand::Info { json } => {
            let transport = open_transport(device_path.as_deref())?;
            let info = transport.info().clone();
            if verbose > 0 {
                eprintln!("hidraw device {}を開きました", info.path.display());
            }
            let mut controller = Controller::new(transport);
            let firmware = controller.firmware_version()?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "path": info.path,
                        "vendor_id": format!("{:04x}", info.vendor_id),
                        "product_id": format!("{:04x}", info.product_id),
                        "interface_number": info.interface_number,
                        "firmware_version": firmware,
                    }))?
                );
            } else {
                println!("Device:   {}", info.path.display());
                println!("USB ID:   {:04x}:{:04x}", info.vendor_id, info.product_id);
                println!("Interface: {:02x}", info.interface_number);
                println!("Firmware: {firmware}");
            }
        }
        DeviceCommand::Check { json } => {
            let transport = open_transport(device_path.as_deref())?;
            let info = transport.info();
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "path": info.path,
                        "vendor_id": format!("{:04x}", info.vendor_id),
                        "product_id": format!("{:04x}", info.product_id),
                        "interface_number": info.interface_number,
                    }))?
                );
            } else {
                println!("Device:    {}", info.path.display());
                println!("USB ID:    {:04x}:{:04x}", info.vendor_id, info.product_id);
                println!("Interface: {:02x}", info.interface_number);
                println!("Identity:  OK");
            }
        }
    }
    Ok(())
}

fn open_controller(device_path: Option<&Path>, verbose: u8) -> Result<Controller<HidrawTransport>> {
    let transport = open_transport(device_path)?;
    if verbose > 0 {
        eprintln!(
            "hidraw device {}を開きました",
            transport.info().path.display()
        );
    }
    Ok(Controller::new(transport))
}

fn open_transport(device_path: Option<&Path>) -> Result<HidrawTransport> {
    match device_path {
        Some(path) => HidrawTransport::open_path(path).map_err(Into::into),
        None => HidrawTransport::open().map_err(Into::into),
    }
}

fn read_input(inline: Option<&str>, file: Option<&Path>, description: &str) -> Result<String> {
    if let Some(value) = inline {
        return Ok(value.to_owned());
    }
    if let Some(path) = file {
        return fs::read_to_string(path)
            .with_context(|| format!("{} を読み込めません", path.display()));
    }
    if io::stdin().is_terminal() {
        bail!("{description}を引数、--file PATH、または標準入力で指定してください");
    }
    let mut input = String::new();
    io::stdin()
        .read_to_string(&mut input)
        .context("標準入力を読み込めません")?;
    Ok(input)
}

fn emit_capture(data: &[u8], frequency_hz: u32, args: &CaptureOutputArgs) -> Result<()> {
    let rendered = match args.format {
        OutputFormat::Legacy => format!("{}\n", format_legacy_raw(data)),
        OutputFormat::Json => {
            serde_json::to_string_pretty(&CaptureDocument {
                format: "bto-ir-raw",
                version: 1,
                frequency_hz,
                pulse_count: data.len() / 4,
                byte_count: data.len(),
                data,
            })? + "\n"
        }
    };
    if let Some(path) = &args.output {
        fs::write(path, rendered)
            .with_context(|| format!("{} に書き込めません", path.display()))?;
    } else {
        print!("{rendered}");
    }
    Ok(())
}

fn parse_frequency_arg(value: &str) -> std::result::Result<u32, String> {
    let frequency = value
        .parse::<u32>()
        .map_err(|_| "周波数は整数で指定してください".to_owned())?;
    validate_frequency(frequency).map_err(|error| error.to_string())?;
    Ok(frequency)
}

fn parse_repeat(value: &str) -> std::result::Result<u16, String> {
    let repeat = value
        .parse::<u16>()
        .map_err(|_| "送信回数は1〜1000の整数で指定してください".to_owned())?;
    if (1..=1000).contains(&repeat) {
        Ok(repeat)
    } else {
        Err("送信回数は1〜1000の範囲で指定してください".to_owned())
    }
}

fn parse_duration(value: &str) -> std::result::Result<f64, String> {
    let duration = value
        .parse::<f64>()
        .map_err(|_| "待機時間は秒数で指定してください".to_owned())?;
    if duration.is_finite() && (0.1..=300.0).contains(&duration) {
        Ok(duration)
    } else {
        Err("待機時間は0.1〜300秒の範囲で指定してください".to_owned())
    }
}

fn status(quiet: bool, message: impl std::fmt::Display) {
    if !quiet {
        println!("{message}");
    }
}

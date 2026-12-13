use std::str::FromStr;

use crate::error::{Error, Result};

pub const VENDOR_ID: u16 = 0x22ea;
pub const PRODUCT_ID: u16 = 0x003a;
pub const HID_INTERFACE: u8 = 3;
pub const PACKET_SIZE: usize = 64;
pub const DEFAULT_FREQUENCY: u32 = 38_000;
pub const MIN_FREQUENCY: u32 = 25_000;
pub const MAX_FREQUENCY: u32 = 50_000;
pub const MAX_CODE_BYTES: usize = 300;
pub const MAX_RAW_BYTES: usize = 9_600;
pub const MAX_CAPTURE_PULSES: usize = MAX_RAW_BYTES / 4;
const PULSES_PER_PACKET: usize = 14;

/// One carrier-on / carrier-off pair, expressed in the device's timer counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pulse {
    pub on: u16,
    pub off: u16,
}

/// One carrier-on (MARK) / carrier-off (SPACE) pair in microseconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimingPulse {
    pub mark_us: u32,
    pub space_us: u32,
}

impl TimingPulse {
    pub const fn new(mark_us: u32, space_us: u32) -> Self {
        Self { mark_us, space_us }
    }
}

/// Device-independent timing data and optional carrier-frequency metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimingSignal {
    pub pulses_us: Vec<TimingPulse>,
    pub frequency_hz: Option<u32>,
}

impl Pulse {
    pub const fn new(on: u16, off: u16) -> Self {
        Self { on, off }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IrFormat {
    /// 家電製品協会 (AEHA) フォーマット
    Aeha,
    /// NEC フォーマット
    Nec,
    /// Sony SIRC フォーマット
    Sony,
    /// 三菱フォーマット
    Mitsubishi,
}

impl IrFormat {
    fn timings(self) -> (Pulse, Pulse, Pulse) {
        match self {
            Self::Aeha => (
                Pulse::new(0x007b, 0x003d),
                Pulse::new(0x000f, 0x000f),
                Pulse::new(0x000f, 0x002e),
            ),
            Self::Nec => (
                Pulse::new(0x015a, 0x00ad),
                Pulse::new(0x0016, 0x0016),
                Pulse::new(0x0016, 0x0041),
            ),
            Self::Sony => (
                Pulse::new(0x005c, 0x0017),
                Pulse::new(0x0017, 0x0017),
                Pulse::new(0x002e, 0x0017),
            ),
            Self::Mitsubishi => (
                Pulse::new(0x0000, 0x0000),
                Pulse::new(0x000f, 0x001f),
                Pulse::new(0x000f, 0x004d),
            ),
        }
    }
}

impl std::fmt::Display for IrFormat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let name = match self {
            Self::Aeha => "AEHA",
            Self::Nec => "NEC",
            Self::Sony => "SONY",
            Self::Mitsubishi => "MITSUBISHI",
        };
        f.write_str(name)
    }
}

/// Device I/O abstraction. Keeping this tiny makes the packet layer testable without hardware.
pub trait Transport {
    fn exchange(&mut self, request: &[u8]) -> Result<Vec<u8>>;
}

/// High-level interface to the controller firmware.
pub struct Controller<T> {
    transport: T,
}

impl<T: Transport> Controller<T> {
    pub fn new(transport: T) -> Self {
        Self { transport }
    }

    pub fn send_code(&mut self, format: IrFormat, code: &[u8], frequency: u32) -> Result<()> {
        let pulses = encode_code(format, code)?;
        self.send_pulses(&pulses, frequency)
    }

    pub fn send_raw(&mut self, data: &[u8], frequency: u32) -> Result<()> {
        let pulses = raw_bytes_to_pulses(data)?;
        self.send_pulses(&pulses, frequency)
    }

    pub fn send_timings(&mut self, timings: &[TimingPulse], frequency: u32) -> Result<()> {
        let pulses = timings_to_pulses(timings, frequency)?;
        self.send_pulses(&pulses, frequency)
    }

    pub fn send_pulses(&mut self, pulses: &[Pulse], frequency: u32) -> Result<()> {
        validate_frequency(frequency)?;
        let packets = build_data_packets(pulses)?;

        for packet in &packets {
            let response = self.transport.exchange(packet)?;
            expect_status(&response, 0x34, true)?;
        }

        let mut request = [0_u8; PACKET_SIZE];
        request[0] = 0x35;
        request[1..3].copy_from_slice(&(frequency as u16).to_be_bytes());
        request[3..5].copy_from_slice(&(pulses.len() as u16).to_be_bytes());
        let response = self.transport.exchange(&request)?;
        expect_status(&response, 0x35, true)
    }

    pub fn capture_start(&mut self, frequency: u32) -> Result<()> {
        validate_frequency(frequency)?;
        let mut request = [0_u8; PACKET_SIZE];
        request[0] = 0x31;
        request[1..3].copy_from_slice(&(frequency as u16).to_be_bytes());
        let response = self.transport.exchange(&request)?;
        expect_status(&response, 0x31, true)
    }

    pub fn capture_stop(&mut self) -> Result<()> {
        let mut request = [0_u8; PACKET_SIZE];
        request[0] = 0x32;
        let response = self.transport.exchange(&request)?;
        expect_status(&response, 0x32, false)
    }

    pub fn capture_read(&mut self) -> Result<Vec<u8>> {
        let mut data = Vec::new();
        let mut expected_total = None;
        let mut expected_start = 0_usize;

        loop {
            let mut request = [0_u8; PACKET_SIZE];
            request[0] = 0x33;
            let response = self.transport.exchange(&request)?;
            if response.len() < 6 {
                return Err(Error::ShortResponse {
                    command: 0x33,
                    minimum: 6,
                    actual: response.len(),
                });
            }
            if response[0] != 0x33 {
                return Err(Error::UnexpectedResponse {
                    command: 0x33,
                    response,
                });
            }

            let total = u16::from_be_bytes([response[1], response[2]]) as usize;
            let start = u16::from_be_bytes([response[3], response[4]]) as usize;
            let count = response[5] as usize;

            if total > MAX_CAPTURE_PULSES {
                return Err(Error::InvalidCapture(format!(
                    "パルス数 {total} が上限 {MAX_CAPTURE_PULSES} を超えています"
                )));
            }
            if expected_total.is_some_and(|value| value != total) {
                return Err(Error::InvalidCapture(
                    "応答途中で総パルス数が変化しました".into(),
                ));
            }
            expected_total = Some(total);

            if count == 0 {
                if start != expected_start || total != expected_start {
                    return Err(Error::InvalidCapture(format!(
                        "終端位置が一致しません（start={start}, expected={expected_start}, total={total}）"
                    )));
                }
                return Ok(data);
            }

            let payload_len = count.checked_mul(4).ok_or_else(|| {
                Error::InvalidCapture("応答ペイロード長がオーバーフローしました".into())
            })?;
            if count > PULSES_PER_PACKET
                || start != expected_start
                || start > total
                || count > total - start
                || 6 + payload_len > response.len()
                || 6 + payload_len > PACKET_SIZE
            {
                return Err(Error::InvalidCapture(format!(
                    "チャンク範囲が不正です（start={start}, count={count}, total={total}, response={} bytes）",
                    response.len()
                )));
            }

            data.extend_from_slice(&response[6..6 + payload_len]);
            expected_start += count;
        }
    }

    pub fn firmware_version(&mut self) -> Result<String> {
        let response = self.transport.exchange(&[0x56])?;
        if response.len() < 2 {
            return Err(Error::ShortResponse {
                command: 0x56,
                minimum: 2,
                actual: response.len(),
            });
        }
        if response[0] != 0x56 {
            return Err(Error::UnexpectedResponse {
                command: 0x56,
                response,
            });
        }
        let bytes = response[1..]
            .iter()
            .copied()
            .take_while(|byte| *byte != 0)
            .collect::<Vec<_>>();
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub fn into_inner(self) -> T {
        self.transport
    }
}

pub fn validate_frequency(frequency: u32) -> Result<()> {
    if (MIN_FREQUENCY..=MAX_FREQUENCY).contains(&frequency) {
        Ok(())
    } else {
        Err(Error::InvalidFrequency(frequency))
    }
}

/// Parses a compact hexadecimal code. `0x`, whitespace, `:`, `-`, `_`, and `,`
/// separators are accepted, so both `A1B2C3D4` and `0xA1:0xB2:0xC3:0xD4` work.
pub fn parse_hex_code(input: &str) -> Result<Vec<u8>> {
    let mut digits = String::new();
    let mut chars = input.trim().chars().peekable();

    while let Some(ch) = chars.next() {
        if ch == '0'
            && chars
                .peek()
                .is_some_and(|next| *next == 'x' || *next == 'X')
        {
            chars.next();
        } else if ch.is_ascii_hexdigit() {
            digits.push(ch);
        } else if ch.is_ascii_whitespace() || matches!(ch, ':' | '-' | '_' | ',') {
            continue;
        } else {
            return Err(Error::InvalidCode(format!(
                "使用できない文字 `{ch}` があります"
            )));
        }
    }

    if digits.is_empty() {
        return Err(Error::InvalidCode("空です".into()));
    }
    if digits.len() % 2 != 0 {
        return Err(Error::InvalidCode(
            "16進数の桁数は偶数である必要があります".into(),
        ));
    }
    if digits.len() / 2 > MAX_CODE_BYTES {
        return Err(Error::TooMuchData {
            actual: digits.len() / 2,
            maximum: MAX_CODE_BYTES,
        });
    }

    digits
        .as_bytes()
        .chunks_exact(2)
        .map(|pair| {
            let text = std::str::from_utf8(pair).expect("hex input is ASCII");
            u8::from_str_radix(text, 16)
                .map_err(|_| Error::InvalidCode(format!("`{text}` は16進数ではありません")))
        })
        .collect()
}

/// Raw pulse data and optional metadata read from an input document.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RawSignal {
    pub data: Vec<u8>,
    pub frequency_hz: Option<u32>,
}

/// Parses captured raw data and preserves metadata from a JSON document.
pub fn parse_raw_signal(input: &str) -> Result<RawSignal> {
    let trimmed = input.trim();
    if trimmed.starts_with('[') || trimmed.starts_with('{') {
        let value: serde_json::Value = serde_json::from_str(trimmed)
            .map_err(|error| Error::InvalidRawData(format!("JSONを解析できません: {error}")))?;
        let (values, frequency_hz) = match &value {
            serde_json::Value::Array(values) => (values, None),
            serde_json::Value::Object(object) => {
                let values = object
                    .get("data")
                    .and_then(serde_json::Value::as_array)
                    .ok_or_else(|| {
                        Error::InvalidRawData("JSONオブジェクトに `data` 配列がありません".into())
                    })?;
                let frequency_hz = object
                    .get("frequency_hz")
                    .map(|value| {
                        let number = value.as_u64().ok_or_else(|| {
                            Error::InvalidRawData(
                                "`frequency_hz` は符号なし整数で指定してください".into(),
                            )
                        })?;
                        let frequency = u32::try_from(number).map_err(|_| {
                            Error::InvalidRawData(format!(
                                "`frequency_hz` の値 {number} が大きすぎます"
                            ))
                        })?;
                        validate_frequency(frequency).map_err(|_| {
                            Error::InvalidRawData(format!(
                                "`frequency_hz` は {MIN_FREQUENCY}〜{MAX_FREQUENCY} Hzの範囲で指定してください"
                            ))
                        })?;
                        Ok(frequency)
                    })
                    .transpose()?;
                (values, frequency_hz)
            }
            _ => {
                return Err(Error::InvalidRawData(
                    "JSONは配列または `data` 配列を持つオブジェクトにしてください".into(),
                ));
            }
        };
        let bytes = values
            .iter()
            .map(|value| {
                let number = value.as_u64().ok_or_else(|| {
                    Error::InvalidRawData(format!("{value} は符号なし整数ではありません"))
                })?;
                u8::try_from(number)
                    .map_err(|_| Error::InvalidRawData(format!("{number} は0〜255の範囲外です")))
            })
            .collect::<Result<Vec<_>>>()?;
        return Ok(RawSignal {
            data: validate_raw_bytes(bytes)?,
            frequency_hz,
        });
    }

    let without_comments = trimmed
        .lines()
        .map(|line| line.split_once('#').map_or(line, |(body, _)| body))
        .collect::<Vec<_>>()
        .join(" ");
    let tokens = without_comments
        .split(|ch: char| ch == ',' || ch.is_ascii_whitespace())
        .filter(|token| !token.is_empty());
    let mut bytes = Vec::new();
    for token in tokens {
        let value = if let Some(hex) = token
            .strip_prefix("0x")
            .or_else(|| token.strip_prefix("0X"))
        {
            u16::from_str_radix(hex, 16)
        } else {
            u16::from_str(token)
        }
        .map_err(|_| Error::InvalidRawData(format!("`{token}` をバイト値として解釈できません")))?;
        bytes.push(
            u8::try_from(value)
                .map_err(|_| Error::InvalidRawData(format!("{value} は0〜255の範囲外です")))?,
        );
    }
    Ok(RawSignal {
        data: validate_raw_bytes(bytes)?,
        frequency_hz: None,
    })
}

/// Parses captured raw data in legacy (`0x00,0x28,...`) or JSON form.
///
/// Use [`parse_raw_signal`] when metadata such as the carrier frequency is
/// needed. This compatibility helper returns only the pulse bytes.
pub fn parse_raw_data(input: &str) -> Result<Vec<u8>> {
    Ok(parse_raw_signal(input)?.data)
}

/// Parses a versioned, device-independent JSON timing document.
pub fn parse_timing_signal(input: &str) -> Result<TimingSignal> {
    let value: serde_json::Value = serde_json::from_str(input.trim())
        .map_err(|error| Error::InvalidTimings(format!("JSONを解析できません: {error}")))?;
    let object = value
        .as_object()
        .ok_or_else(|| Error::InvalidTimings("JSONの最上位はオブジェクトにしてください".into()))?;

    let format = object
        .get("format")
        .and_then(serde_json::Value::as_str)
        .ok_or_else(|| {
            Error::InvalidTimings("`format`に文字列`bto-ir-timings`を指定してください".into())
        })?;
    if format != "bto-ir-timings" {
        return Err(Error::InvalidTimings(format!(
            "未対応の`format`です: `{format}`"
        )));
    }

    let version = object
        .get("version")
        .and_then(serde_json::Value::as_u64)
        .ok_or_else(|| Error::InvalidTimings("`version`に整数1を指定してください".into()))?;
    if version != 1 {
        return Err(Error::InvalidTimings(format!(
            "未対応の`version`です: {version}"
        )));
    }

    let frequency_hz = object
        .get("frequency_hz")
        .map(|value| {
            let number = value.as_u64().ok_or_else(|| {
                Error::InvalidTimings("`frequency_hz`は符号なし整数で指定してください".into())
            })?;
            let frequency = u32::try_from(number).map_err(|_| {
                Error::InvalidTimings(format!("`frequency_hz`の値{number}が大きすぎます"))
            })?;
            validate_frequency(frequency).map_err(|_| {
                Error::InvalidTimings(format!(
                    "`frequency_hz`は{MIN_FREQUENCY}〜{MAX_FREQUENCY} Hzの範囲で指定してください"
                ))
            })?;
            Ok(frequency)
        })
        .transpose()?;

    let values = object
        .get("pulses_us")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| {
            Error::InvalidTimings("`pulses_us`にMARK／SPACEの配列を指定してください".into())
        })?;
    if values.is_empty() {
        return Err(Error::InvalidTimings("`pulses_us`が空です".into()));
    }
    if values.len() > MAX_CAPTURE_PULSES {
        return Err(Error::TooMuchData {
            actual: values.len(),
            maximum: MAX_CAPTURE_PULSES,
        });
    }

    let pulses_us = values
        .iter()
        .enumerate()
        .map(|(index, value)| {
            let pair = value.as_array().ok_or_else(|| {
                Error::InvalidTimings(format!(
                    "`pulses_us[{index}]`は`[MARK, SPACE]`配列にしてください"
                ))
            })?;
            if pair.len() != 2 {
                return Err(Error::InvalidTimings(format!(
                    "`pulses_us[{index}]`の要素数は2にしてください"
                )));
            }
            let duration = |part: usize, name: &str| {
                let number = pair[part].as_u64().ok_or_else(|| {
                    Error::InvalidTimings(format!(
                        "`pulses_us[{index}][{part}]`（{name}）は符号なし整数で指定してください"
                    ))
                })?;
                u32::try_from(number).map_err(|_| {
                    Error::InvalidTimings(format!(
                        "`pulses_us[{index}][{part}]`の値{number}が大きすぎます"
                    ))
                })
            };
            Ok(TimingPulse::new(
                duration(0, "MARK")?,
                duration(1, "SPACE")?,
            ))
        })
        .collect::<Result<Vec<_>>>()?;

    Ok(TimingSignal {
        pulses_us,
        frequency_hz,
    })
}

/// Converts microsecond MARK/SPACE pairs to the controller's carrier-period counts.
pub fn timings_to_pulses(timings: &[TimingPulse], frequency: u32) -> Result<Vec<Pulse>> {
    validate_frequency(frequency)?;
    if timings.is_empty() {
        return Err(Error::InvalidTimings("パルスがありません".into()));
    }
    if timings.len() > MAX_CAPTURE_PULSES {
        return Err(Error::TooMuchData {
            actual: timings.len(),
            maximum: MAX_CAPTURE_PULSES,
        });
    }

    timings
        .iter()
        .enumerate()
        .map(|(index, timing)| {
            if timing.mark_us == 0 && timing.space_us == 0 {
                return Err(Error::InvalidTimings(format!(
                    "`pulses_us[{index}]`のMARKとSPACEを両方0にはできません"
                )));
            }
            Ok(Pulse::new(
                microseconds_to_count(timing.mark_us, frequency, index, "MARK")?,
                microseconds_to_count(timing.space_us, frequency, index, "SPACE")?,
            ))
        })
        .collect()
}

fn microseconds_to_count(
    duration_us: u32,
    frequency: u32,
    index: usize,
    name: &str,
) -> Result<u16> {
    if duration_us == 0 {
        return Ok(0);
    }
    let count = (u64::from(duration_us) * u64::from(frequency) + 500_000) / 1_000_000;
    if count == 0 {
        return Err(Error::InvalidTimings(format!(
            "`pulses_us[{index}]`の{name} {duration_us} usは{frequency} Hzの1カウント未満です"
        )));
    }
    u16::try_from(count).map_err(|_| {
        Error::InvalidTimings(format!(
            "`pulses_us[{index}]`の{name} {duration_us} usは{frequency} Hzで16-bitカウントを超えます"
        ))
    })
}

fn validate_raw_bytes(bytes: Vec<u8>) -> Result<Vec<u8>> {
    if bytes.is_empty() {
        return Err(Error::InvalidRawData("空です".into()));
    }
    if bytes.len() % 2 != 0 {
        return Err(Error::InvalidRawData(
            "バイト数は偶数である必要があります".into(),
        ));
    }
    if bytes.len() > MAX_RAW_BYTES {
        return Err(Error::TooMuchData {
            actual: bytes.len(),
            maximum: MAX_RAW_BYTES,
        });
    }
    Ok(bytes)
}

pub fn encode_code(format: IrFormat, code: &[u8]) -> Result<Vec<Pulse>> {
    if code.is_empty() {
        return Err(Error::InvalidCode("空です".into()));
    }
    if code.len() > MAX_CODE_BYTES {
        return Err(Error::TooMuchData {
            actual: code.len(),
            maximum: MAX_CODE_BYTES,
        });
    }

    let (leader, zero, one) = format.timings();
    let mut pulses = Vec::with_capacity(code.len() * 8 + 2);
    pulses.push(leader);
    for byte in code {
        for bit in 0..8 {
            pulses.push(if byte & (1 << bit) == 0 { zero } else { one });
        }
    }
    pulses.push(Pulse::new(0x0017, 0x0619));
    Ok(pulses)
}

pub fn raw_bytes_to_pulses(data: &[u8]) -> Result<Vec<Pulse>> {
    validate_raw_bytes(data.to_vec())?;
    let pulse_count = data.len().div_ceil(4);
    if pulse_count > MAX_CAPTURE_PULSES {
        return Err(Error::TooMuchData {
            actual: pulse_count,
            maximum: MAX_CAPTURE_PULSES,
        });
    }

    Ok((0..pulse_count)
        .map(|index| {
            let position = index * 4;
            let byte = |offset| data.get(position + offset).copied().unwrap_or(0);
            Pulse::new(
                u16::from_be_bytes([byte(0), byte(1)]),
                u16::from_be_bytes([byte(2), byte(3)]),
            )
        })
        .collect())
}

pub fn pulses_to_raw_bytes(pulses: &[Pulse]) -> Vec<u8> {
    pulses
        .iter()
        .flat_map(|pulse| {
            let on = pulse.on.to_be_bytes();
            let off = pulse.off.to_be_bytes();
            [on[0], on[1], off[0], off[1]]
        })
        .collect()
}

pub fn format_legacy_raw(data: &[u8]) -> String {
    data.iter()
        .map(|byte| format!("0x{byte:02x}"))
        .collect::<Vec<_>>()
        .join(",")
}

fn build_data_packets(pulses: &[Pulse]) -> Result<Vec<[u8; PACKET_SIZE]>> {
    if pulses.is_empty() {
        return Err(Error::InvalidRawData("パルスがありません".into()));
    }
    if pulses.len() > u16::MAX as usize {
        return Err(Error::TooMuchData {
            actual: pulses.len(),
            maximum: u16::MAX as usize,
        });
    }

    let mut packets = Vec::with_capacity(pulses.len().div_ceil(PULSES_PER_PACKET));
    for (chunk_index, chunk) in pulses.chunks(PULSES_PER_PACKET).enumerate() {
        let start = chunk_index * PULSES_PER_PACKET;
        let mut packet = [0_u8; PACKET_SIZE];
        packet[0] = 0x34;
        packet[1..3].copy_from_slice(&(pulses.len() as u16).to_be_bytes());
        packet[3..5].copy_from_slice(&(start as u16).to_be_bytes());
        packet[5] = chunk.len() as u8;
        for (index, pulse) in chunk.iter().enumerate() {
            let position = 6 + index * 4;
            packet[position..position + 2].copy_from_slice(&pulse.on.to_be_bytes());
            packet[position + 2..position + 4].copy_from_slice(&pulse.off.to_be_bytes());
        }
        packets.push(packet);
    }
    Ok(packets)
}

fn expect_status(response: &[u8], command: u8, require_status: bool) -> Result<()> {
    let minimum = if require_status { 2 } else { 1 };
    if response.len() < minimum {
        return Err(Error::ShortResponse {
            command,
            minimum,
            actual: response.len(),
        });
    }
    if response[0] != command || (require_status && response[1] != 0) {
        return Err(Error::UnexpectedResponse {
            command,
            response: response.to_vec(),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;

    #[derive(Default)]
    struct MockTransport {
        requests: Vec<Vec<u8>>,
        responses: VecDeque<Vec<u8>>,
    }

    impl Transport for MockTransport {
        fn exchange(&mut self, request: &[u8]) -> Result<Vec<u8>> {
            self.requests.push(request.to_vec());
            self.responses
                .pop_front()
                .ok_or_else(|| Error::Device("mock response queue is empty".into()))
        }
    }

    #[test]
    fn parses_friendly_hex_forms() {
        assert_eq!(
            parse_hex_code("A1B2_C3D4").unwrap(),
            [0xa1, 0xb2, 0xc3, 0xd4]
        );
        assert_eq!(
            parse_hex_code("0xA1:0xB2:0xC3:0xD4").unwrap(),
            [0xa1, 0xb2, 0xc3, 0xd4]
        );
        assert!(parse_hex_code("abc").is_err());
    }

    #[test]
    fn parses_legacy_and_json_raw_data() {
        assert_eq!(
            parse_raw_data("0x00, 0x28, # on\n 0, 21").unwrap(),
            [0, 40, 0, 21]
        );
        assert_eq!(parse_raw_data("[0,40,0,21]").unwrap(), [0, 40, 0, 21]);
        assert_eq!(
            parse_raw_data(r#"{"pulse_count":1,"data":[0,40,0,21]}"#).unwrap(),
            [0, 40, 0, 21]
        );
        assert!(parse_raw_data("0,1,2").is_err());
    }

    #[test]
    fn preserves_and_validates_json_frequency_metadata() {
        let signal = parse_raw_signal(
            r#"{"format":"bto-ir-raw","version":1,"frequency_hz":40000,"data":[0,40,0,21]}"#,
        )
        .unwrap();
        assert_eq!(signal.data, [0, 40, 0, 21]);
        assert_eq!(signal.frequency_hz, Some(40_000));

        assert!(parse_raw_signal(r#"{"frequency_hz":24000,"data":[0,40,0,21]}"#).is_err());
        assert!(parse_raw_signal(r#"{"frequency_hz":"40000","data":[0,40,0,21]}"#).is_err());
    }

    #[test]
    fn parses_versioned_microsecond_timings() {
        let signal = parse_timing_signal(
            r#"{
                "format":"bto-ir-timings",
                "version":1,
                "frequency_hz":40000,
                "pulses_us":[[1010,520],[315,710],[315,0]]
            }"#,
        )
        .unwrap();
        assert_eq!(signal.frequency_hz, Some(40_000));
        assert_eq!(
            signal.pulses_us,
            [
                TimingPulse::new(1010, 520),
                TimingPulse::new(315, 710),
                TimingPulse::new(315, 0),
            ]
        );

        assert!(
            parse_timing_signal(r#"{"format":"other","version":1,"pulses_us":[[1,1]]}"#).is_err()
        );
        assert!(
            parse_timing_signal(r#"{"format":"bto-ir-timings","version":2,"pulses_us":[[1,1]]}"#)
                .is_err()
        );
        assert!(
            parse_timing_signal(r#"{"format":"bto-ir-timings","version":1,"pulses_us":[[1]]}"#)
                .is_err()
        );
    }

    #[test]
    fn converts_microseconds_to_nearest_carrier_count() {
        let timings = [
            TimingPulse::new(1010, 520),
            TimingPulse::new(315, 710),
            TimingPulse::new(315, 10_000),
        ];
        assert_eq!(
            timings_to_pulses(&timings, 40_000).unwrap(),
            [Pulse::new(40, 21), Pulse::new(13, 28), Pulse::new(13, 400),]
        );
    }

    #[test]
    fn rejects_unrepresentable_microsecond_timings() {
        assert!(timings_to_pulses(&[TimingPulse::new(0, 0)], 38_000).is_err());
        assert!(timings_to_pulses(&[TimingPulse::new(1, 100)], 38_000).is_err());
        assert!(timings_to_pulses(&[TimingPulse::new(2_000_000, 100)], 50_000).is_err());
    }

    #[test]
    fn code_bits_are_encoded_lsb_first() {
        let pulses = encode_code(IrFormat::Nec, &[0x08]).unwrap();
        assert_eq!(pulses.len(), 10);
        assert_eq!(pulses[0], Pulse::new(0x015a, 0x00ad));
        assert_eq!(pulses[1], Pulse::new(0x0016, 0x0016));
        assert_eq!(pulses[4], Pulse::new(0x0016, 0x0041));
        assert_eq!(pulses[9], Pulse::new(0x0017, 0x0619));
    }

    #[test]
    fn raw_half_pair_is_zero_padded_like_the_c_tool() {
        assert_eq!(
            raw_bytes_to_pulses(&[0x00, 0x16]).unwrap(),
            [Pulse::new(0x0016, 0)]
        );
    }

    #[test]
    fn send_chunks_packets_at_fourteen_pulses() {
        let mut transport = MockTransport::default();
        transport.responses.push_back(vec![0x34, 0]);
        transport.responses.push_back(vec![0x34, 0]);
        transport.responses.push_back(vec![0x35, 0]);
        let mut controller = Controller::new(transport);
        let pulses = vec![Pulse::new(1, 2); 15];

        controller.send_pulses(&pulses, 38_000).unwrap();
        let transport = controller.into_inner();

        assert_eq!(transport.requests.len(), 3);
        assert_eq!(&transport.requests[0][1..6], &[0, 15, 0, 0, 14]);
        assert_eq!(&transport.requests[1][1..6], &[0, 15, 0, 14, 1]);
        assert_eq!(&transport.requests[2][0..5], &[0x35, 0x94, 0x70, 0, 15]);
    }

    #[test]
    fn reads_multi_packet_capture() {
        let mut first = vec![0_u8; 14];
        first[0..6].copy_from_slice(&[0x33, 0, 2, 0, 0, 2]);
        first[6..14].copy_from_slice(&[0, 1, 0, 2, 0, 3, 0, 4]);
        let end = vec![0x33, 0, 2, 0, 2, 0];
        let transport = MockTransport {
            requests: Vec::new(),
            responses: VecDeque::from([first, end]),
        };
        let mut controller = Controller::new(transport);

        assert_eq!(controller.capture_read().unwrap(), [0, 1, 0, 2, 0, 3, 0, 4]);
    }
}

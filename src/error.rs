use std::fmt;

/// Errors reported by the IR controller protocol and device transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    InvalidFrequency(u32),
    InvalidCode(String),
    InvalidRawData(String),
    InvalidTimings(String),
    TooMuchData {
        actual: usize,
        maximum: usize,
    },
    Device(String),
    ShortWrite {
        expected: usize,
        actual: usize,
    },
    ShortResponse {
        command: u8,
        minimum: usize,
        actual: usize,
    },
    UnexpectedResponse {
        command: u8,
        response: Vec<u8>,
    },
    InvalidCapture(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidFrequency(value) => write!(
                f,
                "周波数は 25000〜50000 Hz の範囲で指定してください（指定値: {value}）"
            ),
            Self::InvalidCode(message) => write!(f, "コードが不正です: {message}"),
            Self::InvalidRawData(message) => write!(f, "生データが不正です: {message}"),
            Self::InvalidTimings(message) => {
                write!(f, "タイミングデータが不正です: {message}")
            }
            Self::TooMuchData { actual, maximum } => {
                write!(f, "データが長すぎます（{actual}、最大 {maximum}）")
            }
            Self::Device(message) => write!(f, "デバイスエラー: {message}"),
            Self::ShortWrite { expected, actual } => write!(
                f,
                "hidrawへの書き込みが途中で終了しました（{actual}/{expected} バイト）"
            ),
            Self::ShortResponse {
                command,
                minimum,
                actual,
            } => write!(
                f,
                "コマンド 0x{command:02x} の応答が短すぎます（{actual} バイト、最低 {minimum} バイト）"
            ),
            Self::UnexpectedResponse { command, response } => write!(
                f,
                "コマンド 0x{command:02x} に予期しない応答が返りました: {response:02x?}"
            ),
            Self::InvalidCapture(message) => {
                write!(f, "受信データの応答が不正です: {message}")
            }
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;

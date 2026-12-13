//! Rust API for the Bit Trade One USB IR Remote Controller Advance on Linux.
//!
//! [`Device`] is the convenient entry point for applications using a real USB
//! device. [`Controller`] and [`Transport`] expose the lower-level protocol for
//! custom transports and hardware-independent tests.
//!
//! # Preview a synthetic waveform without opening a device
//!
//! ```
//! use bto_ir::{Pulse, TimingPulse, timings_to_pulses};
//!
//! # fn main() -> bto_ir::Result<()> {
//! let timings = [TimingPulse::new(1_010, 520), TimingPulse::new(315, 710)];
//! let counts = timings_to_pulses(&timings, 40_000)?;
//! assert_eq!(counts, [Pulse::new(40, 21), Pulse::new(13, 28)]);
//! # Ok(())
//! # }
//! ```

mod device;
pub mod error;
pub mod hidraw;
pub mod protocol;

pub use device::Device;
pub use error::{Error, Result};
pub use hidraw::{DeviceInfo, HidrawTransport, list_devices};
pub use protocol::{
    Controller, DEFAULT_FREQUENCY, IrFormat, Pulse, RawSignal, TimingPulse, TimingSignal,
    Transport, format_legacy_raw, parse_hex_code, parse_raw_data, parse_raw_signal,
    parse_timing_signal, pulses_to_raw_bytes, raw_bytes_to_pulses, timings_to_pulses,
    validate_frequency,
};

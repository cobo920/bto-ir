//! Inspect outgoing reports without opening a USB device or emitting infrared.
use bto_ir::{Controller, Result, TimingPulse, Transport};

struct Preview;

impl Transport for Preview {
    fn exchange(&mut self, request: &[u8]) -> Result<Vec<u8>> {
        println!("{request:02x?}");
        // Simulate the controller's acknowledgement for a send operation.
        Ok(vec![request[0], 0])
    }
}

fn main() -> Result<()> {
    let timings = [TimingPulse::new(1_010, 520), TimingPulse::new(315, 710)];
    Controller::new(Preview).send_timings(&timings, 40_000)
}

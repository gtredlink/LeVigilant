//! Native USB-MIDI & Virtual ALSA MIDI input bridge (M-VAVE FM-1 ready).
//!
//! - Auto-detects M-VAVE FM-1 / USB MIDI keyboards & controllers.
//! - Falls back to a Linux virtual ALSA input port (`LeVigilant MIDI In`) so software keyboards
//!   or an FM-1 emulator can connect directly without physical hardware.

use std::sync::mpsc;

use midir::{Ignore, MidiInput, MidiInputConnection};

#[derive(Copy, Clone, Debug, PartialEq)]
pub enum MidiEvent {
    NoteOn { note: u8, velocity: u8 },
    NoteOff { note: u8 },
    ControlChange { cc: u8, value: f32 },
}

/// Parses a raw 3-byte MIDI 1.0 channel message into a `MidiEvent`.
pub fn parse_midi_message(msg: &[u8]) -> Option<MidiEvent> {
    if msg.len() < 2 {
        return None;
    }
    let status = msg[0] & 0xF0;
    let d1 = msg[1] & 0x7F;
    let d2 = msg.get(2).copied().unwrap_or(0) & 0x7F;

    match status {
        0x90 if d2 > 0 => Some(MidiEvent::NoteOn {
            note: d1,
            velocity: d2,
        }),
        0x90 | 0x80 => Some(MidiEvent::NoteOff { note: d1 }),
        0xB0 => Some(MidiEvent::ControlChange {
            cc: d1,
            value: (d2 as f32) / 127.0,
        }),
        _ => None,
    }
}

pub struct MidiConnectionHandle {
    _conn: MidiInputConnection<()>,
    pub port_name: String,
}

/// Lists all currently visible hardware/software MIDI input ports.
pub fn list_midi_inputs() -> Vec<String> {
    let Ok(midi_in) = MidiInput::new("LeVigilant-Scan") else {
        return Vec::new();
    };
    midi_in
        .ports()
        .iter()
        .filter_map(|p| midi_in.port_name(p).ok())
        .collect()
}

/// Connects to a specific MIDI input port by index.
pub fn connect_midi_port(
    port_idx: usize,
    tx: mpsc::Sender<MidiEvent>,
) -> Result<MidiConnectionHandle, String> {
    let mut midi_in = MidiInput::new("LeVigilant-In").map_err(|e| e.to_string())?;
    midi_in.ignore(Ignore::None);
    let ports = midi_in.ports();
    let port = ports
        .get(port_idx)
        .ok_or_else(|| format!("MIDI port #{port_idx} not found"))?;
    let port_name = midi_in
        .port_name(port)
        .unwrap_or_else(|_| format!("MIDI #{port_idx}"));

    let conn = midi_in
        .connect(
            port,
            "levigilant-midi-in",
            move |_stamp, msg, _| {
                if let Some(ev) = parse_midi_message(msg) {
                    let _ = tx.send(ev);
                }
            },
            (),
        )
        .map_err(|e| e.to_string())?;

    Ok(MidiConnectionHandle {
        _conn: conn,
        port_name,
    })
}

/// Auto-connects to an M-VAVE FM-1 (or any USB MIDI controller), or opens a Linux virtual
/// ALSA MIDI port (`LeVigilant MIDI In`) for testing with emulators / software keyboards.
pub fn auto_connect_midi(tx: mpsc::Sender<MidiEvent>) -> (Option<MidiConnectionHandle>, String) {
    let ports = list_midi_inputs();
    // 1. Prioritize M-VAVE FM-1 / SINCO hardware
    if let Some((idx, _)) = ports.iter().enumerate().find(|(_, name)| {
        let up = name.to_uppercase();
        up.contains("FM-1") || up.contains("FM1") || up.contains("M-VAVE") || up.contains("SINCO")
    }) && let Ok(handle) = connect_midi_port(idx, tx.clone())
    {
        let label = format!("FM-1: {}", handle.port_name);
        return (Some(handle), label);
    }

    // 2. Otherwise open a Linux virtual ALSA MIDI input port ("LeVigilant MIDI In")
    #[cfg(unix)]
    {
        use midir::os::unix::VirtualInput;
        if let Ok(mut midi_in) = MidiInput::new("LeVigilant") {
            midi_in.ignore(Ignore::None);
            if let Ok(conn) = midi_in.create_virtual(
                "LeVigilant MIDI In",
                move |_stamp, msg, _| {
                    if let Some(ev) = parse_midi_message(msg) {
                        let _ = tx.send(ev);
                    }
                },
                (),
            ) {
                return (
                    Some(MidiConnectionHandle {
                        _conn: conn,
                        port_name: "Virtual: LeVigilant MIDI In".to_string(),
                    }),
                    "Virtual MIDI In".to_string(),
                );
            }
        }
    }

    (None, "No MIDI".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_note_on_off_and_cc() {
        assert_eq!(
            parse_midi_message(&[0x90, 60, 100]),
            Some(MidiEvent::NoteOn {
                note: 60,
                velocity: 100
            })
        );
        assert_eq!(
            parse_midi_message(&[0x90, 60, 0]),
            Some(MidiEvent::NoteOff { note: 60 })
        );
        assert_eq!(
            parse_midi_message(&[0x80, 60, 64]),
            Some(MidiEvent::NoteOff { note: 60 })
        );
        match parse_midi_message(&[0xB0, 74, 127]) {
            Some(MidiEvent::ControlChange { cc: 74, value }) => assert!((value - 1.0).abs() < 1e-4),
            other => panic!("unexpected: {other:?}"),
        }
    }
}

//! Pure-std Standard MIDI File (Format 1, 480 PPQ) multi-track exporter.
//! Exports tempo/meter meta track, Lead/Bass, Chords, and GM Drums (including WAV slots S1..S4).

use std::fs;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

const PPQ: u16 = 480;
const STEP_TICKS: u32 = 120; // 16th-note at 480 PPQ

pub struct MidiExportSpec<'a> {
    pub preset_name: &'a str,
    pub bpm: f32,
    pub meter_7_8: bool,
    pub style_mode: usize,
    pub key_transpose: i8,
    pub pattern_bars: usize,
    pub kick_bars: &'a [u16; 4],
    pub snare_bars: &'a [u16; 4],
    pub hat_bars: &'a [u16; 4],
    pub sample_bars: &'a [[u16; 4]; 4],
    pub melody_bars: &'a [[u8; 16]; 4],
    pub scale_notes: [u8; 7],
}

fn push_vlq(buf: &mut Vec<u8>, mut val: u32) {
    let mut tmp = [0u8; 5];
    let mut n = 0usize;
    tmp[n] = (val & 0x7F) as u8;
    n += 1;
    val >>= 7;
    while val > 0 {
        tmp[n] = ((val & 0x7F) as u8) | 0x80;
        n += 1;
        val >>= 7;
    }
    for i in (0..n).rev() {
        buf.push(tmp[i]);
    }
}

fn wrap_track(events: Vec<u8>) -> Vec<u8> {
    let mut trk = Vec::with_capacity(events.len() + 12);
    trk.extend_from_slice(b"MTrk");
    let mut body = events;
    // End of Track meta event
    body.extend_from_slice(&[0x00, 0xFF, 0x2F, 0x00]);
    trk.extend_from_slice(&(body.len() as u32).to_be_bytes());
    trk.extend_from_slice(&body);
    trk
}

fn push_track_name(buf: &mut Vec<u8>, name: &str) {
    let bytes = name.as_bytes();
    push_vlq(buf, 0);
    buf.push(0xFF);
    buf.push(0x03);
    push_vlq(buf, bytes.len() as u32);
    buf.extend_from_slice(bytes);
}

#[derive(Copy, Clone)]
struct MidiEvent {
    tick: u32,
    status: u8,
    data1: u8,
    data2: u8,
}

fn encode_events(mut events: Vec<MidiEvent>, name: &str) -> Vec<u8> {
    events.sort_by_key(|e| (e.tick, if (e.status & 0xF0) == 0x80 { 0u8 } else { 1u8 }));
    let mut buf = Vec::with_capacity(events.len() * 4 + 32);
    push_track_name(&mut buf, name);
    let mut cur = 0u32;
    for ev in events {
        let delta = ev.tick.saturating_sub(cur);
        cur = ev.tick;
        push_vlq(&mut buf, delta);
        buf.push(ev.status);
        buf.push(ev.data1 & 0x7F);
        buf.push(ev.data2 & 0x7F);
    }
    wrap_track(buf)
}

fn style_chord_roots_and_triads(style_mode: usize, transpose: i8) -> [[u8; 4]; 4] {
    // 4-bar chord voicings (MIDI notes, matched to chord-pad harmonies)
    let raw: [[u8; 4]; 4] = match style_mode {
        1 => [
            [48, 55, 60, 63], // Cm
            [48, 51, 55, 58], // Cm7
            [49, 53, 56, 60], // Dbmaj7
            [48, 55, 58, 63], // Cm7
        ],
        2 => [
            [52, 59, 64, 71], // E5
            [48, 55, 60, 67], // C5
            [55, 62, 67, 59], // G
            [50, 57, 62, 69], // D5
        ],
        3 => [
            [48, 51, 55, 58], // Cm7
            [46, 50, 53, 58], // Bb
            [44, 48, 51, 56], // Ab
            [43, 46, 50, 55], // Gm
        ],
        4 => [
            [53, 57, 60, 64], // Fmaj7
            [55, 59, 62, 67], // G
            [57, 60, 64, 67], // Am7
            [53, 55, 57, 60], // Fadd9
        ],
        5 => [
            [50, 53, 57, 64], // Dm9
            [55, 58, 62, 65], // Gm7
            [46, 50, 53, 57], // Bbmaj7
            [45, 48, 52, 55], // Am7
        ],
        6 => [
            [48, 55, 60, 67], // C5
            [49, 56, 61, 68], // Db5
            [46, 53, 58, 65], // Bb5
            [44, 51, 56, 63], // Ab5
        ],
        7 => [
            [50, 57, 62, 65], // Dm5 (Medieval D Dorian)
            [48, 55, 60, 64], // C5
            [55, 59, 62, 67], // G (D Dorian IV major)
            [50, 57, 62, 69], // Dm5 open
        ],
        _ => [
            [48, 51, 55, 62], // Cm9
            [53, 56, 60, 67], // Fm9
            [56, 60, 63, 67], // Abmaj7
            [55, 58, 62, 65], // Gm7
        ],
    };
    let mut out = raw;
    for bar in &mut out {
        for n in bar.iter_mut() {
            *n = (*n as i16 + transpose as i16).clamp(24, 96) as u8;
        }
    }
    out
}

/// Encodes a 4-track Standard MIDI File (Format 1, 480 PPQ).
pub fn encode_smf(spec: &MidiExportSpec<'_>) -> Vec<u8> {
    let bars = spec.pattern_bars.clamp(1, 4);
    let steps_per_bar = if spec.meter_7_8 { 14usize } else { 16usize };
    let bar_ticks = (steps_per_bar as u32) * STEP_TICKS;
    let bpm = spec.bpm.clamp(30.0, 280.0);
    let us_per_qn = (60_000_000.0 / bpm).round() as u32;

    // Track 0: Tempo & Time Signature meta track
    let mut meta = Vec::new();
    push_track_name(&mut meta, spec.preset_name);
    push_vlq(&mut meta, 0);
    meta.extend_from_slice(&[0xFF, 0x51, 0x03]);
    meta.extend_from_slice(&us_per_qn.to_be_bytes()[1..4]);
    push_vlq(&mut meta, 0);
    let (num, den_pow) = if spec.meter_7_8 {
        (7u8, 3u8)
    } else {
        (4u8, 2u8)
    };
    meta.extend_from_slice(&[0xFF, 0x58, 0x04, num, den_pow, 24, 8]);
    let trk0 = wrap_track(meta);

    // Track 1: Lead / Bass (MIDI Ch 1)
    let mut lead_events = Vec::new();
    let has_melody = (0..bars).any(|b| spec.melody_bars[b][..steps_per_bar].iter().any(|&n| n > 0));
    for b in 0..bars {
        for s in 0..steps_per_bar {
            let note = if has_melody {
                spec.melody_bars[b][s]
            } else if s == 0 {
                spec.scale_notes[0]
            } else if s == 6 || s == 10 {
                spec.scale_notes[4 % spec.scale_notes.len()]
            } else if s == 12 && steps_per_bar > 12 {
                spec.scale_notes[2 % spec.scale_notes.len()]
            } else {
                0
            };
            if note > 0 {
                let start = (b as u32) * bar_ticks + (s as u32) * STEP_TICKS;
                let dur = if has_melody {
                    STEP_TICKS - 15
                } else {
                    STEP_TICKS * 2 - 20
                };
                let n = note.clamp(24, 108);
                lead_events.push(MidiEvent {
                    tick: start,
                    status: 0x90,
                    data1: n,
                    data2: 100,
                });
                lead_events.push(MidiEvent {
                    tick: start + dur,
                    status: 0x80,
                    data1: n,
                    data2: 0,
                });
            }
        }
    }
    let trk1 = encode_events(lead_events, "Lead / Bass");

    // Track 2: Chords (MIDI Ch 2)
    let chords = style_chord_roots_and_triads(spec.style_mode, spec.key_transpose);
    let mut chord_events = Vec::new();
    for b in 0..bars {
        let start = (b as u32) * bar_ticks;
        let end = start + bar_ticks.saturating_sub(24);
        for &n in &chords[b % 4] {
            chord_events.push(MidiEvent {
                tick: start,
                status: 0x91,
                data1: n,
                data2: 84,
            });
            chord_events.push(MidiEvent {
                tick: end,
                status: 0x81,
                data1: n,
                data2: 0,
            });
        }
    }
    let trk2 = encode_events(chord_events, "Chords");

    // Track 3: GM Drums (MIDI Ch 10 = status 0x99 / 0x89)
    let mut drum_events = Vec::new();
    let sample_notes = [35u8, 39, 46, 49]; // Acoustic Kick, Clap, Open Hat, Crash
    for b in 0..bars {
        for s in 0..steps_per_bar {
            let bit = 1u16 << s;
            let start = (b as u32) * bar_ticks + (s as u32) * STEP_TICKS;
            let dur = 60u32;
            let hits = [
                (spec.kick_bars[b] & bit != 0, 36u8, 118u8),
                (spec.snare_bars[b] & bit != 0, 38u8, 108u8),
                (spec.hat_bars[b] & bit != 0, 42u8, 86u8),
            ];
            for (on, note, vel) in hits {
                if on {
                    drum_events.push(MidiEvent {
                        tick: start,
                        status: 0x99,
                        data1: note,
                        data2: vel,
                    });
                    drum_events.push(MidiEvent {
                        tick: start + dur,
                        status: 0x89,
                        data1: note,
                        data2: 0,
                    });
                }
            }
            for (slot, &note) in sample_notes.iter().enumerate() {
                if spec.sample_bars[slot][b] & bit != 0 {
                    drum_events.push(MidiEvent {
                        tick: start,
                        status: 0x99,
                        data1: note,
                        data2: 100,
                    });
                    drum_events.push(MidiEvent {
                        tick: start + dur,
                        status: 0x89,
                        data1: note,
                        data2: 0,
                    });
                }
            }
        }
    }
    let trk3 = encode_events(drum_events, "Drums + Sampler");

    // SMF Format 1 header: MThd + len(6) + format(1) + ntrks(4) + division(PPQ)
    let mut smf = Vec::with_capacity(14 + trk0.len() + trk1.len() + trk2.len() + trk3.len());
    smf.extend_from_slice(b"MThd");
    smf.extend_from_slice(&6u32.to_be_bytes());
    smf.extend_from_slice(&1u16.to_be_bytes());
    smf.extend_from_slice(&4u16.to_be_bytes());
    smf.extend_from_slice(&PPQ.to_be_bytes());
    smf.extend_from_slice(&trk0);
    smf.extend_from_slice(&trk1);
    smf.extend_from_slice(&trk2);
    smf.extend_from_slice(&trk3);
    smf
}

/// Writes the active multi-bar arrangement to `recordings/levigilant_<name>_<bpm>bpm_<epoch>.mid`.
pub fn export_midi_file(spec: &MidiExportSpec<'_>) -> Result<PathBuf, String> {
    let dir = PathBuf::from("recordings");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let safe_name: String = spec
        .preset_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let epoch = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let path = dir.join(format!(
        "levigilant_{}_{:.0}bpm_{epoch}.mid",
        safe_name.trim_matches('_'),
        spec.bpm
    ));
    let bytes = encode_smf(spec);
    fs::write(&path, bytes).map_err(|e| e.to_string())?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_smf_format1_with_4_tracks() {
        let kick = [0x1111u16; 4];
        let snare = [0x1010u16; 4];
        let hat = [0x4444u16; 4];
        let samples = [[0u16; 4]; 4];
        let mel = [[0u8; 16]; 4];
        let spec = MidiExportSpec {
            preset_name: "Berlin Warehouse",
            bpm: 134.0,
            meter_7_8: false,
            style_mode: 1,
            key_transpose: 0,
            pattern_bars: 2,
            kick_bars: &kick,
            snare_bars: &snare,
            hat_bars: &hat,
            sample_bars: &samples,
            melody_bars: &mel,
            scale_notes: [48, 49, 51, 53, 55, 56, 58],
        };
        let bytes = encode_smf(&spec);
        assert_eq!(&bytes[0..4], b"MThd");
        assert_eq!(u16::from_be_bytes([bytes[8], bytes[9]]), 1); // Format 1
        assert_eq!(u16::from_be_bytes([bytes[10], bytes[11]]), 4); // 4 tracks
        let trk_count = bytes.windows(4).filter(|w| *w == b"MTrk").count();
        assert_eq!(trk_count, 4);
        assert!(bytes.len() > 100);
    }
}

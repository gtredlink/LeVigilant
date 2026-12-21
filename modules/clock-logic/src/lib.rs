#![no_std]
#![allow(static_mut_refs)]

//! Module WASM `clock-logic` (ABI v2) :
//! - Séquenceur 16 pas (4/4) ou 14 pas (7/8) éditable pour KICK / SNARE / HATS (params 8, 9, 10, 12).
//! - 8 Styles harmoniques & rythmiques (param 11).
//! - Générateur de riffs musicaux déterministe (param 3 = SEED).
//! - Jeu en direct clavier PC / MIDI / FM-1 (param 13 = LIVE MIDI) + Enregistrement mélodique quantifié sur 16 pas (param 14).

use levigilant_abi::{ABI_VERSION, DEFAULT_BLOCK_SIZE, IO_BUFFER_FLOATS};

#[cfg(target_arch = "wasm32")]
#[panic_handler]
fn panic(_: &core::panic::PanicInfo) -> ! {
    loop {}
}

struct ClockState {
    sample_rate: f32,
    groove: f32,
    swing: f32,
    octave: f32,
    seed: f32,
    energy: f32,
    density: f32,
    kick_mask: u16,
    snare_mask: u16,
    hat_mask: u16,
    style: usize,
    loop_len: usize,
    transpose_mul: f32,
    /// Note jouée en direct (0 = aucune, sinon MIDI 24..=96)
    live_midi: u8,
    /// Mélodie utilisateur quantifiée sur 16 pas (0 = pas vide, sinon MIDI 24..=96)
    user_melody: [u8; 16],
    has_user_melody: bool,
    /// Arpégiateur multi-algorithmes : 0=OFF, 1=UP, 2=DOWN, 3=UP-DOWN, 4=CONVERGE, 5=DIVERGE, 6=OCTAVE, 7=EUCLIDEAN, 8=RANDOM WALK
    arp_mode: usize,
    /// Diviseur d'horloge mélodique/arp indépendant des drums : 0=1/4x (noire), 1=1/2x (croche), 2=1x (double-croche), 3=2x
    melody_div: usize,
}

static mut STATE: ClockState = ClockState {
    sample_rate: 48_000.0,
    groove: 0.65,
    swing: 0.15,
    octave: 0.50,
    seed: 0.50,
    energy: 0.78,
    density: 0.72,
    kick_mask: (1 << 0) | (1 << 10),
    snare_mask: (1 << 4) | (1 << 12),
    hat_mask: 0xFFFF,
    style: 0,
    loop_len: 16,
    transpose_mul: 1.0,
    live_midi: 0,
    user_melody: [0; 16],
    has_user_melody: false,
    arp_mode: 0,
    melody_div: 2,
};

static mut INPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];
static mut OUTPUT_BUF: [f32; IO_BUFFER_FLOATS] = [0.0; IO_BUFFER_FLOATS];

#[inline(always)]
fn midi_to_hz(midi: u8) -> f32 {
    let diff = (midi as i32) - 69;
    let oct = diff.div_euclid(12);
    let semi = diff.rem_euclid(12) as usize;
    const SEMI_RATIOS: [f32; 12] = [
        1.0,
        1.059_463_1,
        1.122_462,
        1.189_207_1,
        1.259_921,
        1.334_839_8,
        1.414_213_5,
        1.498_307_1,
        1.587_401,
        1.681_792_8,
        1.781_797_4,
        1.887_748_6,
    ];
    let mut f = 440.0 * SEMI_RATIOS[semi];
    if oct > 0 {
        for _ in 0..oct {
            f *= 2.0;
        }
    } else if oct < 0 {
        for _ in 0..(-oct) {
            f *= 0.5;
        }
    }
    f
}

const SEMI_MUL: [f32; 12] = [
    1.0,
    1.059_463_1,
    1.122_462,
    1.189_207_1,
    1.259_921,
    1.334_839_8,
    1.414_213_5,
    1.498_307_1,
    1.587_401,
    1.681_792_8,
    1.781_797_4,
    1.887_748_6,
];

const STYLE_NOTES: [[[f32; 4]; 4]; 8] = [
    // 0: DnB Liquid (Cm9 -> Fm9 -> Abmaj7 -> Gm7, zone basse musicale 44..78 Hz)
    [
        [65.41, 77.78, 49.00, 58.27],
        [43.65, 51.91, 65.41, 77.78],
        [51.91, 58.27, 65.41, 77.78],
        [49.00, 58.27, 65.41, 43.65],
    ],
    // 1: Dark Techno (C Phrygien aligné Cm -> Cm7 -> Dbmaj7 -> Cm7)
    [
        [65.41, 69.30, 65.41, 98.00],
        [65.41, 77.78, 98.00, 58.27],
        [69.30, 87.31, 103.83, 65.41],
        [65.41, 98.00, 58.27, 77.78],
    ],
    // 2: Rock / Post-Punk (Em -> C -> G -> D)
    [
        [82.41, 82.41, 98.00, 123.47],
        [65.41, 65.41, 98.00, 130.81],
        [98.00, 98.00, 123.47, 146.83],
        [73.42, 73.42, 110.00, 146.83],
    ],
    // 3: Dub / Bass (Cm -> Bb -> Ab -> G)
    [
        [65.41, 77.78, 98.00, 65.41],
        [58.27, 73.42, 87.31, 58.27],
        [51.91, 65.41, 77.78, 51.91],
        [49.00, 58.27, 73.42, 65.41],
    ],
    // 4: Dystopic Sci-Fi (F Lydien)
    [
        [43.65, 65.41, 87.31, 98.00],
        [49.00, 73.42, 98.00, 110.00],
        [55.00, 82.41, 110.00, 123.47],
        [43.65, 65.41, 82.41, 65.41],
    ],
    // 5: House / Acid (Dm9 -> Gm7 -> Bbmaj7 -> A7)
    [
        [73.42, 87.31, 110.00, 130.81],
        [98.00, 116.54, 146.83, 130.81],
        [58.27, 87.31, 116.54, 110.00],
        [55.00, 82.41, 110.00, 98.00],
    ],
    // 6: Metal Drop-C
    [
        [65.41, 65.41, 69.30, 65.41],
        [65.41, 77.78, 69.30, 65.41],
        [58.27, 58.27, 65.41, 69.30],
        [61.74, 65.41, 51.91, 65.41],
    ],
    // 7: Medieval D Dorian (registre luth / harpe / cornemuse D3..D4, quintes ouvertes)
    [
        [146.83, 174.61, 220.00, 261.63],
        [130.81, 164.81, 196.00, 246.94],
        [196.00, 220.00, 261.63, 293.66],
        [146.83, 196.00, 220.00, 174.61],
    ],
];

const MELODY_GRID: [[u8; 16]; 8] = [
    [1, 0, 0, 1, 0, 0, 2, 0, 1, 0, 3, 0, 0, 2, 0, 4],
    [1, 0, 1, 2, 0, 1, 0, 3, 1, 0, 2, 0, 1, 4, 0, 2],
    [1, 0, 1, 0, 2, 0, 3, 1, 1, 0, 1, 0, 4, 0, 3, 2],
    [1, 0, 0, 2, 0, 0, 1, 0, 0, 0, 3, 0, 0, 4, 0, 0],
    [1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
    [1, 0, 0, 2, 0, 0, 3, 0, 1, 0, 4, 0, 0, 2, 0, 0],
    [1, 1, 1, 0, 2, 0, 1, 1, 0, 3, 1, 1, 0, 4, 2, 0],
    [1, 0, 0, 0, 2, 0, 0, 0, 3, 0, 0, 0, 4, 0, 2, 0],
];

#[unsafe(no_mangle)]
pub extern "C" fn lv_abi_version() -> u32 {
    ABI_VERSION
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_init(sample_rate: f32, _block_size: u32) {
    unsafe {
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        st.sample_rate = if sample_rate > 1000.0 {
            sample_rate
        } else {
            48_000.0
        };
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_set_param(index: u32, value: f32) {
    let v = value.clamp(0.0, 1.0);
    unsafe {
        let st = &mut *core::ptr::addr_of_mut!(STATE);
        match index {
            0 => st.groove = v,
            1 => st.swing = v,
            2 => st.octave = v,
            3 => st.seed = v,
            4 => st.energy = v,
            5 => st.density = v,
            8 => st.kick_mask = (v * 65535.0 + 0.5) as u16,
            9 => st.snare_mask = (v * 65535.0 + 0.5) as u16,
            10 => st.hat_mask = (v * 65535.0 + 0.5) as u16,
            11 => st.style = ((v * 7.0 + 0.5) as usize).min(7),
            12 => {
                // Backwards-compatible encoding:
                // v < 0.5  => 4/4 (16 steps), semi = round(v * 24) % 12  (0.0 => 4/4, semi=0)
                // v >= 0.5 => 7/8 (14 steps), semi = round((1.0 - v) * 24) % 12 (1.0 => 7/8, semi=0)
                let semi = if v < 0.5 {
                    st.loop_len = 16;
                    ((v * 24.0 + 0.5) as usize) % 12
                } else {
                    st.loop_len = 14;
                    (((1.0 - v) * 24.0 + 0.5) as usize) % 12
                };
                let m = SEMI_MUL[semi];
                st.transpose_mul = if semi >= 7 { m * 0.5 } else { m };
            }
            13 => {
                if v < 0.005 {
                    st.live_midi = 0;
                } else {
                    st.live_midi = (24.0 + v * 72.0 + 0.5) as u8;
                }
            }
            14 => {
                if v >= 0.999 {
                    st.user_melody = [0; 16];
                    st.has_user_melody = false;
                } else if v > 0.0005 {
                    let packed = (v * 2048.0 + 0.5) as usize;
                    let step = (packed / 128).min(15);
                    let midi = (packed % 128) as u8;
                    st.user_melody[step] = midi;
                    st.has_user_melody = st.user_melody.iter().any(|&m| m >= 24);
                }
            }
            15 => st.arp_mode = ((v * 8.0 + 0.5) as usize).min(8),
            16 => st.melody_div = ((v * 3.0 + 0.5) as usize).min(3),
            _ => {}
        }
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_input_ptr() -> *mut f32 {
    core::ptr::addr_of_mut!(INPUT_BUF) as *mut f32
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_output_ptr() -> *const f32 {
    core::ptr::addr_of!(OUTPUT_BUF) as *const f32
}

#[unsafe(no_mangle)]
pub extern "C" fn lv_process(block_size: u32, sample_pos: u64, bpm: f32) {
    let n = (block_size as usize).min(DEFAULT_BLOCK_SIZE);
    unsafe {
        let st = &*core::ptr::addr_of!(STATE);
        let sr = st.sample_rate as f64;
        let safe_bpm = bpm.clamp(40.0, 240.0) as f64;
        let samples_per_step = (sr * 60.0 / safe_bpm) / 4.0;
        let oct_mul = if st.octave > 0.65 {
            2.0f32
        } else if st.octave < 0.2 {
            0.5f32
        } else {
            1.0f32
        };
        let seed_int = ((st.seed * 997.0) as u32).wrapping_mul(2_654_435_761);
        let use_seed_riff = (st.seed - 0.50).abs() > 0.015;
        let style = st.style;

        for i in 0..n {
            let pos = (sample_pos + i as u64) as f64;
            let raw_step_f = pos / samples_per_step;
            // Vrai Swing mathématique (MPC / UKG / 909) : décale les 16e impaires de 0% à +34%
            let pair_idx = (raw_step_f * 0.5) as u64;
            let pair_frac = (raw_step_f * 0.5) - (pair_idx as f64);
            let split = 0.5 + (st.swing as f64) * 0.17; // 0.50 (droit) .. 0.67 (triolet)
            let (sub_step, phase_in_step) = if pair_frac < split {
                (0u64, (pair_frac / split) as f32)
            } else {
                (1u64, ((pair_frac - split) / (1.0 - split)) as f32)
            };
            let total_steps = pair_idx * 2 + sub_step;
            let loop_len = st.loop_len.clamp(8, 16) as u64;
            let s16 = (total_steps % loop_len) as usize;
            let bar = ((total_steps / loop_len) % 4) as usize;

            // Independent melodic / arp clock divider (drums & chord bars stay locked to s16 / bar)
            let mel_rate = match st.melody_div {
                0 => 0.25f64, // 1/4x (quarter-note cinematic / ambient / strings)
                1 => 0.50f64, // 1/2x (8th-note half-time dubstep / neuro / trap / medieval / lo-fi)
                3 => 2.00f64, // 2x   (32nd-note IDM / fast arp)
                _ => 1.00f64, // 1x   (standard 16th-note groove)
            };
            let (mel_total_steps, mel_phase) = if st.melody_div == 2 {
                (total_steps, phase_in_step)
            } else {
                let mf = raw_step_f * mel_rate;
                let mi = mf as u64;
                (mi, (mf - mi as f64) as f32)
            };
            let mel_s16 = (mel_total_steps % loop_len) as usize;

            let step_hash = seed_int
                ^ ((mel_s16 as u32).wrapping_mul(0x9E37_79B9))
                ^ ((bar as u32).wrapping_mul(0x85EB_CA6B));
            let h = step_hash ^ (step_hash >> 16);

            let dens_sq = st.density * st.density;
            let grid_val = if use_seed_riff {
                let dt = match style {
                    0 => {
                        if mel_s16 == 0 {
                            255
                        } else if mel_s16 == 6 || mel_s16 == 10 {
                            (dens_sq * 125.0) as u32
                        } else if mel_s16 == 12 {
                            (dens_sq * 85.0) as u32
                        } else {
                            0
                        }
                    }
                    4 => {
                        if mel_s16 == 0 {
                            255
                        } else if mel_s16 == 8 && st.density >= 0.45 {
                            (dens_sq * 120.0) as u32
                        } else {
                            0
                        }
                    }
                    7 => {
                        if mel_s16 == 0 {
                            255
                        } else if mel_s16 == 8 {
                            210
                        } else if mel_s16 == 4 || mel_s16 == 12 {
                            (dens_sq * 115.0) as u32
                        } else if mel_s16 == 6 || mel_s16 == 14 {
                            (dens_sq * 45.0) as u32
                        } else {
                            0
                        }
                    }
                    3 => {
                        if mel_s16 == 0 {
                            255
                        } else if (mel_s16 & 3) == 0 {
                            120
                        } else {
                            (dens_sq * 72.0) as u32
                        }
                    }
                    _ => {
                        if mel_s16 == 0 {
                            255
                        } else if (mel_s16 & 3) == 0 {
                            175
                        } else {
                            (dens_sq * 155.0) as u32
                        }
                    }
                };
                if (h & 0xFF) < dt {
                    ((h >> 8) as u8 & 3) + 1
                } else {
                    0
                }
            } else {
                MELODY_GRID[style][mel_s16]
            };

            let mut note_slot = 0usize;
            let mut is_trig = false;
            let mut oct_jump = 1.0f32;
            for k in (0..=mel_s16).rev() {
                let kh = seed_int
                    ^ ((k as u32).wrapping_mul(0x9E37_79B9))
                    ^ ((bar as u32).wrapping_mul(0x85EB_CA6B));
                let kh = kh ^ (kh >> 16);
                let gv = if use_seed_riff {
                    let dt = match style {
                        0 => {
                            if k == 0 {
                                255
                            } else if k == 6 || k == 10 {
                                (dens_sq * 125.0) as u32
                            } else if k == 12 {
                                (dens_sq * 85.0) as u32
                            } else {
                                0
                            }
                        }
                        4 => {
                            if k == 0 {
                                255
                            } else if k == 8 && st.density >= 0.45 {
                                (dens_sq * 120.0) as u32
                            } else {
                                0
                            }
                        }
                        7 => {
                            if k == 0 {
                                255
                            } else if k == 8 {
                                210
                            } else if k == 4 || k == 12 {
                                (dens_sq * 115.0) as u32
                            } else if k == 6 || k == 14 {
                                (dens_sq * 45.0) as u32
                            } else {
                                0
                            }
                        }
                        3 => {
                            if k == 0 {
                                255
                            } else if (k & 3) == 0 {
                                120
                            } else {
                                (dens_sq * 72.0) as u32
                            }
                        }
                        _ => {
                            if k == 0 {
                                255
                            } else if (k & 3) == 0 {
                                175
                            } else {
                                (dens_sq * 155.0) as u32
                            }
                        }
                    };
                    if (kh & 0xFF) < dt {
                        ((kh >> 8) as u8 & 3) + 1
                    } else {
                        0
                    }
                } else {
                    MELODY_GRID[style][k]
                };
                if gv != 0 {
                    note_slot = (gv as usize - 1) & 3;
                    if use_seed_riff
                        && (style == 1 || style == 5)
                        && st.density > 0.65
                        && ((kh >> 12) & 7) == 0
                    {
                        oct_jump = 2.0;
                    }
                    if k == mel_s16 {
                        is_trig = true;
                    }
                    break;
                }
            }
            let seq_pitch_hz =
                STYLE_NOTES[style][bar][note_slot] * oct_mul * oct_jump * st.transpose_mul;

            let bit = 1u16 << s16;
            let is_kick = (st.kick_mask & bit) != 0;
            let is_snare = (st.snare_mask & bit) != 0;
            let is_hat = (st.hat_mask & bit) != 0;

            // Priorité : 1) Note live (Clavier PC / MIDI / FM-1 / Sound Lab)
            //            2) Arpégiateur 8 algorithmes (si arp_mode > 0)
            //            3) Mélodie utilisateur quantifiée sur la boucle 16 pas
            //            4) Séquenceur génératif interne
            let (pitch_hz, lead_gate) = if st.live_midi >= 24 {
                (midi_to_hz(st.live_midi), 1.0)
            } else if st.arp_mode > 0 {
                // Gamme d'accord étendue sur 8 degrés (4 notes x 2 octaves)
                let chord = STYLE_NOTES[style][bar];
                let arp_pool: [f32; 8] = [
                    chord[0],
                    chord[1],
                    chord[2],
                    chord[3],
                    chord[0] * 2.0,
                    chord[1] * 2.0,
                    chord[2] * 2.0,
                    chord[3] * 2.0,
                ];
                let (idx, gate_on) = match st.arp_mode {
                    // 1: UP
                    1 => (mel_s16 % 8, true),
                    // 2: DOWN
                    2 => (7 - (mel_s16 % 8), true),
                    // 3: UP-DOWN (14-step ping-pong)
                    3 => {
                        let p = mel_s16 % 14;
                        let i = if p < 8 { p } else { 14 - p };
                        (i.min(7), true)
                    }
                    // 4: CONVERGE (bords -> centre)
                    4 => {
                        const CONV: [usize; 8] = [0, 7, 1, 6, 2, 5, 3, 4];
                        (CONV[mel_s16 % 8], true)
                    }
                    // 5: DIVERGE (centre -> bords)
                    5 => {
                        const DIV: [usize; 8] = [3, 4, 2, 5, 1, 6, 0, 7];
                        (DIV[mel_s16 % 8], true)
                    }
                    // 6: OCTAVE JUMP (alterne basse et octave sup)
                    6 => {
                        let base = (mel_s16 / 2) % 4;
                        let hi = if (mel_s16 & 1) == 1 { 4 } else { 0 };
                        (base + hi, true)
                    }
                    // 7: EUCLIDEAN E(11,16)
                    7 => {
                        let hit = ((mel_s16 * 11) % 16) < 11;
                        ((mel_s16 * 3) % 8, hit)
                    }
                    // 8: RANDOM WALK musical déterministe
                    _ => {
                        let rw = (h as usize + mel_s16 * 5) % 8;
                        (rw, (h & 7) != 0)
                    }
                };
                let g = if gate_on && mel_phase < (0.45 + st.groove * 0.40) {
                    1.0
                } else {
                    0.0
                };
                (arp_pool[idx] * oct_mul * st.transpose_mul, g)
            } else if st.has_user_melody {
                let mut u_midi = 0u8;
                let mut u_trig = false;
                for k in (0..=mel_s16).rev() {
                    if st.user_melody[k] >= 24 {
                        u_midi = st.user_melody[k];
                        if k == mel_s16 {
                            u_trig = true;
                        }
                        break;
                    }
                }
                if u_midi >= 24 {
                    let g = if st.melody_div <= 1 || style == 0 || style == 4 || style == 7 {
                        if u_trig && mel_phase < 0.06 { 0.0 } else { 1.0 }
                    } else if u_trig && mel_phase < (0.65 + st.groove * 0.30) {
                        1.0
                    } else {
                        0.0
                    };
                    (midi_to_hz(u_midi), g)
                } else {
                    (seq_pitch_hz, 0.0)
                }
            } else if style == 6 {
                // ===== METAL DROP-C (ARCHITECTS / GOJIRA / KORN / METALLICA) =====
                // Verrouille la guitare rythmique sur le `kick_mask` avec vrais silences palm-mute !
                // Si double-pédale continue (Thrash 0xFFFF), joue un vrai galop thrash (0, 2, 3) !
                let is_thrash_full = st.kick_mask == 0xFFFF;
                let chug_step = if is_thrash_full {
                    matches!(s16 & 3, 0 | 2 | 3)
                } else {
                    is_kick
                };
                // Progression Drop-C authentique sur 4 mesures (pédale C2 + seconde mineure Db2 + triton F#2 + descente Bb1/Ab1)
                let riff_hz: f32 = match bar {
                    0 => {
                        if s16 >= 13 {
                            69.30 // Db2 (tension Phrygienne!)
                        } else {
                            65.41 // C2 (corde à vide Drop-C)
                        }
                    }
                    1 => {
                        if s16 >= 12 {
                            69.30 // Db2
                        } else if s16 >= 10 {
                            77.78 // Eb2
                        } else {
                            65.41 // C2
                        }
                    }
                    2 => {
                        if s16 == 10 || s16 == 11 {
                            92.50 // F#2 (triton Metalcore!)
                        } else if s16 >= 12 {
                            69.30 // Db2
                        } else if s16 < 4 {
                            58.27 // Bb1
                        } else {
                            65.41 // C2
                        }
                    }
                    _ => {
                        if s16 < 4 {
                            58.27 // Bb1
                        } else if s16 < 8 {
                            65.41 // C2
                        } else if s16 < 12 {
                            69.30 // Db2
                        } else {
                            77.78 // Eb2 -> résout sur C2 !
                        }
                    }
                };
                // Gate ultra-serré sur les chugs rapides (0.38 = vrais silences palm-mute Metalcore!)
                // vs 0.84 sur les power chords dissonants (Db2 / F#2 / Eb2) qui résonnent !
                let is_open_accent = riff_hz > 66.5 || (s16 == 8 && bar == 2);
                let gate_len = if is_open_accent { 0.84 } else { 0.38 };
                let g = if st.energy >= 0.08 && chug_step && phase_in_step < gate_len {
                    1.0
                } else {
                    0.0
                };
                (riff_hz * st.transpose_mul, g)
            } else if safe_bpm <= 72.0 && st.density <= 0.36 {
                // ===== MODE AMBIENT CALME / RESPIRATION LENTE =====
                // Tient une seule note consonante (fondamentale / quinte) sur 1 à 2 mesures entières,
                // sans jamais déclencher de mélodie rapide en fond.
                let hold_two_bars = st.density <= 0.26;
                let amb_bar = if hold_two_bars { bar & 2 } else { bar };
                let amb_hz = STYLE_NOTES[style][amb_bar][amb_bar & 1] * oct_mul * st.transpose_mul;
                let breath_gap = if hold_two_bars {
                    (bar & 1) == 1 && s16 >= 14
                } else {
                    s16 >= 14
                };
                let g = if st.energy < 0.08 || breath_gap {
                    0.0
                } else {
                    1.0
                };
                (amb_hz, g)
            } else {
                let g = if st.energy < 0.08 {
                    0.0
                } else if st.melody_div <= 1 || style == 0 || style == 4 || style == 7 {
                    if is_trig && mel_phase < 0.06 {
                        0.0
                    } else {
                        1.0
                    }
                } else if grid_val != 0 && mel_phase < (0.55 + st.groove * 0.35) {
                    1.0
                } else {
                    0.0
                };
                (seq_pitch_hz, g)
            };

            // Turnaround musical automatique en fin de 4e mesure (bar == 3, pas 13..15)
            // pour que les boucles respirent comme un vrai batteur / groovebox pro !
            let is_turnaround_ghost =
                bar == 3 && st.energy > 0.45 && (s16 == 13 || s16 == 15) && !is_kick;
            let is_turnaround_kick = bar == 3 && st.energy > 0.65 && s16 == 14;

            let is_rock_crash = (style == 2 || style == 6)
                && ((bar == 0 && s16 == 0) || (style == 6 && bar == 2 && s16 == 0));
            let is_rock_tom = (style == 2 || style == 6)
                && bar == 3
                && (s16 == 12 || s16 == 13 || s16 == 14 || s16 == 15);
            let is_ghost = is_turnaround_ghost
                || (style == 0 && (s16 == 7 || s16 == 9 || s16 == 15) && st.density > 0.45);

            let perc_bus = if phase_in_step < 0.22 {
                if is_rock_crash {
                    1.15
                } else if is_rock_tom {
                    0.52
                } else if is_kick || is_turnaround_kick {
                    1.00
                } else if is_snare {
                    0.80
                } else if is_ghost {
                    0.65
                } else if is_hat {
                    0.40
                } else {
                    0.0
                }
            } else {
                0.0
            };

            OUTPUT_BUF[i] = lead_gate;
            OUTPUT_BUF[DEFAULT_BLOCK_SIZE + i] = pitch_hz;
            OUTPUT_BUF[2 * DEFAULT_BLOCK_SIZE + i] = if is_kick && phase_in_step < 0.22 {
                1.0
            } else {
                0.0
            };
            OUTPUT_BUF[3 * DEFAULT_BLOCK_SIZE + i] = perc_bus;
        }
    }
}

#!/usr/bin/env bash
# LeVigilant — Optional Open / CC0 Sample Pack Downloader
# Downloads verified vintage drum machine & CC0 medieval/acoustic WAV kits
# into ./samples/<pack>/ (gitignored) so they appear automatically in MIXER -> SAMPLER.
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
SAMPLES_DIR="$ROOT_DIR/samples"
mkdir -p "$SAMPLES_DIR"

fetch_wav() {
    local url="$1"
    local dest="$2"
    mkdir -p "$(dirname "$dest")"
    if [[ -f "$dest" ]]; then
        echo "  [skip] $(basename "$dest")"
        return 0
    fi
    if curl -fsSL "$url" -o "$dest"; then
        echo "  [ok]   $(basename "$dest")"
    else
        echo "  [warn] failed: $url" >&2
        rm -f "$dest"
    fi
}

TDM="https://raw.githubusercontent.com/geikha/tidal-drum-machines/main/machines"

echo "=== 1. Roland TR-808 (geikha/tidal-drum-machines) ==="
fetch_wav "$TDM/RolandTR808/rolandtr808-bd/BD0000.WAV" "$SAMPLES_DIR/TR-808/01_BD_808.wav"
fetch_wav "$TDM/RolandTR808/rolandtr808-sd/SD0000.WAV" "$SAMPLES_DIR/TR-808/02_SD_808.wav"
fetch_wav "$TDM/RolandTR808/rolandtr808-cp/cp0.wav"    "$SAMPLES_DIR/TR-808/03_CP_808.wav"
fetch_wav "$TDM/RolandTR808/rolandtr808-oh/OH00.WAV"   "$SAMPLES_DIR/TR-808/04_OH_808.wav"

echo "=== 2. Roland TR-909 (geikha/tidal-drum-machines) ==="
fetch_wav "$TDM/RolandTR909/rolandtr909-bd/Bassdrum-01.wav" "$SAMPLES_DIR/TR-909/01_Kick_909.wav"
fetch_wav "$TDM/RolandTR909/rolandtr909-sd/naredrum.wav"    "$SAMPLES_DIR/TR-909/02_Snare_909.wav"
fetch_wav "$TDM/RolandTR909/rolandtr909-cp/Clap.wav"        "$SAMPLES_DIR/TR-909/03_Clap_909.wav"
fetch_wav "$TDM/RolandTR909/rolandtr909-oh/Hat%20Open.wav"  "$SAMPLES_DIR/TR-909/04_OpenHat_909.wav"

echo "=== 3. LinnDrum (geikha/tidal-drum-machines) ==="
fetch_wav "$TDM/LinnDrum/linndrum-bd/Bassdrum.wav"       "$SAMPLES_DIR/LinnDrum/01_Kick_Linn.wav"
fetch_wav "$TDM/LinnDrum/linndrum-sd/0Snarderum-01.wav"  "$SAMPLES_DIR/LinnDrum/02_Snare_Linn.wav"
fetch_wav "$TDM/LinnDrum/linndrum-cp/Clap.wav"           "$SAMPLES_DIR/LinnDrum/03_Clap_Linn.wav"
fetch_wav "$TDM/LinnDrum/linndrum-oh/Hat%20Open.wav"     "$SAMPLES_DIR/LinnDrum/04_OpenHat_Linn.wav"

echo "=== 4. Akai MPC60 12-Bit (geikha/tidal-drum-machines) ==="
fetch_wav "$TDM/AkaiMPC60/akaimpc60-bd/0%20Bassdrum.wav"  "$SAMPLES_DIR/AkaiMPC60/01_Kick_MPC60.wav"
fetch_wav "$TDM/AkaiMPC60/akaimpc60-sd/Snare%201.wav"     "$SAMPLES_DIR/AkaiMPC60/02_Snare_MPC60.wav"
fetch_wav "$TDM/AkaiMPC60/akaimpc60-hh/Closed%20Hat.wav"  "$SAMPLES_DIR/AkaiMPC60/03_CHat_MPC60.wav"
fetch_wav "$TDM/AkaiMPC60/akaimpc60-oh/Open%20Hat.wav"    "$SAMPLES_DIR/AkaiMPC60/04_OHat_MPC60.wav"

echo "=== 5. Real Acoustic CC0 Packs (sgossner/VCSL — CC0 1.0 Public Domain) ==="
VCSL="https://raw.githubusercontent.com/sgossner/VCSL/master"
fetch_wav "$VCSL/Membranophones/Struck%20Membranophones/Bass%20Drum%202/bassdrum_hit_ff.wav"                       "$SAMPLES_DIR/VCSL-Medieval/01_BassDrum_Medieval.wav"
fetch_wav "$VCSL/Membranophones/Struck%20Membranophones/Snare%20Drum,%20Rope%20Tension/Hi/RopeSnare_hi_sn_Main_vl4_rr1.wav" "$SAMPLES_DIR/VCSL-Medieval/02_RopeSnare_Medieval.wav"
fetch_wav "$VCSL/Idiophones/Struck%20Idiophones/Tambourine%201/Tamb1_Hit_v2_rr1_Mid.wav"                          "$SAMPLES_DIR/VCSL-Medieval/03_Tambourine_Real.wav"
fetch_wav "$VCSL/Membranophones/Struck%20Membranophones/Frame%20Drum/HDrumL_Hit_v3_rr1_Sum.wav"                   "$SAMPLES_DIR/VCSL-Medieval/04_FrameDrum_Forte.wav"

fetch_wav "$VCSL/Membranophones/Struck%20Membranophones/Bass%20Drum%202/bassdrum_hit_ff.wav"                       "$SAMPLES_DIR/VCSL-Orchestra/01_GranCassa_ff.wav"
fetch_wav "$VCSL/Membranophones/Struck%20Membranophones/Timpani%201/Hit/Timpani1_Hit_v4_rr1_Sum.wav"              "$SAMPLES_DIR/VCSL-Orchestra/02_Timpani_Hit.wav"
fetch_wav "$VCSL/Idiophones/Struck%20Idiophones/Clash%20Cymbals%201/cymbal_crash1_mf1.wav"                        "$SAMPLES_DIR/VCSL-Orchestra/03_ClashCymbal.wav"
fetch_wav "$VCSL/Idiophones/Struck%20Idiophones/Gong%201/gong_f.wav"                                              "$SAMPLES_DIR/VCSL-Orchestra/04_Gong_Real.wav"

fetch_wav "$VCSL/Idiophones/Struck%20Idiophones/Cajon/Cajon_hit1_fff_rr1.wav"                                     "$SAMPLES_DIR/VCSL-WorldPerc/01_Cajon_Bass.wav"
fetch_wav "$VCSL/Membranophones/Struck%20Membranophones/Darbuka/Darbuka_1_hit_vl2_rr1.wav"                        "$SAMPLES_DIR/VCSL-WorldPerc/02_Darbuka_Real.wav"
fetch_wav "$VCSL/Membranophones/Struck%20Membranophones/Conga/Conga_HitFM_v2_rr1_Sum.wav"                         "$SAMPLES_DIR/VCSL-WorldPerc/03_Conga_Real.wav"
fetch_wav "$VCSL/Idiophones/Struck%20Idiophones/Shaker,%20Large/LShaker_Hit_rr1_Mid.wav"                          "$SAMPLES_DIR/VCSL-WorldPerc/04_Shaker_Large.wav"

fetch_wav "$VCSL/Idiophones/Struck%20Idiophones/Tubular%20Bells%201/chimes_D3_ff_rr1.wav"                         "$SAMPLES_DIR/VCSL-AcousticBells/01_TubularBell_D3.wav"
fetch_wav "$VCSL/Idiophones/Struck%20Idiophones/Hand%20Bells,%20Nepalese/HB_1.wav"                                "$SAMPLES_DIR/VCSL-AcousticBells/02_NepaleseBell.wav"
fetch_wav "$VCSL/Idiophones/Struck%20Idiophones/Marimba/Marimba_hit_Outrigger_C2_loud_01.wav"                     "$SAMPLES_DIR/VCSL-AcousticBells/03_Marimba_C2.wav"
fetch_wav "$VCSL/Chordophones/Zithers/Psaltery,%20Bowed%20and%20Plucked/LongBow/BowedPsaltery_D4_Main_LongBow_rr1.wav" "$SAMPLES_DIR/VCSL-AcousticBells/04_BowedPsaltery_D4.wav"

echo "=== 6. Studio Acoustic Metal & Rock Kits (AVL Drumkits via oramics/sampled — Open) ==="
AVL="https://raw.githubusercontent.com/oramics/sampled/master/DRUMS/avl-drumkits-1.1"
fetch_wav "$AVL/36-Pearl22Kick-5.wav"            "$SAMPLES_DIR/AVL-Metal/01_Pearl22Kick.wav"
fetch_wav "$AVL/38-PorkpieSnare-5.wav"           "$SAMPLES_DIR/AVL-Metal/02_PorkpieSnare.wav"
fetch_wav "$AVL/46-SabianRockHatSemiOpen-5.wav"  "$SAMPLES_DIR/AVL-Metal/03_SabianHatOpen.wav"
fetch_wav "$AVL/49-SabianAA16Crash-5.wav"        "$SAMPLES_DIR/AVL-Metal/04_SabianCrash.wav"

fetch_wav "$AVL/36-Ludwig26Kick-5.wav"           "$SAMPLES_DIR/AVL-Rock/01_Ludwig26Kick.wav"
fetch_wav "$AVL/38-PearlSnare-5.wav"             "$SAMPLES_DIR/AVL-Rock/02_PearlSnare.wav"
fetch_wav "$AVL/42-SabianRockHatClosed-5.wav"    "$SAMPLES_DIR/AVL-Rock/03_SabianHatClosed.wav"
fetch_wav "$AVL/49-ZildjianA20Crash-5.wav"       "$SAMPLES_DIR/AVL-Rock/04_ZildjianCrash.wav"

echo ""
echo "Done! Click RESCAN in LeVigilant (MIXER -> SAMPLER -> LOCAL samples/) to load any downloaded pack."
echo "You can also drop any of your own .wav folders into: $SAMPLES_DIR/<PackName>/"

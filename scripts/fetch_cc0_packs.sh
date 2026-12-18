#!/usr/bin/env bash
# LeVigilant — Optional Open/CC0 Sample Pack Downloader
# Downloads verified Public Domain / CC0 / openly licensed classic drum & medieval WAVs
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

echo "=== 1. TR-808 Classic (tidalcycles/sounds-tr808-fischer — Open) ==="
BASE_808="https://raw.githubusercontent.com/tidalcycles/sounds-tr808-fischer/master"
fetch_wav "$BASE_808/808bd/BD2525.WAV" "$SAMPLES_DIR/TR-808/01_BD_808.wav"
fetch_wav "$BASE_808/808sd/SD2525.WAV" "$SAMPLES_DIR/TR-808/02_SD_808.wav"
fetch_wav "$BASE_808/808cp/CP.WAV"     "$SAMPLES_DIR/TR-808/03_CP_808.wav"
fetch_wav "$BASE_808/808oh/OH25.WAV"   "$SAMPLES_DIR/TR-808/04_OH_808.wav"

echo "=== 2. TR-909 / CR-78 / LinnDrum (oramics/sampled — Public Domain / Permissive) ==="
BASE_ORA="https://raw.githubusercontent.com/oramics/sampled/master/DRUMS"
fetch_wav "$BASE_ORA/TR-909/kick.wav"       "$SAMPLES_DIR/TR-909/01_Kick_909.wav"
fetch_wav "$BASE_ORA/TR-909/snare.wav"      "$SAMPLES_DIR/TR-909/02_Snare_909.wav"
fetch_wav "$BASE_ORA/TR-909/clap.wav"       "$SAMPLES_DIR/TR-909/03_Clap_909.wav"
fetch_wav "$BASE_ORA/TR-909/hh-open.wav"    "$SAMPLES_DIR/TR-909/04_OpenHat_909.wav"

fetch_wav "$BASE_ORA/CR-78/kick.wav"        "$SAMPLES_DIR/CR-78/01_Kick_CR78.wav"
fetch_wav "$BASE_ORA/CR-78/snare.wav"       "$SAMPLES_DIR/CR-78/02_Snare_CR78.wav"
fetch_wav "$BASE_ORA/CR-78/hihat.wav"       "$SAMPLES_DIR/CR-78/03_Hat_CR78.wav"
fetch_wav "$BASE_ORA/CR-78/tambourine.wav"  "$SAMPLES_DIR/CR-78/04_Tamb_CR78.wav"

fetch_wav "$BASE_ORA/LM-2/kick.wav"         "$SAMPLES_DIR/LinnDrum/01_Kick_LM2.wav"
fetch_wav "$BASE_ORA/LM-2/snare.wav"        "$SAMPLES_DIR/LinnDrum/02_Snare_LM2.wav"
fetch_wav "$BASE_ORA/LM-2/clap.wav"         "$SAMPLES_DIR/LinnDrum/03_Clap_LM2.wav"
fetch_wav "$BASE_ORA/LM-2/cabasa.wav"       "$SAMPLES_DIR/LinnDrum/04_Cabasa_LM2.wav"

echo "=== 3. Medieval & Acoustic (sgossner/VCSL — CC0 1.0 Public Domain) ==="
BASE_VCSL="https://raw.githubusercontent.com/sgossner/VCSL/master"
fetch_wav "$BASE_VCSL/Percussion/Membranophones/Frame%20Drum/FrameDrum_Hit_v2_rr1_Main.wav" "$SAMPLES_DIR/VCSL-Medieval/01_FrameDrum.wav"
fetch_wav "$BASE_VCSL/Percussion/Idiophones/Tambourine/Tambourine_Hit_v2_rr1_Main.wav"     "$SAMPLES_DIR/VCSL-Medieval/02_Tambourine.wav"
fetch_wav "$BASE_VCSL/Strings/Harp/Harp_D3_mf_rr1.wav"                                     "$SAMPLES_DIR/VCSL-Medieval/03_Harp_D3.wav"
fetch_wav "$BASE_VCSL/Strings/Harp/Harp_A3_mf_rr1.wav"                                     "$SAMPLES_DIR/VCSL-Medieval/04_Harp_A3.wav"

echo ""
echo "Done! Click RESCAN in LeVigilant (MIXER -> SAMPLER -> LOCAL samples/) to load any downloaded pack."
echo "You can also drop any of your own .wav folders into: $SAMPLES_DIR/<PackName>/"

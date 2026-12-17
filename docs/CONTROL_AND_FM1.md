# Bus de Contrôle Unifié & Option Matérielle M-VAVE FM-1

Ce document explique comment **LeVigilant** unifie l'UI, les futurs agents IA (MCP) et les contrôleurs matériels — en particulier l'option de pilotage par un **M-VAVE FM-1** doté d'un firmware dédié — **sans jamais avoir à refondre le moteur audio ou l'architecture**.

---

## 1. Principe : une seule langue (`ControlCommand`)

Tout contrôle dans LeVigilant passe par `levigilant_control::ControlCommand` :
- `SetPlaying(bool)`
- `SetBpm(f32)`
- `SetMacro { index: u8, value: f32 }`
- `SetNodeParam { node: NodeId, param: u32, value: f32 }`
- `TriggerReloadModule { node: NodeId, wasm_path: String }`
- `SelectPage(usize)`

Qu'une commande vienne d'un slider `egui`, d'un outil MCP appelé par un agent, d'un contrôleur MIDI ou d'un encodeur physique du FM-1, elle produit exactement le même événement et suit exactement le même chemin lock-free vers le thread audio.

---

## 2. Le modèle de Page 8-Slots (`ParameterPage`)

Dès la Phase 1, l'interface et le bus de contrôle s'appuient sur une **page normalisée de 8 emplacements (`[EncoderSlot; 8]`)** :

| Slot | Enc. | Affectation Phase 1 |
| --- | --- | --- |
| 0 | `E1` | Paramètre 0 du nœud actif (`FREQ`) |
| 1 | `E2` | Paramètre 1 du nœud actif (`GAIN`) |
| 2 | `E3` | Paramètre 2 du nœud actif (`P2`) |
| 3 | `E4` | Paramètre 3 du nœud actif (`P3`) |
| 4 | `E5` | Macro Kernel 0 (`ENERGY`) |
| 5 | `E6` | Macro Kernel 1 (`DENSITY`) |
| 6 | `E7` | Macro Kernel 2 (`TENSION`) |
| 7 | `E8` | Macro Kernel 3 (`MORPH`) |

En Phase 2+, plusieurs pages seront disponibles (sélectionnables par `SelectPage(n)` : page par nœud, page Kernel/Scènes, page Mixeur).

---

## 3. Retour télémétrie compact (`SurfaceFeedback`)

À chaque frame UI (ou à 20–30 Hz vers le matériel), LeVigilant produit un `SurfaceFeedback` léger :
- `page_title: String` (titre de la page active)
- `labels: [String; 8]` (noms courts des 8 paramètres)
- `values: [f32; 8]` (valeurs normalisées `0.0..1.0`)
- `peak_l`, `peak_r` (niveaux crête pour VU-mètre)
- `bpm`, `playing`, `active_generation` (statut transport & génération WASM)

---

## 4. Intégration future du M-VAVE FM-1 (Phase 4)

Pour brancher un **M-VAVE FM-1** (avec un firmware custom contrôleur) sur LeVigilant, **aucune modification de `levigilant-engine`, `levigilant-abi` ou `levigilant-kernel` n'est nécessaire**. Il suffira d'implémenter le trait `ControlSurface` dans `levigilant-control` :

```rust
pub trait ControlSurface: Send {
    fn name(&self) -> &str;
    fn poll_commands(&mut self, out: &mut Vec<ControlCommand>);
    fn push_feedback(&mut self, feedback: &SurfaceFeedback);
}
```

### Pistes de transport envisagées pour le FM-1
1. **USB-MIDI Class Compliant** (zéro driver côté Linux) :
   - **FM-1 → LeVigilant** : CC standard pour les encodeurs/boutons (ou NRPN / relatif 2's complement) → convertis en `ControlCommand`.
   - **LeVigilant → FM-1** : messages SysEx compacts contenant `SurfaceFeedback` (titre de page, 8 labels courts, 8 valeurs 7-bit, peak VU, BPM) pour rafraîchir l'écran **240×240** du FM-1 à ~20 Hz.
2. **USB-CDC (série virtuel)** en alternative si on veut envoyer aussi une mini-forme d'onde 64 points à l'écran du FM-1.

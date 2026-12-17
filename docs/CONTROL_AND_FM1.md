# Unified Control Bus & Hardware Surface Readiness (M-VAVE FM-1)

This document explains how **LeVigilant** unifies its GPU UI, live MCP AI agents, and physical control surfaces—including future **M-VAVE FM-1** integration with custom firmware—without ever refactoring the audio engine.

---

## 1. Single Command Language (`ControlCommand`)

Every control action flows through `levigilant_control::ControlCommand`:
- `SetPlaying(bool)` / `SetBpm(f32)` / `SetAutoArrange(bool)` / `SetQuantizedSwap(bool)`
- `SetMacro { index: u8, value: f32 }`
- `SetNodeParam { node: NodeId, param: u32, value: f32 }`
- `ApplySemantic(SemanticAction)` / `RollNewSeed` / `SetAbMorph(f32)`
- `SetCable(PatchCable)` / `SetProbeNode(Option<NodeId>)`
- `TriggerReloadModule { node: NodeId }` / `RevertModule { node: NodeId }`
- `ToggleRecording` / `SelectPage(usize)`

Whether a command comes from a rotary dial in `egui`, an MCP tool call, a MIDI CC message, or a hardware encoder on an FM-1, it travels the exact same lock-free path to the real-time engine.

---

## 2. 8-Slot Multi-Page Model (`ControlBank`)

Controls are organized into normalized **8-slot pages (`[EncoderSlot; 8]`)**, matching 8-encoder hardware controllers:
- **Slots `E1..E4`**: Active DAG node parameters (`N0 CLOCK`, `N1 VOICE`, `N2 CHORD`, `N3 DRUMS`, `N4 SPACE`).
- **Slots `E5..E8`**: Global Kernel macros (`ENERGY`, `DENSITY`, `TENSION`, `MORPH`), kept synchronized across all pages.

---

## 3. Compact Hardware Telemetry (`SurfaceFeedback`)

Every UI frame (or at 20–30 Hz for hardware), LeVigilant produces a lightweight `SurfaceFeedback` snapshot:
- `page_index`, `page_count`, `page_title`
- `labels: [String; 8]` & `values: [f32; 8]`
- `peak_l`, `peak_r`, `bpm`, `playing`, `gate_lanes: [f32; 4]`

---

## 4. Planned Hardware Integration (Phase 4)

To connect a MIDI controller or a custom-firmware **M-VAVE FM-1**, implement the `ControlSurface` trait in `levigilant-control`:

```rust
pub trait ControlSurface: Send {
    fn name(&self) -> &str;
    fn poll_commands(&mut self, out: &mut Vec<ControlCommand>);
    fn push_feedback(&mut self, feedback: &SurfaceFeedback);
}
```

Planned transports:
1. **Standard USB-MIDI CC / Clock (`midir`)** for any generic MIDI controller.
2. **Bidirectional SysEx / USB-CDC protocol** for a custom **M-VAVE FM-1** controller firmware (8 encoders + transport/scene buttons + 240×240 LCD feedback driven by `SurfaceFeedback`).

# LeVigilant Live MCP Server (Model Context Protocol)

Whenever **LeVigilant** is running, it exposes a **Streamable HTTP MCP server** (spec `2025-03-26`, JSON-RPC 2.0) on:
- **`http://127.0.0.1:7878/mcp`** (override with `LEVIGILANT_MCP_ADDR`)
- **`http://127.0.0.1:7878/health`** (quick healthcheck)

The server runs on a dedicated non-RT thread: it never blocks the audio thread and dispatches all mutations through the unified `ControlCommand` bus.

---

## 1. Connecting an AI Agent (Antigravity, OpenCode, Claude Code)

Add this entry to your `mcp_config.json` while LeVigilant is running:

```json
{
  "mcpServers": {
    "levigilant": {
      "url": "http://127.0.0.1:7878/mcp"
    }
  }
}
```

---

## 2. Available MCP Tools (8 Tools)

| Tool | Description |
| --- | --- |
| `graph_inspect` | Returns full JSON state of the 5-node stereo DAG (nodes, WASM packages, active generations, parameter values, macros, BPM, section). |
| `telemetry_read` | Returns real-time audio & logic telemetry (`peak_db`, `rms_db`, `limiter_active`, `bar`, `step_16`, `gate_lanes`, per-node peaks, and an **8-band frequency spectrum** from `sub` to `air`). |
| `param_set` | Sets any node parameter (`node: 0..4`, `param: 0..3`, `value: 0..1`) or global Kernel macro (`macro_index: 0..3`). |
| `transport_control` | Controls `playing`, `bpm`, `auto_arrange`, `quantized_swap`, `new_seed`, `ab_morph`, or triggers a semantic action (`boost_energy`, `darker`, `sparser`, `build`, `break`, `reset`). |
| `graph_connect` | Dynamically updates or adds a DAG patch cable (`from_node < to_node`, `from_ch`, `to_ch`, `gain: 0.0..2.0`). Set `gain=0.0` to mute a cable. |
| `module_build_reload` | Compiles a WASM module crate (`clock-logic`, `fm-voice`, `chord-pad`, `perc-synth`, `dub-space`) to `wasm32-unknown-unknown --release` and hot-reloads it click-free. |
| `module_write_and_reload` | Writes new `#![no_std]` Rust DSP source to `modules/<package>/src/lib.rs`, compiles to WASM release, and hot-reloads it live. On compile error, audio continues untouched and full compiler diagnostics are returned. |
| `module_revert` | Instantly rolls back a node (`node: 0..4`) to its previous working WASM generation with a click-free crossfade. |

---

## 3. Quick `curl` Examples

```bash
# Healthcheck
curl -s http://127.0.0.1:7878/health

# List all 8 MCP tools
curl -s -X POST http://127.0.0.1:7878/mcp \
  -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'

# Read live spectral telemetry
curl -s -X POST http://127.0.0.1:7878/mcp \
  -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"telemetry_read","arguments":{}}}'

# Trigger a new seed + BUILD semantic gesture
curl -s -X POST http://127.0.0.1:7878/mcp \
  -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"transport_control","arguments":{"new_seed":true,"semantic":"build"}}}'
```

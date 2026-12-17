# Serveur MCP Live de LeVigilant (Phase 3 — Agent-Native)

Dès que **LeVigilant** tourne, il expose un serveur **MCP Streamable HTTP** (spec `2025-03-26`, JSON-RPC 2.0) sur :
- **`http://127.0.0.1:7878/mcp`** (modifiable via `LEVIGILANT_MCP_ADDR`)
- **`http://127.0.0.1:7878/health`** (vérification rapide)

Le serveur tourne sur un thread dédié hors-RT : il ne bloque jamais l'audio et passe par le même bus `ControlCommand` unifié que l'UI et la future surface **M-VAVE FM-1**.

---

## 1. Connexion depuis Antigravity / OpenCode / Claude Code

Ajoute simplement dans ton `mcp_config.json` (quand LeVigilant est lancé) :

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

## 2. Les 7 outils MCP exposés

| Outil | Rôle |
| --- | --- |
| `graph_inspect` | Retourne la topologie JSON complète (5 nœuds, générations WASM, paramètres, macros, BPM, section). |
| `telemetry_read` | Retourne la télémétrie temps réel : `peak_db`, `rms_db`, `limiter_active`, `bar`, `step_16`, `gate_lanes` et **8 bandes spectrales** (`sub`..`air`) pour que l'agent « entende » le mix. |
| `param_set` | Modifie un paramètre de nœud (`node: 0..4`, `param: 0..3`, `value: 0..1`) ou une macro Kernel (`macro_index: 0..3`). |
| `transport_control` | Pilote `playing`, `bpm`, `auto_arrange`, `quantized_swap`, `new_seed`, `ab_morph`, ou une action sémantique (`boost_energy`, `darker`, `sparser`, `build`, `break`, `reset`). |
| `module_build_reload` | Compile un module WASM (`clock-logic`, `fm-voice`, `chord-pad`, `perc-synth`, `dub-space`) en `wasm32-unknown-unknown --release` et le hot-reload sans clic. |
| `module_write_and_reload` | Écrit un nouveau code Rust `#![no_std]` dans `modules/<package>/src/lib.rs`, le compile et le hot-reload en direct. En cas d'erreur de compilation, retourne les erreurs `rustc` à l'agent **sans couper le son**. |
| `module_revert` | Revient instantanément à la génération WASM précédente sur un nœud (`node: 0..4`) avec crossfade sans clic. |

---

## 3. Test rapide en ligne de commande (`curl`)

```bash
# Healthcheck
curl -s http://127.0.0.1:7878/health

# Lister les 7 outils MCP
curl -s -X POST http://127.0.0.1:7878/mcp \
  -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list"}'

# Lire la télémétrie spectrale live
curl -s -X POST http://127.0.0.1:7878/mcp \
  -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"telemetry_read","arguments":{}}}'

# Générer un nouveau seed + passer en mode BUILD
curl -s -X POST http://127.0.0.1:7878/mcp \
  -H "Content-Type: application/json" \
  -d '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"transport_control","arguments":{"new_seed":true,"semantic":"build"}}}'
```

<p align="center">
  <img src="docs/logo.png" width="112" alt="PotatoKing logo">
</p>

# PotatoKing

**v0.0.1-rc1-alpha3 · Alpha development preview**
**NewBeta Will Coming**

A local-first, continuously running personal Super-agent built around an event-flow timeline rather than a DAG editor. One conversational Router coordinates context-isolated Workers while the interface stays fully responsive.

## Features and direction

- **Event-flow workspace** — inspect Triggers, Router decisions, Worker activity, tool arguments, and results in an expandable timeline.
- **Adaptive native interface** — a single Rust and Slint interface built on the Material Design 3 component set and themed with the PotatoKing brand palette. It switches between a touch-first mobile shell (bottom navigation, tonal cards, large targets) and a desktop shell (sidebar, dense rows, status bar) at an 840 point breakpoint, with phone and tablet layouts sharing one codebase.
- **Chinese by default** — the whole interface ships in Simplified Chinese, with an English switch in Settings that persists locally. Engine events, statuses, roles, and error categories are translated on the client, so the engine keeps one canonical vocabulary.
- **Single-kernel engine** — a native Rust engine owns all Agent state and execution, ZCode-style: the interface is a thin renderer that talks to it over authenticated loopback JSON-RPC, and every Agent capability lives in one process with one source of truth. On every platform the engine runs in-process behind the same loopback contract.
- **Two-layer orchestration** — a lightweight Router batches and dispatches incoming Triggers; Workers execute in isolated worktrees with per-agent Markdown memory.
- **Event-driven core** — two-level filtering (deterministic fast path, semantic slow path), thread subscriptions with direct dispatch, Inline & Spill context with chain-of-recall, and speculative execution.
- **Full-duplex interaction** — long-running tools run through `start` / `stop`; results stream back as new events while the conversation keeps moving.
- **Self-healing Watchdog** — an independent control loop monitors every Worker for stalls and off-track work, and can be queried in plain language.
- **Local persistence** — an append-only journal keeps sessions, tasks, events, and usage on the device; no hosted backend.
- **Pluggable models** — OpenAI-compatible protocols, Anthropic, Gemini, and local inference (Ollama, llama.cpp, LM Studio, MNN), with per-task model routing and custom headers.

This is an early development preview, not a feature-complete release. Capabilities are not considered complete merely because their configuration or interface is present.

Remote model providers are optional integrations. When selected, requests go to the configured provider; application state, orchestration, and execution remain on the user's device.

## Super-agent architecture

The design follows the DeepSeek Harness team's **Super-agent design exploration**, published through its official WeChat account on **October 31, 2026**: two-layer orchestration, event-driven routing, full-duplex interaction, separation of state and computation, and an independent Watchdog.

PotatoKing deliberately moves the original cloud-hosted Agent Loop onto the user's device. Continuous operation therefore depends on the local process and the operating system's background-execution limits.

WeChat: https://mp.weixin.qq.com/s/zoS7GlReWPhfCjENGxXCdg
X: https://x.com/DeepSeekHarness/status/2116857257245987236

## Command line

The engine binary is the control surface while the graphical shell is still in progress:

```sh
potatoking serve
potatoking status
potatoking model-add local --base-url http://127.0.0.1:8000/v1 --models model-a,model-b
potatoking send "sort today's downloads"
potatoking usage --range 7d
potatoking stop
```

`potatoking help` lists every command, `--json` emits machine-readable output, and providers added with `model-add` are stored with `0600` permissions and reloaded on the next start.

## Graphical shell

The shell uses Slint 1.19 and the Material Design 3 component set. Fonts and icons are embedded in the binary. Chinese and English, light and dark themes, font scaling, and the touch/desktop layouts use the same Rust application state.

```sh
cargo run --manifest-path ui-rust/Cargo.toml
cargo test --manifest-path ui-rust/Cargo.toml
```

On Linux, install the X11, Wayland, xkbcommon, EGL/OpenGL, Fontconfig development packages and `pkg-config` first. Android builds use `cargo apk build --lib --target aarch64-linux-android` from `ui-android`, with the Android SDK, NDK and Java 17 configured.

### Gateway direction

RouterX-Zero is the intended gateway for PotatoKing, rather than a second gateway implementation inside this repository. Its lifecycle is not integrated yet. Once a gateway is running, configure its OpenAI-compatible endpoint as a provider in Settings; the default RouterX-Zero endpoint is `http://127.0.0.1:3435/v1`.

## Build and downloads

Build status, diagnostic logs, and downloadable artifacts are available in [GitHub Actions](https://github.com/SandroneTeamDev/PotatoKing/actions). Open a successful **Build** run and use its artifacts. A failed run is not a release.

## License

[AGPL-3.0](LICENSE)

This application uses the Slint runtime under its GPL-3.0 license option. The Material Design 3 component set under `ui-libraries/material` carries its own MIT license in `ui-libraries/material/LICENSE.md`.

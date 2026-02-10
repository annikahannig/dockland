# Dockland

**Work in progress.**

A nested Wayland compositor written in Rust using [Smithay](https://github.com/Smithay/smithay).
Runs inside another Wayland compositor via the layer-shell protocol.
The code is based on the Smallvil example.

## Build & Run

```bash
cargo run
```

Requires a running Wayland session with layer shell support.
I recommend [niri](https://github.com/niri-wm/niri).

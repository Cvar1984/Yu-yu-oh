# web

- `play/`: the browser game. The Rust engine, card scripts and the trained
  network run in the page as WebAssembly (`crates/ygo-wasm`); the page's
  JavaScript only draws and sends JSON commands, so it never computes rules
  itself. Build with `scripts/build-web.sh`, which writes the page,
  `ygo.wasm`, the network and the data files to `play/dist/` (git-ignored).
  It needs no server (owner, 2026-11-28): any static file server will do.

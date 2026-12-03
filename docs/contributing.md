# Contributing

```sh
nix develop            # or install the packages from packaging/build.sh
cargo test
cargo clippy --all-targets
cargo fmt
```

- `src/dsp/`: the effects, pure Rust, allocation-free in `process`.
- `src/engine/`: the PipeWire daemon (graph mirror, capture, virtual source).
- `src/gui/`: the libcosmic window, a client of the daemon's socket.
- `src/ctl.rs`, `src/ipc.rs`, `src/model.rs`: the CLI and the JSON protocol.

`scripts/screenshots.sh` regenerates the documentation screenshots with the
real window and a fake daemon (`scripts/demo-daemon.py`): no real device or
session data shows up.

Releases: bump `version` in `Cargo.toml`, add the `## [x.y.z]` section to
`CHANGELOG.md`, tag `vx.y.z` and push the tag. CI builds every package,
publishes the release and points the Nix flake at the new binary.

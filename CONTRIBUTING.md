# Contributing

Thanks for helping. Bug reports, fixes and new app checks are all welcome.

## Before you start

- For a bug, open an issue with the version (`hekaton --version`), the operating system, the call you sent and the reply you got. Leave out anything private on your screen.
- For a security problem, do not open a public issue. See [SECURITY.md](SECURITY.md).
- For a larger change, open an issue first so we can agree on the shape before you write it.

## Build and check

You need Rust 1.88 or later and Python 3 (for the parity script tests). These are the checks CI runs on Windows, macOS and Linux:

```bash
cargo fmt --check
cargo build --workspace
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
python -m unittest discover -s tests/parity
```

`cargo test --workspace` never sends input to your desktop. The tests that read a real desktop are marked `#[ignore]` and run only when you ask for them (for example `cargo test -p hekaton-win -- --ignored`). The checks that drive a real desktop are described in [docs/NATIVE-ACCEPTANCE.md](docs/NATIVE-ACCEPTANCE.md).

## What a good change looks like

- One change per pull request, with a test where one can be written. Most logic lives in `crates/hekaton-core` and is tested against a fake desktop, so it runs on every OS.
- A change that loosens any safety guard (the acknowledgement gate, allowed apps, the hard-to-undo click guard, the stop keys, `read_only`, the action log) says so in the pull request title.
- A change to what the model sees (tool text, reply text, pictures) says so in the description, because it changes how agents behave.
- Docs use plain words. Measured numbers name the machine, the build and how they were measured.

## Licence

By contributing you agree that your work is released under the [MIT licence](LICENSE) of this repository.

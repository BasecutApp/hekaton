# Third-party notices

Hekaton's own code is under the licence in `LICENSE`. These parts are by others and keep their own licences.

| Part | Where | Licence | Licence text |
|---|---|---|---|
| Cinzel font (variable, `Cinzel[wght].ttf`), Copyright 2020 The Cinzel Project Authors (https://github.com/NDISCOVER/Cinzel) | `crates/hekaton-win/assets/sign/fonts/`, built into `hekaton.exe` and `hekatond.exe` on Windows for the "AI is driving" sign | SIL Open Font License 1.1 | `crates/hekaton-win/assets/sign/fonts/OFL-Cinzel.txt` |
| tiny_http (vendored) | `vendor/tiny_http/` | MIT or Apache 2.0 | `vendor/tiny_http/LICENSE-MIT`, `vendor/tiny_http/LICENSE-APACHE` |

## The vendored tiny_http

`vendor/tiny_http/` is tiny_http 0.12.0 as published on crates.io (upstream commit `212b1c4`, recorded in `.cargo_vcs_info.json`; `Cargo.toml.orig` is the upstream manifest as the crate ships it). Its tests, benches and examples are left out. Six files are changed for Hekaton: `src/client.rs`, `src/connection.rs`, `src/lib.rs`, `src/request.rs`, `src/util/equal_reader.rs` and `src/util/refined_tcp_stream.rs`. The changes cap open connections, time out slow requests and responses, cap header size and count, reject ambiguous body framing and serve one request per connection (see "Bounded requests and separate controls" in [docs/RELEASE-NOTES.md](docs/RELEASE-NOTES.md)). The workspace uses this copy through `[patch.crates-io]` in `Cargo.toml`.

Rust crates pulled in through Cargo keep their own licences, listed in each crate's metadata (`cargo metadata`).

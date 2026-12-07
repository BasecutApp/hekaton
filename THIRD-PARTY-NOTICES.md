# Third-party notices

Hekaton's own code is under the licence in `LICENSE`. These parts are by others and keep their own licences.

| Part | Where | Licence | Licence text |
|---|---|---|---|
| Cinzel font (variable, `Cinzel[wght].ttf`), Copyright 2020 The Cinzel Project Authors (https://github.com/NDISCOVER/Cinzel) | `crates/hekaton-win/assets/sign/fonts/`, built into `hekaton.exe` and `hekatond.exe` on Windows for the "AI is driving" sign | SIL Open Font License 1.1 | `crates/hekaton-win/assets/sign/fonts/OFL-Cinzel.txt` |
| tiny_http (vendored) | `vendor/tiny_http/` | MIT or Apache 2.0 | `vendor/tiny_http/LICENSE-MIT`, `vendor/tiny_http/LICENSE-APACHE` |

Rust crates pulled in through Cargo keep their own licences, listed in each crate's metadata (`cargo metadata`).

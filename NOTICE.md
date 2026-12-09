# Third-party notices

SvaraFlow is released under the MIT licence; see `LICENSE`.

## Bundled software

The build uses the following projects. Their full licence texts ship with the
corresponding packages or are available from the upstream projects.

- Tauri 2 and its official plugins - MIT or Apache-2.0
- React and React DOM - MIT
- TypeScript - Apache-2.0
- Vite, Vitest and ESLint - MIT
- Lucide icons (`lucide-react`) - ISC, Copyright (c) Lucide Contributors
- Inter and Poppins font subsets (`assets/fonts/`) - SIL Open Font License 1.1;
  the OFL texts ship next to the files as `OFL-Inter.txt` and `OFL-Poppins.txt`
- whisper.cpp and ggml - MIT, Copyright (c) 2023-2024 The ggml authors
- ONNX Runtime (`ort` / `ort-sys`) - MIT, Copyright (c) Microsoft Corporation
- Silero VAD - MIT, Copyright (c) 2021 Silero Team
- Symphonia - MPL-2.0, Copyright (c) 2017 The Symphonia Project Developers.
  Symphonia is used unmodified and its source is available from its upstream
  repository; the MPL-2.0 text ships with the crate.
- `ureq`, `rustls` and `aws-lc-rs`/`aws-lc-sys` for HTTPS model downloads.
  rustls is MIT/Apache-2.0/ISC; `aws-lc-sys` additionally carries an
  OpenSSL-style licence notice, recorded as an exception in `deny.toml` (H-030).
- Rubato, Symphonia codecs, `sha2`, `fs4`, `http-range` and the other Rust
  dependencies - MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib or
  MPL-2.0; their licence texts ship with the crates and are checked by
  `deny.toml`.

## Models and fonts

No model file is included in this repository. Language packs and models are
downloaded separately and remain under their own licences; notices for a pack
ship with that pack, and restrictive licences are presented as a separate
download with a licence screen. The bundled Inter and Poppins subsets are OFL
1.1 and include their licence texts.

## Branding

The files in `assets/branding/` are copyright Th3 A6add0n and are not covered
by the MIT licence unless the author decides otherwise.

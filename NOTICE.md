# Third-party notices

SvaraFlow is released under the MIT licence; see `LICENSE`.

## Bundled software

The build uses the following projects. Their full licence texts ship with the
corresponding packages or the files named below.

- Tauri 2 and its official plugins - MIT or Apache-2.0
- React and React DOM - MIT
- TypeScript - Apache-2.0
- Vite, Vitest and ESLint - MIT
- Lucide icons (`lucide-react`) - ISC. Portions are held by Cole Bemis
  2013-2023 as part of Feather and are MIT; all other portions are held by
  Lucide Contributors 2025. Both licence texts are reproduced in
  `assets/licenses/lucide-LICENSE.txt`.
- Inter and Poppins font subsets (`assets/fonts/`) - SIL Open Font License 1.1;
  the OFL texts ship next to the files as `OFL-Inter.txt` and `OFL-Poppins.txt`
- whisper.cpp and ggml - MIT, Copyright (c) 2023-2024 The ggml authors
- ONNX Runtime (`ort` / `ort-sys` 2.0.0-rc.15) - MIT, Copyright (c) Microsoft
  Corporation. The MIT text and the upstream third-party notice index are
  reproduced in `assets/licenses/onnxruntime-LICENSE.txt`; the packaged runtime
  ships the upstream notice bundle unchanged.
- Silero VAD 6.3 - MIT, Copyright (c) 2021 Silero Team
- Symphonia 0.6.1 and its format and codec crates - MPL-2.0, Copyright (c) 2017
  The Symphonia Project Developers. Symphonia is used unmodified; its source is
  available from its upstream repository, the MPL-2.0 text ships with the crate,
  and this notice is the recorded source offer for the MPL-covered files.
- `ureq`, `rustls`, `ring` and `aws-lc-rs`/`aws-lc-sys` for HTTPS model
  downloads. rustls is MIT/Apache-2.0/ISC; `ring` carries an ISC-style licence
  with an OpenSSL-style notice; `aws-lc-sys` additionally carries an
  OpenSSL-style licence notice, recorded as an exception in `deny.toml` (H-030).
- ICU4X crates (`icu_segmenter`, `icu_properties` and their data crates) -
  Unicode-3.0, Copyright (c) Unicode, Inc.
- unicode-segmentation, unicode-width, `sha2`, `fs4`, Rubato and the other Rust
  dependencies - MIT, Apache-2.0, BSD-2-Clause, BSD-3-Clause, ISC, Zlib,
  Unicode-3.0 or MPL-2.0; their licence texts ship with the crates and are
  checked by `deny.toml`.

## Models and fonts

No model file is included in this repository. Language packs and models are
downloaded separately and remain under their own licences. Every verified model
file is written with a `<model>.LICENSE.txt` notice beside it naming its
licence, licence text, source URL and attribution; the Packs screen and the
first-run wizard show the same text and link.

- Hinglish: Oriserve Whisper-Hindi2Hinglish-Apex weights (Apache-2.0); the GGML
  conversion is a derived copy of those weights and is redistributed with the
  licence notice.
- Global: OpenAI Whisper large-v3-turbo weights (MIT, Copyright (c) 2022
  OpenAI), converted to GGML by the whisper.cpp project. The MIT licence and
  this attribution are reproduced for the converted file; the source weights
  are published by OpenAI at `https://github.com/openai/whisper`.
- Speech detector: Silero VAD 6.3 (MIT).

The bundled Inter and Poppins subsets are OFL 1.1 and include their licence
texts. Restrictive pack licences, when a future pack uses one, are presented as
a separate download with a licence screen.

## Branding

The files in `assets/branding/` are copyright Th3 A6add0n and are not covered
by the MIT licence unless the author decides otherwise.

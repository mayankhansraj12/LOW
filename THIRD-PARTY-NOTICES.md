# Third-party notices

LOW is licensed under either [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE). It is
built with many crates from crates.io, each under its own licence; `cargo deny check`
(with [deny.toml](deny.toml)) checks that every one is permissive. This file lists what a
binary of LOW carries that is not code under those crates' usual MIT or Apache-2.0 terms,
and the crates that read attached files ([docs/attachments.md](docs/attachments.md)).

## The crates that read attached files

They run only in LOW's short-lived reader process.

| Crate | Version | Licence | Used for |
|---|---|---|---|
| [`image`](https://crates.io/crates/image) | 0.25.10 | MIT OR Apache-2.0 | Pictures: PNG, JPEG, GIF, WebP and BMP |
| [`pdf-extract`](https://crates.io/crates/pdf-extract) | 0.12.1 | MIT | A PDF's text |
| [`lopdf`](https://crates.io/crates/lopdf) | 0.42.0 | MIT | Reading PDFs (for `pdf-extract`) |
| [`zip`](https://crates.io/crates/zip) | 9.9.0 | MIT | Word, Excel and PowerPoint files |
| [`quick-xml`](https://crates.io/crates/quick-xml) | 0.42.0 (0.41.0 for `calamine`) | MIT | Word, Excel and PowerPoint files |
| [`calamine`](https://crates.io/crates/calamine) | 0.39.0 | MIT | Spreadsheets |
| [`hayro`](https://crates.io/crates/hayro) and its `hayro-*` crates | 0.9.0 | Apache-2.0 OR MIT | Drawing PDF pages as pictures, in builds with the `pdf-render` feature |

## Embedded in builds with `pdf-render`

`hayro` (through `hayro-interpret` 0.9.0 and `hayro-font` 0.5.0) embeds these files in the
binary.

### Substitute fonts for the 14 standard PDF fonts

`FoxitDingbats`, `FoxitFixed` (regular, bold, italic, bold italic), `FoxitSans` (regular,
bold, italic, bold italic), `FoxitSerif` (regular, bold, italic, bold italic) and
`FoxitSymbol`, extracted from PDFium. Original code copyright 2014 Foxit Software Inc.,
under PDFium's BSD-style licence:

```
Copyright 2014 PDFium Authors. All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

   * Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
   * Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following disclaimer
in the documentation and/or other materials provided with the
distribution.
   * Neither the name of Google Inc. nor the names of its
contributors may be used to endorse or promote products derived from
this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### Colour profiles

- `CGATS001Compat-v2-micro.icc`, a CMYK profile from
  [Compact-ICC-Profiles](https://github.com/saucecontrol/Compact-ICC-Profiles), and
- `LAB.icc`, generated with LCMS2,

both dedicated to the public domain under
[CC0 1.0 Universal](https://creativecommons.org/publicdomain/zero/1.0/).

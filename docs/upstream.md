# Upstream reuse register

Every piece of code, data or fixture reused from another project gets an entry here **before** it is ported or added as a dependency. Fill in each field:

- **URL**
- **Revision:** the exact commit or tag
- **Licence:** the SPDX identifier, plus any file-level differences
- **What:** the exact modules, functions, tests or data used
- **Decision:** dependency, port, reference only, or rejected
- **Notices:** the copyright and licence notices retained, and where they are kept
- **Verification:** how its behaviour was checked independently for the applicable tax year
- **Limitations:** known gaps or assumptions

Upstream behaviour is never treated as legal ground truth. Third-party notices are kept, and fixes go back upstream where practical.

## Cabin typeface

- **URL:** https://github.com/google/fonts/tree/main/ofl/cabin (built from https://github.com/googlefonts/Cabin, a fork of https://github.com/impallari/Cabin, at `70efa8c3179359cc50b01ca184fec8a694156140`, Cabin 3.001)
- **Revision:** google/fonts `8cbed67cdb7cc5efefd2bda6006f8416d9167191`, retrieved 2026-12-02
- **Licence:** OFL-1.1, no Reserved Font Name. Copyright 2018 The Cabin Project Authors.
- **What:** the two variable fonts (axes `wght` 400–700 and `wdth` 75–100) and their `OFL.txt` and `FONTLOG.txt`, in `static/fonts/cabin/`
- **Decision:** dependency, shipped as an asset inside the binary. The UI font for every page.
- **Notices:** `static/fonts/cabin/OFL.txt` and `FONTLOG.txt`, unchanged and served next to the fonts
- **Verification:** each TTF was re-encoded to WOFF2 with `woff2_compress` from google/woff2 1.0.2. The re-encoding compresses the font data and changes nothing else; running it twice gives identical output.
- **Limitations:** Latin script only. Other scripts will need further, separately licensed fonts.

| File | SHA-256 |
|---|---|
| upstream `Cabin[wdth,wght].ttf` | `a16576e6cec01cf994c46838ed1c17ffdb62cf6da8430edfbcb011f57dd62457` |
| upstream `Cabin-Italic[wdth,wght].ttf` | `f033cc4391bdcbb674169c997e3cafbf3417b1fd790a1d9bd31eafa0ca8afea4` |
| `Cabin-Variable.woff2` | `d53bccac71887c3b15b9309f734cdaffde9fed6a6c8c7be005fb926df899c5bb` |
| `Cabin-Italic-Variable.woff2` | `9e7480765abcc245d8af786099ac81bfc2bd99e499a982bb343ec3fcb2587b05` |
| `OFL.txt` | `965bf33673aec648a3b399185639e502b58e52693d004fc03f6bbdf21b1a0094` |
| `FONTLOG.txt` | `f28951e37fbc1aa5ee025f42d915e877e3335e5ff95d5793225e716ffa4f4bbe` |

## Reading ODS files

Reading LibreOffice Calc files needs two things: unpacking `content.xml` from the ZIP archive an ODS file is, and reading that XML. Amounts must be read exactly from the cell's stored decimal text, never through floating point.

- **calamine** (https://github.com/tafia/calamine, MIT): **rejected.** It returns every number as `f64`, which the rule against floating-point money forbids for amounts, and converting back cannot tell `0.1` from `0.1000000000000000055`.
- **zip** (https://github.com/zip-rs/zip2, MIT): **rejected.** It reads one entry well, but brings writing, encryption and half a dozen compression methods, each more code an upload can reach, and has released a new major version about once a month. Reading one entry of a known archive takes about a hundred lines: `src/import/zip.rs`.

### miniz_oxide

- **URL:** https://github.com/Frommi/miniz_oxide
- **Revision:** 0.9.1 from crates.io (with adler2 2.0.1, which it needs for zlib streams)
- **Licence:** MIT OR Zlib OR Apache-2.0
- **What:** `inflate::decompress_to_vec_with_limit`, raw deflate decompression into a buffer of at most the given size; the tests also use `deflate::compress_to_vec` to build archives
- **Decision:** dependency, without default features except `with-alloc`
- **Notices:** none to keep in this repository; the crate's licence travels with its source
- **Verification:** `src/import/zip.rs` tests round trips through it and that output stops at the limit for an entry that understates its size
- **Limitations:** decompresses in one go, so an entry is held in memory whole, up to the cap it is read with

### quick-xml

- **URL:** https://github.com/tafia/quick-xml
- **Revision:** 0.42.0 from crates.io
- **Licence:** MIT
- **What:** the pull reader `Reader::from_str` and its events, to read `content.xml` of an ODS file in `src/import/ods.rs`
- **Decision:** dependency, without default features
- **Notices:** none to keep in this repository; the crate's licence travels with its source
- **Verification:** tests in `src/import/ods.rs` read a file written by LibreOffice 25.2 and compare it with LibreOffice's own CSV export; hostile XML (DOCTYPE, unknown entities, mismatched tags, deep nesting) is refused
- **Limitations:** it reports a DOCTYPE without processing it, so refusing documents that have one is up to the caller, as is bounding the element depth; elements are matched by their usual prefixes (`table:`, `office:`, `text:`), which every spreadsheet program writes, not by namespace

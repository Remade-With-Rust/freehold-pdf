[![license](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![release](https://img.shields.io/github/v/tag/Remade-With-Rust/freehold-pdf)](https://github.com/Remade-With-Rust/freehold-pdf/tags)
[![pure Rust](https://img.shields.io/badge/pure-Rust-b7410e.svg)](#release-status)
[![remade with rust](https://img.shields.io/badge/remade--with--rust-portfolio-orange.svg)](https://github.com/remade-with-rust)

### In The Wild
> [MATA Network](https://mata.network) ships Freehold PDF as part of its default creative toolkit, providing sovereign resources in a distributed cloud.

Freehold tools run locally and keep files on the user's machine: no account and no upload. Freehold PDF runs as a desktop app, and an agent can drive it over its CLI and its MCP server.

MATA builds Freehold into its tooling. **Download:** Windows and Apple silicon Mac builds, with SHA-256 checksums, are on [mata.network/freehold/pdf/](https://mata.network/freehold/pdf/) and on this repo's [Releases](https://github.com/Remade-With-Rust/freehold-pdf/releases) page.

# Freehold PDF

## PDF editing, OCR and redaction.

Freehold PDF edits, optimises and redacts PDF files and runs OCR on scans. It is written in pure Rust. It reads and saves PDF.

## On Remade With Rust crates

Round -4 moved the decoders PDF uses outside its renderer (OCR input, Optimize, Redact, Create's image export). Rendered pages are unchanged: the renderer keeps its own vendored decoders. Every image went through `ImageBudget::decode`, old build against new. **The trade-offs are in the table too.**

| component | replaced | gated on | result | trade-off |
|---|---|---|---|---|
| `rusty_tiff` 0.1.9 (CCITT decode, Group 4 encode) | hayro-ccitt, fax | 11 CCITT images: a real scanned certificate, a real scanned book, pdf.js and hayro test files | 11/11 byte-identical | data marked `/EndOfLine` with no code before its first row: rusty_tiff alone returns nothing, so PDF reads it without codes, as before |
| `rusty_jbig2` 0.1.1 | vendored hayro-jbig2 | 210 JBIG2 images, including a 198-page real scan | 209/210 identical; the other, a stream with a file header, now decodes (it was refused); total decode 7.4 s old, 1.2 s new (one run, machine busy) | **the work allowance now over-charges**: rusty_jbig2 can't report the work it spent, so each image is charged `min(left, 8 × pixels + 4 Mi)` and a page needing more is refused as damaged. An empty extension segment is refused (T.88 gives it a 4-byte type) |
| `rusty_jpeg` 0.4.14 | zune-jpeg (direct uses) | 176 decodes of JPEGs in real PDFs (scans, a deck, a cookbook) | the same accept or refuse in every case; 0.007 % of samples differ by more than 2, at most 11 | no CMYK, YCCK or damaged JPEG was in the corpus; those paths are covered only by the crate tests |

## Release status

- **Alpha:** expect rough edges and keep copies of important files. Release builds are not code-signed yet, so Windows SmartScreen and macOS Gatekeeper warn on first launch.
- **Permissive licence:** MIT OR Apache-2.0.
- **Pure Rust:** the app, its CLI and every house crate in the table are written in Rust.
- **Signed releases:** every release is a signed `freehold-pdf-*` tag. This one is `freehold-pdf-v0.18.2-4`.
- **Built and tested:** `build-freehold -Test` on the tag's commit: 6,526 passed, 1 failed, 16 ignored. The failure is an Arabic UI-label test that needs `CRAFT_I18N_DIR`; it fails the same way on the previous house commit.
- **Binary scan:** `scan-binary` found no third-party brand names or links in either program.
- **Supply chain:** `cargo audit` (release checks of an earlier round): 865 crates, 0 vulnerabilities, 8 allowed warnings. `cargo deny` advisories, licences and sources: ok.
- **Gated before it moved:** before each crate move, the old build and the new one ran side by side on the same files. Anything the new crate lost is in the table above, with the fallback that was kept or the reason none was.

## Drive it from an agent

Every Freehold CLI has the same shape:

```sh
freehold-pdf-cli commands [FILTER]            # every command, its id and its parameters
freehold-pdf-cli describe <command-id>        # one command's full parameter schema
freehold-pdf-cli run --in scan.pdf --cmd '<command-id>={...}'
freehold-pdf-cli script steps.jsonl --in scan.pdf --save scan.pdf
freehold-pdf-cli mcp                          # MCP server on stdio, headless
```

Commands are the API: the menu items are thin wrappers over the same command ids. Read `commands` first rather than guessing ids. A headless session's work is lost when the process exits unless you save.

**MCP.** `freehold-pdf-cli mcp` serves PDF's commands on stdio only. The app's control channel starts differently from the other tools: `--control FILE` writes the process id, port and token to that file (use a folder only the user can write) and listens on `127.0.0.1` only. Scripts in a PDF stay off until a person turns them on. Check `freehold-pdf-cli mcp --help` for file-access roots.

## Build from a tag

Build from the latest `freehold-*` tag. Its `Cargo.toml` takes the craft-libs crates from folders beside it (the `[patch."https://github.com/storytold/craft-libs"]` section, and `[patch.crates-io]` for vendored crates): `../craft-libs-787a7a0` (tag `freehold-craft-libs-787a7a0-1`). Each is a tag of [freehold-craft-libs](https://github.com/Remade-With-Rust/freehold-craft-libs); check them out beside the tool before you build.

```sh
git clone https://github.com/Remade-With-Rust/freehold-pdf
git -C freehold-pdf checkout freehold-pdf-v0.18.2-4
git clone https://github.com/Remade-With-Rust/freehold-craft-libs craft-libs-787a7a0
git -C craft-libs-787a7a0 checkout freehold-craft-libs-787a7a0-1
cd freehold-pdf
cargo build --release --locked
```

Official releases also set the optional `CRAFT_FONTS_DIR` build input to a craft-fonts checkout; NOTICE lists the fonts that embeds. LICENSE-MIT, LICENSE-APACHE and NOTICE are on the tag.

## The Remade With Rust ecosystem

<!-- ORG BOILERPLATE — keep identical across repos -->

**Remade With Rust** is an initiative by **[Mata Network](https://www.mata.network/)**
to rebuild essential C and C++ tools in Rust — for the memory safety, the
predictable performance, and the freedom of a permissive license. Each project
keeps the wire protocols and file formats people already use, in Rust code
you can depend on.

We build the core in the open, test it against real files, and open-source it
so the community can extend it. No copyleft. No surprises. Just the tools we rely on, made faster and
safer.

| Project | What it is |
|---|---|
| 🎬 **[remade_ffmpeg_rs](https://github.com/Remade-With-Rust/remade_ffmpeg_rs)** | **Our FFmpeg alternative.** Drop-in `ffmpeg` and `ffprobe` binaries — demux → decode → filter → encode → mux, rebuilt as composable Rust crates with **zero GPL/LGPL**. Apache-2.0. `rusty_h264` is its H.264 codec. |
| 🧠 **[FFAI](https://github.com/Remade-With-Rust/FFAI)** | **Our sister project: media *for* AI.** "The AI media toolkit, remade with rust." Embedded ASR + TTS (**Mercury**), OCR (**Carmenta**) and vision-language captioning (**Argus**) behind an ffmpeg-style, swap-by-name architecture — no Python, no CUDA. MIT OR Apache-2.0. |
| 🌐 **[Mata Network](https://www.mata.network/)** | **The home page.** *"Stop sacrificing your privacy for convenience."* Sovereign, self-hostable privacy infrastructure — wallet & identity, password manager, contact manager, and a browser extension that stops information leaking as you browse. Remade With Rust is its open-source arm. |

→ All projects: **[github.com/Remade-With-Rust](https://github.com/Remade-With-Rust)**

<!-- /ORG BOILERPLATE -->

## License

MIT OR Apache-2.0, at your option ([LICENSE-MIT](https://github.com/Remade-With-Rust/freehold-pdf/blob/freehold-pdf-v0.18.2-4/LICENSE-MIT), [LICENSE-APACHE](https://github.com/Remade-With-Rust/freehold-pdf/blob/freehold-pdf-v0.18.2-4/LICENSE-APACHE)).

Copyright notices for all code in this app, including code it builds on, are kept unchanged in the licence files and [NOTICE](https://github.com/Remade-With-Rust/freehold-pdf/blob/freehold-pdf-v0.18.2-4/NOTICE) on every release tag. Other projects' names and logos were removed from this build.

Third-party material bundled with the program is listed in [NOTICE](NOTICE), with the per-item list in ATTRIBUTION.md. The licence files are on the tag.

## About Mata Network

Freehold PDF is part of the [remade-with-rust](https://github.com/remade-with-rust)
portfolio from [Mata Network](https://www.mata.network/): the default creative
toolkit for MATA's sovereign, distributed cloud.

# xim-ctext (qcode patch)

Upstream: [`xim-ctext` 0.5.1](https://crates.io/crates/xim-ctext/0.5.1), MIT,
sources from <https://github.com/Riey/xim-rs>. Only `Cargo.toml` and
`src/lib.rs` are local; `src/lib.rs` is upstream 0.5.1 with **two lines changed**.

## Why it is still vendored

`zed-xim` (pulled in by the GPUI Linux backend) decodes every XIM preedit and
commit string with

```rust
xim_ctext::compound_text_to_utf8(&preedit_string).expect("Encoding Error")
```

That `.expect()` is `zed-xim-0.4.0-zed/src/client.rs:144` (and `:190`, `:237` —
also `:237:67` in the original report), and it runs on the event loop, so one
`Err` is one dead window.

### The 0.3.0 crash is gone upstream

Upstream 0.3.0 only understood UTF-8 (`ESC % G`) and ISO-2022-JP, so
`LANG=zh_CN.UTF-8` with IBus/fcitx — where Xlib's UTF-8 → COMPOUND_TEXT
conversion emits `ESC $ ( A` + 7-bit GB 2312 — panicked as soon as a pinyin
preedit appeared:

```
thread 'main' panicked at zed-xim-0.4.0-zed/src/client.rs:237:67:
Encoding Error: UnsupportedEncoding
```

0.5.0/0.5.1 fix exactly that: GL and GR are now tracked separately, and GB 2312,
JIS X 0208/0212, KS C 5601, JIS X 0201 Katakana and ISO 8859-1…16 (1, 2, 3, 4,
5, 6, 7, 8, 10, 13, 14, 15, 16) are all decoded. The byte strings from ADR-0051
decode correctly with no patch at all.

### What still needs patching: it is not a total function

0.5.1 documents two `Err` cases **as contract**, so they are not going to be
"fixed" upstream:

```
/// # Errors
/// - `DecodeError::Utf8Error` if a UTF-8 segment is not valid UTF-8.
/// - `DecodeError::InvalidEncoding` if an unknown multibyte set is
///   designated to GL.
```

Run against the exhaustive 1–4 byte corpus below, 0.5.1 returns `Err` on 6 of
4864 inputs (every `ESC $ (` followed by a missing or invalid designator) and on
any malformed `ESC % G` segment. Either one is a panic inside `zed-xim`.

So the patch makes those two sites lossy and keeps the `Result` signature:

| site | upstream | here |
| --- | --- | --- |
| `ESC % G` … with invalid UTF-8 | `Err(Utf8Error)` | bytes decoded lossily (U+FFFD) |
| `ESC $ ( X` unknown multibyte set | `Err(InvalidEncoding)` | bytes kept as ISO-8859-1 |

Everything else is upstream verbatim. The fork's old hand-rolled 0.3.0-era
decoder is gone.

### Why the version says `0.3.0`

`zed-xim 0.4.0-zed` — the only `zed-xim` on crates.io — declares

```toml
[dependencies.xim-ctext]
version = "0.3.0"        # = ^0.3.0 = >=0.3.0, <0.4.0
```

A `[patch.crates-io]` entry outside that range is **silently ignored**: cargo
prints `patch ... was not used in the crate graph` at warn level, the build
succeeds, and the GUI is back to crashing. Re-badging the patched 0.5.1 source
as `0.3.0` is what keeps the substitution actually happening; the
`xim-ctext patch is in effect` step in `.github/workflows/ci.yml` (Linux) is what
turns a silent fallback into a red run.

The version number is therefore a deliberate lie. If `zed-xim` ever publishes a
release requiring `>= 0.4`, drop the re-badge first — it is the only reason for
it.

## Known differences from the old 0.3.0-era fork

Both are cosmetic, neither returns `Err`:

- `ESC % G` + truncated UTF-8 (`\x1b%G\xe4\xbd`): old fork gave `ä½`, 0.5.1
  gives `\u{fffd}`.
- `ESC % / I` (ISO 10646 designation): old fork dropped the escape bytes, 0.5.1
  falls through to the catch-all arm and keeps `%/I` as text. Matches what
  libX11 leaves behind.

## Tests

The crate is a workspace member, so `cargo test --workspace` runs it. Upstream's
18 cases come along; qcode adds two:

- `qcode_adr_0051_xlib_bytes` — the four real `Xutf8TextListToTextProperty`
  outputs ADR-0051 recorded, pinned as regression.
- `qcode_never_fails` — enumerates every 1–4 byte sequence containing `ESC`
  (4864 inputs) and asserts none returns `Err`. **This is the contract**; if it
  goes red, the patch was lost or dropped, and the GUI will panic on some
  preedit.

## Updating

```bash
curl -sL -o /tmp/xim-ctext.crate \
  https://static.crates.io/crates/xim-ctext/xim-ctext-<version>.crate
tar xzf /tmp/xim-ctext.crate -C /tmp
```

Re-apply the two lossy sites (grep `return Err` in the new `src/lib.rs`), carry
over the two `qcode_*` tests, and add `[[bin]]`-free metadata as above. Then:

```bash
cargo test -p xim-ctext
cargo tree -e normal -p qcode-gui -i xim-ctext --target x86_64-unknown-linux-gnu
```

The second must print `vendor/xim-ctext`; if it prints a registry 0.3.0 the
version got re-badged wrong and the patch is being ignored.

If `zed-xim` ever loosens its requirement and stops `.expect()`-ing, delete this
directory, the `[patch.crates-io]` entry and the `vendor/xim-ctext` workspace
member, then re-run `cargo test --workspace`.

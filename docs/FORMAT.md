# Format Specification (Authoritative)

**English** | [简体中文](FORMAT.zh-CN.md)

This file is the sole authoritative definition of the QPK archive format. All byte layouts, enum values, and semantics are fixed here; other documents defer to this one when citing the format. All multi-byte integer fields are **little-endian**.

## 1. The two containers and their layering

| Container | Magic (8 bytes) | Role |
|---|---|---|
| QPK2 | `QPK2 00 00 00 00` | The published outer archive, assembled by the Python wrapper |
| QPK1 | `QPK1 00 00 00 00` | The inner archive used by the Rust core, carrier of the daily-bar main stream |

Both share the prefix `magic | raw_len(u32) | meta_len(u32) | meta_c`. They differ in the middle/tail: QPK2 places the daily main stream after the metadata, followed by "side-codec + compressed side table + CRC32"; QPK1 places the raw side blob after the metadata, then the daily main stream, and carries no side-codec byte.

At pack time the Rust core produces a QPK1 temporary archive; Python extracts `raw_len`, `meta_len`, `meta_c`, and the arith main stream, discards the core's default side blob, substitutes the semantically packed side table, and writes the final archive in QPK2 layout. At unpack time Python reassembles a QPK1 kernel with `side_len = 0` and hands it to the Rust decoder.

## 2. QPK2 outer byte layout

| Order | Field | Type | Size | Description |
|---|---|---|---|---|
| 1 | magic | bytes | 8 | `QPK2 00 00 00 00` |
| 2 | raw_len | u32 | 4 | Uncompressed size of the metadata |
| 3 | meta_len | u32 | 4 | Size of the compressed metadata `meta_c` |
| 4 | meta_c | bytes | meta_len | Metadata compressed by the GenCtx generic model |
| 5 | arith_len | u64 | 8 | Size of the daily main stream `arith` |
| 6 | arith | bytes | arith_len | Daily range-coded bitstream |
| 7 | codec | u8 | 1 | Side-table codec enum, see section 4 |
| 8 | side_len | u64 | 8 | Size of the compressed side table `side_c` |
| 9 | side_c | bytes | side_len | The compressed QPS1 side table |
| 10 | crc32 | u32 | 4 | CRC32 (standard zlib) over all bytes of fields 1–9 |

The reader follows the same order: slice out `body` using the lengths of fields 1-9, verify that the CRC32 of `body` equals field 10, and only then parse. No bytes may follow `side_c`. When `codec` is `SIDE_PPMD` the side blob is decompressed with PPMd (order 16, 1 GiB memory); otherwise LZMA is used, yielding the QPS1 side-table blob.

## 3. QPK1 kernel byte layout

Written by the Rust core on encode and read on decode:

| Order | Field | Type | Size | Description |
|---|---|---|---|---|
| 1 | magic | bytes | 8 | `QPK1 00 00 00 00` |
| 2 | raw_len | u32 | 4 | Uncompressed size of the metadata |
| 3 | meta_clen | u32 | 4 | Size of the compressed metadata `meta_c` |
| 4 | meta_c | bytes | meta_clen | Metadata compressed by the GenCtx generic model |
| 5 | side_len | u64 | 8 | Size of the raw side blob |
| 6 | side_blob | bytes | side_len | Concatenated raw side files (length 0 during Python orchestration) |
| 7 | arith_len | u64 | 8 | Size of the daily main stream |
| 8 | arith | bytes | arith_len | Daily range-coded bitstream |

### Raw metadata structure (before compression)

`meta_c` is the GenCtx compression of the following byte stream:

| Order | Field | Type | Description |
|---|---|---|---|
| 1 | nd | u32 | Number of daily files |
| 2 | per daily file | - | `name_len(u16) + name + ne(u16) + ne x (row:u32 + line_len:u16 + line)` |
| 3 | ncal | u32 | Number of trading-calendar days |
| 4 | calendar | u32[ncal] | Date ordinal keys |
| 5 | header_len | u16 | Header size in bytes |
| 6 | header | bytes | The 14-column header |
| 7 | ns | u32 | Number of side files |
| 8 | per side file | - | `name_len(u16) + name + len(u64)` |

The `ne` groups per daily file form the "verbatim exception channel": row numbers plus the original bytes of whole rows; the decoder overwrites the reconstructed result at those rows, which is what makes anomalous rows byte-identical.

## 4. Side-table codec enum (the QPK2 `codec` byte)

| Value | Name | Side content | Backend |
|---|---|---|---|
| 1 | `SIDE_RAW` | Raw side blob, no semantic column encoding | LZMA (pb0, lc4, preset 9e) |
| 2 | `SIDE_SEM` | QPS1 blob after semantic column encoding | LZMA (pb0, lc4, preset 9e) |
| 3 | `SIDE_PPMD` | QPS1 blob after semantic column encoding | PPMd (max_order 16, mem 1 GiB) |

All three candidates are produced at pack time and the smallest compressed result wins.

## 5. QPS1 side-table structure and marker semantics

QPS1 is the container that feeds the backend when `codec` is `SIDE_SEM` or `SIDE_PPMD`:

| Order | Field | Type | Description |
|---|---|---|---|
| 1 | magic | bytes | `QPS1` |
| 2 | count | u32 | Number of side files |
| 3 | per file | - | `name_len(u16) + name(utf-8) + marker(u8) + payload` |

### File-level markers

| marker | Meaning | Payload |
|---|---|---|
| 0 | Raw byte file | `len(u32) + data(len)` |
| 1 | Semantically encoded CSV | The `enc_csv` byte stream |

Semantic encoding is attempted only for names ending in `.csv` whose size exceeds 64 bytes; the encoded payload must round-trip byte-identically or the entry falls back to marker 0.

### Column kinds (inside `enc_csv`)

The `enc_csv` stream starts with a 1-byte flags field (bit 0: trailing newline present, bit 1: CRLF line endings), followed by the column count, header, and row count, then one block per column:

| kind | Column type | Extra params | Value encoding |
|---|---|---|---|
| 0 | Constant or empty column | `len(varint) + bytes` | No per-row values; the whole column takes the given byte string |
| 1 | Integer column | none | Null bitmap + zigzag varint deltas (previous value starts at 0) |
| 2 | Fixed-point column | `d(u8) + g(u8)` | Strip trailing zeros by `10^g`, zigzag varint deltas; decoder rescales and formats with `d` decimals |
| 3 | Date column | none | Days since 1970-01-01, zigzag varint deltas, rendered back as `YYYY-MM-DD` |
| 4 | Raw column | none | Per cell: `len(varint) + bytes` |

Integer, fixed-point, and date columns write a 1-byte "has nulls" flag before the deltas; when set, a `(n+7)/8`-byte null bitmap follows.

### The adjust-derived market segment (ADJ2)

The side-entry set may contain one virtual entry `股市/adjust/.derived` (marker 0, payload = an ADJ2 market segment; `股市` is a literal directory name in the layout). The `adjust/adj_<code>.csv` files it covers no longer appear individually in the side table; at unpack time the decoder rebuilds them from the per-file metadata table and writes them back under `股市/adjust/`. Segment structure (multi-byte integers are zigzag varints):

| Order | Field | Type | Description |
|---|---|---|---|
| 1 | magic | bytes[4] | `ADJ2` |
| 2 | n_files | varint | Files covered by the segment |
| 3 | file metadata x n_files | - | `len(code) + code + flags + n_expl + n_out + anchor + k_back` |
| 4 | five streams x 5 | - | Each: `len(comp) + comp`, where `comp` is raw LZMA1 (preset 9e) |

- `code`: ASCII security code (e.g. `sh600000`).
- `flags`: `(n_der << 2) | trailing | (crlf << 1)`; `n_der` is the derived-row count, `trailing` marks files ending with a line terminator, `crlf` marks CRLF line endings.
- `n_expl` / `n_out`: in-calendar non-derived rows / out-of-calendar rows; total rows = their sum plus `n_der`.
- `anchor` / `k_back`: the first and last derived-row `back` values (scaled by 1e-6, as integers).
- The five streams are dates / kinds / backs / fores / adjfs, concatenated per the metadata order, rows in ascending date order within each file:
  - dates: zigzag varint deltas of the date (yyyymmdd); absolute for the first row of each file;
  - kinds: 1 byte per row; low 2 bits = sel (0: adjustFactor == back, 1: == fore, 2: explicit), bit 2 = derived flag;
  - backs: derived rows store `back - chained prediction`; other rows store the delta to the previous row's back;
  - fores: `fore - round_half_up(back * 1e6 / k_back)`;
  - adjfs: only rows with sel == 2 store the delta to the previous adjustFactor.

The derived-row set is computed independently by the decoder: read the plain daily file; rows whose `preclose != previous close` are derived rows; the chained prediction is `round_half_up(anchor_{t-1} * prev_close / preclose)`. The segment carries no daily data, so decoding adjust requires the daily plaintext to be decoded first.

## 6. Daily main stream: transforms and models

The range coder encodes the daily stream column by column with adaptive Bit/Sym models. Per-column transforms and contexts (measured costs live in `BENCHMARKS.md`):

| Column | Transform | Context |
|---|---|---|
| `date` | First day + inter-day gaps | previous gap |
| `ts/isST` | bit model | previous two values |
| `preclose` | absolute first row; then `pc - prev close` | - |
| `close` | first row `c - pc`; then `c - prev close`; limit rows resolved by the limit channel | (prev abs-delta bucket, price level, prev amplitude bucket) |
| `open` | `o - preclose` | (prev abs-delta bucket, price level, prev amplitude bucket) |
| `high` | `h - max(o,c)` (>=0) | (prev abs-delta bucket, price level, body bucket, prev amplitude bucket) |
| `low` | `min(o,c) - l` (>=0) | same as high |
| `volume` | zero flag (prev rem==0, year) + nonzero rem sign (ctx = prev rem) + `q=v/100` bucket/mantissa | q bucket = prev magnitude x prev-2 magnitude / 8 x current amplitude bucket |
| `amount` | zero flag (prev rem==0, year) + nonzero rem sign (ctx = prev rem) + `q=a/100` residual | dimension bucket (v*(h-l)) x prev residual |
| `turn` | capital segments S (snapped to powers of ten + zero-count k) + `round_g(v*10^8/S)` residual | previous residual magnitude |
| `pctChg` | dual zero-bit pipeline (4-decimal exact rational / f32 pipeline; flags = prev two flags x year; otherwise residual) | flag context + residual buckets |
| segments/exceptions | segments store powers of ten; exception rows verbatim | - |
| missing-value flags | bit model | trade status, amount, turnover, etc. |
| row count | variable-length unsigned integer | single global model |

Sym priors shrink to each column's actual alphabet (close 18, open 18, high/low 16, volume 33, segstart 32, etc.). The `amount` predictor is `(15h + 16l + 5c - 3o - pc)/32`.

## 7. Bitstream invariants and frozen parameters

The following parameters are compiled-in constants; **changing any of them changes the bitstream**:

| Constant | Value | Meaning |
|---|---|---|
| shift | 5 | range/amount scaling shift |
| limit | 32768 | Sym cap |
| padapt | 2 | adaptive prediction parameter |
| amt_off | 20 | amount dimension shift |
| amt_pred | 1 (mid_w32) | amount predictor selection |
| sign_ctx | 0 | sign-context selection |
| vol_ctx | 1 | volume context selection |
| ctx2 | 4 | extended context dimension |
| GEN_BITS | 22 | metadata generic-model table width |
| CUT_INDEX_KEY | 20200824 | ChiNext limit-ratio cutoff date |

Archive magics (QPK1/QPK2/QPS1/ADJ2), normalization thresholds, the range-coder domain, model dimensions, the limit-price rules, and the pct floating-point pipeline are all part of the bitstream contract: comments may be added, values must not change.

## 8. Decoder hardening limits

The decoder treats archives as untrusted input and validates bounds before allocating; legitimate archives sit far below these limits and behave identically:

| Guard | Limit / rule |
|---|---|
| Metadata raw length `raw_len` | <= 64 MiB |
| Decoded rows per file | <= 1,000,000 |
| Decoded segments per file | <= 1,000,000 |
| Metadata count preallocation | capped by `raw_len`; raw counts are not trusted |
| Entry names (daily / side) | reject empty components, `.`, `..`, absolute paths, and `:` (drive) components; writes outside the output directory are forbidden |
| Outer layout | no bytes may follow `side_c` |

## 9. Version compatibility matrix

| Version | Format-relevant changes | Compatibility impact |
|---|---|---|
| 1.0.0 | First public release: QPK2 with a trailing CRC32; QPK1/QPS1/ADJ2 as above | - |

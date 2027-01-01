# Architecture Overview

**English** | [简体中文](ARCHITECTURE.zh-CN.md)

This file describes the overall structure of the encoder, the semantic relations that determine the compression ratio, and the decoder hardening. The byte-level format contract lives in [FORMAT.md](FORMAT.md); benchmarks and reproduction steps in [BENCHMARKS.md](BENCHMARKS.md).

## 1. Overall structure

The encoder has two layers: a Rust core and a Python wrapper.

- **Rust core**: a single adaptive range coder (LZMA-style 32-bit range) with two adaptive model families, Bit and Sym. Sym caps at 32768; Bit learns at 1/32. Within a bucket, only the first two bits use adaptive bit models; the remaining bits pass through at fixed probability. The core performs per-column transforms, context modeling, segment-table construction, and main-stream output for the daily data.
- **Python wrapper**: directory enumeration, daily-bar gunzip, side-table semantic packing, adjust-table derivation, backend selection between LZMA (pb0, lc4, preset 9e) and PPMd (order 16, 1 GiB memory) by compressed size, container assembly, and content verification.

The product is a single self-describing archive: daily main stream + semantic side table + metadata + CRC32. Decoding is a sequential whole-archive process; there is no random access or block index.

## 2. Structural invariants the design relies on

The domain engine rests on stable regularities of the daily-bar data, all verified by encode/decode round-trips:

- A fixed 14-column header; the `code` column is derived from the file name (`d_sh600000.csv` -> `sh.600000`) at zero cost.
- The five price columns and `amount` sit on a 0.01-yuan grid, rendered as fixed 4-decimal text whose last two digits are always zero; `turn` and `pctChg` use exactly 6 decimals.
- `low <= min(open,close) <= max(open,close) <= high`; `preclose` equals the previous row's `close` for the overwhelming majority of rows, and any exception is an ex-dividend day.
- `adjustflag` is always `3`; `tradestatus` and `isST` belong to {0,1}.
- On limit days, close equals the reference price derived from the board rules and the ST state.
- Turnover is determined by volume and a piecewise-constant float capital; the adjustment-factor chain follows ex-dividend jumps.

When any invariant breaks, the affected column falls back to generic residual encoding and losslessness is unaffected — the fallback path is part of the design, not error handling.

## 3. The semantic relations that set the compression ratio

### 1. Turnover is derivable from volume

`turnover` (in 1e-6 percent units) satisfies `turnover ≈ round_g(volume × 10^8 / float capital S)`, where S is piecewise constant and the granularity `g` (1 or 100) is inferred from whether the result is a multiple of 100. The encoder identifies S segments by interval intersection: each row yields a rational interval for `v/t`; segments split where the intersection breaks. Within a feasible interval the chosen S is the most "round" value divisible by `10^k` closest to the previous segment. The decoder needs only the segment table to reproduce the predictor exactly; the stream carries just residuals and segment parameters.

### 2. pctChg is a derived column

The change percentage is not independent noise; it is generated from `(close, preclose)` by one of two deterministic rounding pipelines:

| Pipeline | Rule |
|---|---|
| 4-decimal pipeline | percent to 4 decimals, reproduced exactly by `round_half_up((c−pc)×1e6/pc) × 100` |
| f32 pipeline | `f32(c/100)`, `f32(pc/100)`, difference quotient times 100, `round_half_up(×1e6)` — reproducing the data source's floating-point behavior |

Encoding tries the 4-decimal pipeline first, then the f32 pipeline, and falls back to a bucket-context residual otherwise. The pipeline flag itself is modeled with a bit model over `(previous two flags, year)`; year-to-year pipeline switching is a signal in its own right.

### 3. The whole adjust table is derivable from daily data

The adjustment-factor sequence carries no market randomness of its own:

- Rows where `preclose != previous close` are ex-dividend days; the ratio is `ratios[date] = prev close / preclose`.
- The backward factor satisfies `back_t = round_half_up(back_{t-1} × ratios[t])`, rebuilt row by row; only residuals enter the stream. The forward factor follows `fore_t = round_half_up(back_t / k_back)` with `k_back` the last derived row's back.
- Non-derived and out-of-calendar rows are delta-coded against the previous row; when `adjustFactor` equals back or fore, a 2-bit flag (sel) replaces the value.

The market-wide derivation is stored as a single virtual side entry `股市/adjust/.derived`, with five homogeneous streams (date deltas / row kinds / back residuals / fore residuals / adjf deltas) each compressed with raw LZMA1. After encoding, every piece is immediately re-decoded from its own stream slices and compared against the source; any mismatch rolls the whole segment back. Implementation: `qpk/adjust_derived.py`; byte layout: [FORMAT.md](FORMAT.md), section 5.

For performance the daily plaintext is never parsed in full: `_daily_info` scans line prefixes and only extracts close/preclose for rows whose date is in the adjust-date set (plus their predecessors); all other lines are neither parsed nor validated. Both sides share this function, which is what keeps derived-row detection consistent.

### 4. The limit-price channel

The board is determined from the code prefix (main board 10%, ST 5%, STAR 20%, ChiNext 20%/10% split at 2020-08-24, BSE 30%) and the reference price is computed by `round_half_up` from the previous close, producing a `none/up/down` symbol stream. Hit rows skip the close delta entirely and pay only the symbol cost. Special cases outside the rules are absorbed naturally by the symbol-stream context.

## 4. Range coder and model design

- **Stream structure**: 15 streams (nrows/dates/segments/preclose/close/open/high/low/flags/volume/amount/turn/pctChg plus the bit streams) are interleaved per row; the call order is the bitstream contract.
- **Integer coding**: a variable-length integer first codes the length k, then the significant bits position by position; the low 2 bits are adaptive, higher bits pass through at fixed probability.
- **Contexts**: close/open/high/low residuals combine (previous magnitude bucket, price level, amplitude bucket); the volume quotient uses (previous magnitude, previous-2 magnitude, current amplitude bucket); the amount residual uses (dimension bucket, previous residual magnitude) with the OHLC-weighted `mid_w32` predictor.
- **Shrunk priors**: Sym priors shrink to each column's actual alphabet; unused symbols occupy no probability mass.

## 5. Decoder hardening

The decoder treats the archive as untrusted input: metadata raw length, per-file row and segment counts have hard caps checked before allocation; metadata counts are never used directly for preallocation; entry names rejecting `..`, drive letters, and absolute paths make writes outside the output directory impossible; the outer container is CRC-checked before parsing. All limits sit far above legitimate archive sizes — see [FORMAT.md](FORMAT.md), section 8.

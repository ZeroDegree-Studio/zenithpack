# Benchmarks and Numbers (Authoritative)

**English** | [简体中文](BENCHMARKS.zh-CN.md)

This file is the sole authority for all compression numbers. Every value is annotated with its scope: **measured** (run on datasets produced by this repository's tools), **estimated** (empirical entropy or offline calculation), **extrapolated** (scaled from samples). Release numbers are based on the synthetic dataset with reproduction commands below; historical values live only in [CHANGELOG.md](../CHANGELOG.md), versioned.

## 1. The synthetic dataset

`bench/synth.py` generates deterministic corpus aligned with the engine's semantic rules (identical bytes for identical parameters and seed):

| Parameter | Value |
|---|---|
| Command | `python bench/synth.py --out <dir> --stocks 1200 --seed 42` |
| Period | 2015-01-01 to 2024-12-31, 2,530 trading days (weekday approximation minus a fixed holiday set) |
| Size | 1,200 securities, 2,276,529 daily rows |
| Boards | SH/SZ main, ChiNext, STAR, BSE; codes unique |
| Structural features | ex-dividend-driven adjustment chains, dual-pipeline pctChg, capital-segment turnover, board limit prices with exact limit hits, suspension rows, verbatim exception rows, remainder skew |

Statistical characteristics follow publicly known market magnitudes. **Absolute ratios are not comparable across corpora**: the synthetic set contains no financial side tables, so when juxtaposed with any real dataset only the relative gains transfer, never the absolute sizes.

## 2. Results (measured)

Reproduce with `python bench/run_bench.py --src <synthetic dir> --work <output dir>`.

| Metric | Value |
|---|---|
| Source directory on disk (.csv.gz) | 75.21 MB |
| Extracted content (plain CSV) | 250.60 MB |
| **QPK2 archive** | **21.22 MB** (daily 21.06 + side 0.05 + metadata 0.11) |
| vs source directory on disk | 3.54 × |
| vs extracted content | 11.81 × |
| Adjust-table derivation coverage | 1,200 / 1,200 files |
| Time (compress / decompress / verify) | 9 s / 9 s / 1 s |
| Lossless verification | 2,402 files, SHA-256 identical |

## 3. Generic-compressor comparison (measured)

The same dataset, compressed per file by generic tools (`bench/compare_generic.py`). Generic compressors understand no column semantics; the gap is what domain modeling buys:

| Contender | Size | vs plain | Time | Scope |
|---|---|---|---|---|
| ZenithPack QPK2 | **21.22 MB** | **11.81 ×** | 9 s (compress) | measured |
| xz -9e (per file) | 59.25 MB | 4.23 × (archive is **2.79 × smaller**) | 121 s | measured |
| PPMd order-16 (per file) | 60.20 MB | 4.16 × (archive is **2.84 × smaller**) | 25 s | measured |

## 4. Negative results

Explored but not adopted; methods and numbers are kept to avoid re-treading:

| Hypothesis | Result | Conclusion | Scope |
|---|---|---|---|
| Block-parallel entropy coding (per-block model reset) | Stream growth K=2 +0.044, K=4 +0.109, K=8 +0.212, K=16 +0.376 MB; core encode time 18.9 -> 10.4 / 6.7 / 4.3 / 3.0 s | Not adopted: the size cost conflicts with the size-first principle; probe kept as `core/examples/chunk_probe.rs` | measured |
| CM logistic mixing (bit-model subset) | 7.561 -> 7.472 bits/row (−1.17%), extrapolated ≈ −0.18 MB; APM/SSE add nothing; decode bit-ops slow down | Not adopted: gain does not justify the engineering cost | measured (bit-model subset) + extrapolated |

## 5. Methodology

- Held-out evaluation: new channels are designed and tuned on a sample subset; final numbers always come from full runs, never mixed.
- The synthetic set exists for **reproducibility and regression protection**: any engine change that alters archive bytes or verification results shows up immediately in the benchmark output.
- Absolute numbers on real data depend on the corpus (side-table composition, history length, board mix); run the same toolchain on your own dataset for those.

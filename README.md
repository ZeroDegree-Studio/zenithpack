# ZenithPack

**English** | [简体中文](README.zh-CN.md)

**ZenithPack** is a lossless archiver for A-share market data directories. Daily bars are compressed by a Rust range coder with column-semantic transforms; side tables are semantic-encoded and packed with the best of LZMA/PPMd; and the entire adjustment-factor table is *derived* from daily data instead of being stored. The output is a single self-describing archive, and round-trips are verified byte-for-byte (SHA-256).

## Why it is not just another archiver

Generic compressors can only exploit byte-level redundancy. Real market data is full of **functional dependencies**: turnover ≈ volume ÷ float capital; the change percentage is generated from close and previous close by one of two deterministic rounding pipelines; the adjustment-factor chain follows ex-dividend price jumps; and limit-up/down closes equal rule-derived reference prices. ZenithPack builds these relations into the model — dependent columns cost close to nothing, the columns they depend on are reconstructed for free, and only the residuals are handed to the range coder. This is exactly why it beats 7-Zip/PPMd-class tools on this data by a wide margin, while on arbitrary files it gracefully degrades to a generic PPMd fallback — the domain model is the entire source of the advantage.

## Results

All numbers come from the synthetic-dataset benchmark shipped in this repository (structure aligned with real market behavior, reproducible with one command, see [docs/BENCHMARKS.md](docs/BENCHMARKS.md)):

| Metric | Value | Scope |
|---|---|---|
| Synthetic dataset | 1,200 securities × 10 years of daily bars + adjustment tables + reference tables, 2,276,529 rows | deterministic (seed 42) |
| Extracted content | 250.60 MB plain CSV | measured |
| Source on disk | 75.21 MB (`.csv.gz` containers) | measured |
| **QPK2 archive** | **21.22 MB** (3.54 × vs `.gz` on disk, 11.81 × vs plain) | measured |
| Derived adjustment tables | 1,200 / 1,200 files derived from daily data | measured |
| Time | 9 s compress / 9 s decompress / 1 s verify | measured |
| Lossless | 2,402 files, SHA-256 identical | measured |

Generic compressors on the same dataset, per-file ([docs/BENCHMARKS.md](docs/BENCHMARKS.md)): xz -9e → 59.25 MB (**2.79 × larger** than the archive), PPMd order-16 → 60.20 MB (**2.84 × larger**). The gap is what semantic modeling buys.

## Quick start

Requires Python 3.10+, a Rust toolchain, and `pyppmd`. Build the Rust core first:

```bash
cd core && cargo build --release
```

The following commands run from the repository root:

```bash
python -m qpk compress   <source dir>   <output.qpk>
python -m qpk decompress <archive.qpk>  <output dir> [--regzip]
python -m qpk verify     <source dir>   <extracted dir>
```

Generate the synthetic dataset and run the end-to-end benchmark:

```bash
python bench/synth.py    --out bench_data --stocks 200
python bench/run_bench.py --src bench_data --work bench_out
```

Verify an existing archive end-to-end (extract, then compare content):

```bash
python scripts/verify_release.py --archive <archive.qpk> --source <source dir>
```

## Input layout

Files are classified by path:

```
<source dir>/
  股市/
    daily/d_<code>.csv.gz        # daily bars, fixed 14-column header
    adjust/adj_<code>.csv.gz     # adjustment factors, derived from daily data
    <other reference tables>.csv.gz  # side tables, semantic column encoding
```

Anything under a `/daily/` path ending in `.csv.gz` is treated as daily data; everything else is a side table. Extraction reproduces the same layout. The byte-level format is specified in [docs/FORMAT.md](docs/FORMAT.md).

## Documentation

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — overall structure, semantic relations, decoder hardening
- [docs/FORMAT.md](docs/FORMAT.md) — the sole format authority: container layouts, bitstream invariants, frozen parameters
- [docs/BENCHMARKS.md](docs/BENCHMARKS.md) — benchmark methodology, reproduction steps, negative results
- [CONTRIBUTING.md](CONTRIBUTING.md) — build, tests, experiment and writing conventions
- [CHANGELOG.md](CHANGELOG.md) — version history

## Scope and limitations

- Lossless at the **content level**: `.gz` is only a transport container and its container bytes are not preserved; output is plain CSV with identical content, and `--regzip` rebuilds `.csv.gz`.
- Decoding is a sequential whole-archive process; no random access or block index.
- The domain engine is specific to A-share daily-bar data; on generic files the side table degrades to LZMA/PPMd — never worse than a 7-Zip-class tool, and no better either.

## License

MIT, see [LICENSE](LICENSE).

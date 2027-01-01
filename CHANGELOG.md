# Changelog

**English** | [简体中文](CHANGELOG.zh-CN.md)

This file records the evolution of the format and compression scheme. All numbers are snapshots measured at the time of their version and **hold only under that version's scope**; the current authoritative methodology and reproduction steps live in [docs/BENCHMARKS.md](docs/BENCHMARKS.md). Units are decimal MB (1 MB = 10^6 B).

## Versions

| Version | Main changes | Notes |
|---|---|---|
| **1.0.0** | First public release | see below |

## 1.0.0

First public release, with the complete compress / decompress / verify pipeline and all domain engines:

- **Daily main stream**: Rust range coder with 15 column-semantic streams; close/open/high/low residual contexts include the previous amplitude bucket; limit-price channel; segment table with power-of-ten snapping; verbatim exception channel.
- **Semantic relations**: turnover derived by float-capital segmentation; pctChg dual rounding-pipeline zero-bit channel; adjustment-factor table derived market-wide (ADJ2 segment) with per-piece read-back verification and whole-segment fallback on mismatch.
- **Side tables**: semantic column encoding (QPS1), best-of LZMA / PPMd order 16.
- **Container**: QPK2 outer layout with a trailing 4-byte CRC32; decoder allocation caps and entry-name traversal guards.
- **Tooling**: synthetic dataset generator (`bench/synth.py`) and end-to-end benchmark (`bench/run_bench.py`), so all release numbers are reproducible.

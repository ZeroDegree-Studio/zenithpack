# Contributing

**English** | [简体中文](CONTRIBUTING.zh-CN.md)

## Build and tests

Requirements: Python 3.10+, a stable Rust toolchain, and `pyppmd`.

```bash
cd core && cargo build --release && cargo test
cd .. && pip install -r requirements.txt && python -m pytest tests -q
```

End-to-end smoke (generate a small synthetic set and run the full compress / decompress / verify pipeline):

```bash
python bench/synth.py --out bench_data --stocks 60 --start 2020-01-01 --end 2022-12-31
python bench/run_bench.py --src bench_data --work bench_out
```

`lossless` must be `True`. A change that breaks this check cannot be merged.

## Experiment and number conventions

Every number that enters the documentation must carry its scope and be reproducible from the repository's tools:

- **measured**: actually run on datasets produced by this repository (synthetic, or a clearly annotated set of your own);
- **estimated**: empirical entropy or offline calculation, with the method stated;
- **extrapolated**: scaled from samples; never presented as equivalent to measured results.

Negative results matter as much as positive ones. Approaches that were explored but not adopted (gain does not justify the cost, conflicts with a stated principle, ...) are recorded with method and numbers in the negative-results table of [docs/BENCHMARKS.md](docs/BENCHMARKS.md).

## Code and documentation conventions

- Comments and docs answer three questions: **what it is, why it is designed this way, what the constraint is**. No process narration ("used to be X, changed to Y", "aligned with the previous version", "we found during experiments") and no self-commentary on unfinished states.
- [docs/FORMAT.md](docs/FORMAT.md) is the sole authority on byte layout; a PR that changes the bitstream must update it and bump [CHANGELOG.md](CHANGELOG.md).
- Format constants in `qpk/config.py` and `core/src/config.rs` are frozen: touching any of them changes the bitstream and must be reviewed together with a format-version change.

## Format-change workflow

1. Update the layout or parameter definitions in [docs/FORMAT.md](docs/FORMAT.md).
2. Apply the corresponding changes on both the Rust and Python sides.
3. Run the full test suite and the end-to-end smoke check; record any backward-compatibility impact in the compatibility matrix of [CHANGELOG.md](CHANGELOG.md).
4. Re-run `bench/run_bench.py`, update [docs/BENCHMARKS.md](docs/BENCHMARKS.md), and commit.

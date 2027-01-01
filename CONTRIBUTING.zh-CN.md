# 贡献指南

**简体中文** | [English](CONTRIBUTING.md)

## 构建与测试

依赖：Python 3.10+、Rust 工具链（stable）、`pyppmd`。

```bash
cd core && cargo build --release && cargo test
cd .. && pip install -r requirements.txt && python -m pytest tests -q
```

端到端冒烟（生成小规模合成集并完整走一遍压缩/解压/校验）：

```bash
python bench/synth.py --out bench_data --stocks 60 --start 2020-01-01 --end 2022-12-31
python bench/run_bench.py --src bench_data --work bench_out
```

`lossless` 必须为 `True`；任何改动后此校验不过，改动不能合入。

## 实验与数字规范

所有进入文档的数字必须标注口径，且能从仓库内工具复现：

- **实测**：在本仓库工具产出的数据集（合成集或明确标注的自备集）上实跑。
- **估计**：经验熵或离线推算，须给出方法。
- **外推**：由样本比例推算，不得与实测并列表述为同级结果。

负面结果与实测同等重要：探索过但不落地的方案（收益不抵成本、与既定原则冲突等）记录在 `docs/BENCHMARKS.md` 的负面结果表中，保留方法与数字，避免重复试错。

## 代码与文档写作规范

- 注释与文档只回答三件事：**这是什么、为什么这样设计、约束是什么**。不写过程叙述（"原来是 X，后来改成 Y"、"与上一版对齐"、"实验中发现"），不写未完成状态的自我说明。
- `docs/FORMAT.md` 是字节布局的唯一权威；改动码流的 PR 必须同步更新它，并升格 `CHANGELOG.md` 版本。
- `qpk/config.py` 与 `core/src/config.rs` 中的格式常量取值冻结：修改任何一个都会改变码流，必须与格式版本变更一起评审。

## 格式变更流程

1. 在 `docs/FORMAT.md` 修改布局或参数定义；
2. 同步 Rust 与 Python 两侧实现；
3. 跑全量测试与端到端冒烟，确认旧存档的兼容性影响并在 `CHANGELOG.md` 的兼容矩阵中登记；
4. 基准数字用 `bench/run_bench.py` 重测后更新 `docs/BENCHMARKS.md`。

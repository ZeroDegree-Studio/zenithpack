# ZenithPack

[English](README.md) | **简体中文**

**ZenithPack** 是面向 A 股历史行情目录的无损压缩归档工具。它以列语义变换与单个自适应区间编码器压缩日线主流，对侧表执行语义编码后在 LZMA 与 PPMd 之间择优，并把可由其他数据推导的整张复权因子表从存档中消除，产出单一自描述存档。压缩与解包在内容级（SHA-256）逐字节等价。

*ZenithPack is a lossless archiver for A-share market data directories. Daily bars are compressed by a Rust range coder with column-semantic transforms; side tables are semantic-encoded and packed with the best of LZMA/PPMd; the entire adjustment-factor table is *derived* from daily data instead of being stored.*

## 为什么不是又一个压缩软件

通用压缩器只能利用字节级重复。真实行情数据里存在大量**函数依赖**：换手率 ≈ 成交量 ÷ 流通股本、涨跌幅由收盘价与前收盘价按两条舍入管线生成、复权因子链由除权跳变逐日决定、涨跌停日的收盘价等于按规则推出的参考价。ZenithPack 把这些关系建进模型：被依赖的列零成本重建，依赖列只存残差，剩余部分再交给区间编码。这正是它对这类数据显著优于 7-Zip / PPMd 级通用压缩、而对任意文件只会退化成"PPMd 兜底"的原因——领域模型是压缩率的唯一来源。

## 结果速览

数字全部来自仓库内置的合成数据集基准（结构特征对齐真实市场，可一键复现，见 `docs/BENCHMARKS.zh-CN.md`）：

| 指标 | 数值 | 口径 |
|---|---|---|
| 合成数据集 | 1,200 只证券 × 10 年日线 + 复权表 + 参考表，2,276,529 行 | 确定性生成（seed 42） |
| 解压内容 | 250.60 MB 明文 CSV | 实测 |
| 源目录磁盘占用 | 75.21 MB（.csv.gz 容器） | 实测 |
| **QPK2 存档** | **21.22 MB**（对比 .gz 磁盘 3.54 ×，对比明文 11.81 ×） | 实测 |
| 复权表派生 | 1,200 / 1,200 文件由日线派生，不占侧表 | 实测 |
| 耗时 | 压缩 9 s / 解压 9 s / 校验 1 s | 实测 |
| 无损校验 | 2,402 个文件 SHA-256 零差异 | 实测 |

> 表格中的体积与比率在发布时以 `python bench/run_bench.py` 的当前输出为准；同一参数与种子下合成集逐字节相同，任何环境复跑应得到一致的存档字节数。

## 快速开始

依赖 Python 3.10+、Rust 工具链与 `pyppmd`。先构建 Rust 核心：

```bash
cd core && cargo build --release
```

以下命令在仓库根目录执行：

```bash
python -m qpk compress   <源目录>   <输出.qpk>
python -m qpk decompress <存档.qpk> <输出目录> [--regzip]
python -m qpk verify     <源目录>   <解压后的输出目录>
```

生成合成数据集并跑端到端基准：

```bash
python bench/synth.py    --out bench_data --stocks 200
python bench/run_bench.py --src bench_data --work bench_out
```

对已有存档做端到端校验（先解包再比对内容）：

```bash
python scripts/verify_release.py --archive <存档.qpk> --source <源目录>
```

## 输入布局约定

压缩器按路径分类源文件：

```
<源目录>/
  股市/
    daily/d_<代码>.csv.gz        # 日线主数据，14 列固定表头
    adjust/adj_<代码>.csv.gz     # 复权因子表，可由日线派生
    <其他参考表>.csv.gz          # 侧表，语义列式编码
```

路径包含 `/daily/` 且以 `.csv.gz` 结尾的文件按日线处理，其余为侧表；解压产物恢复同一布局。字节级格式定义见 `docs/FORMAT.zh-CN.md`。

## 文档导航

- `docs/ARCHITECTURE.zh-CN.md`：编码器总体结构、语义关系与解码防护。
- `docs/FORMAT.zh-CN.md`：唯一格式权威；四层容器字节布局、码流不变量与固化参数。
- `docs/BENCHMARKS.zh-CN.md`：基准口径、复现方式与负面结果记录。
- `CONTRIBUTING.zh-CN.md`：构建、测试、实验与写作规范。
- `CHANGELOG.zh-CN.md`：版本演进。

## 范围与限制

- 无损为**内容级**：`.gz` 仅是传输容器，其容器字节不保留；解压产物为同内容明文 CSV，`--regzip` 可重建 `.csv.gz`。
- 解码为整档顺序流程，不提供随机读或块级索引。
- 领域引擎只对 A 股日线形态有效；对一般文件，侧表退化为 LZMA/PPMd 通用压缩，不劣于 7-Zip 级工具，也不会更好。

## License

MIT，见 [LICENSE](LICENSE)。

# 格式规范（唯一权威）

**简体中文** | [English](FORMAT.md)

本文件是 QPK 存档格式的唯一权威定义。所有字节布局、枚举取值与语义在此固定；其他文档引用格式时以本文件为准。所有多字节整数字段均为**小端序**。

## 一、两种容器与层级关系

| 容器 | Magic（8 字节） | 角色 |
|---|---|---|
| QPK2 | `QPK2 00 00 00 00` | 对外发布的外层存档，由 Python 封装拼装 |
| QPK1 | `QPK1 00 00 00 00` | Rust 内核使用的内层归档，作为 daily 主码流的内核载体 |

两者共享前缀：`magic | raw_len(u32) | meta_len(u32) | meta_c`。差异在 mid/尾段：QPK2 在元数据之后放 daily 主码流，再以"侧表编解码器 + 压缩侧表 + CRC32"收尾；QPK1 在元数据之后先放原始 side_blob，再放 daily 主码流，且不含侧表编解码器字节。

打包时 Rust 内核产出 QPK1 临时归档，Python 提取其中的 `raw_len`、`meta_len`、`meta_c` 与 arith 主码流，丢弃内核的默认 side_blob，改用语义打包后的侧表，按 QPK2 布局写出最终存档。解包时 Python 反向构造一个 side_len 为 0 的 QPK1 内核交给 Rust 解码。

## 二、QPK2 外层字节布局

| 顺序 | 字段 | 类型 | 长度 | 说明 |
|---|---|---|---|---|
| 1 | magic | bytes | 8 | `QPK2 00 00 00 00` |
| 2 | raw_len | u32 | 4 | 元数据解压后的原始字节数 |
| 3 | meta_len | u32 | 4 | 压缩元数据 `meta_c` 的字节数 |
| 4 | meta_c | bytes | meta_len | GenCtx 通用模型压缩后的元数据 |
| 5 | arith_len | u64 | 8 | daily 主码流 arith 的字节数 |
| 6 | arith | bytes | arith_len | daily 区间编码码流 |
| 7 | codec | u8 | 1 | 侧表编解码器枚举，见第四节 |
| 8 | side_len | u64 | 8 | 压缩侧表 `side_c` 的字节数 |
| 9 | side_c | bytes | side_len | 压缩后的 QPS1 侧表 |
| 10 | crc32 | u32 | 4 | 字段 1–9 全部字节的 CRC32（标准 zlib 口径） |

解包读取顺序与上述一致：先按字段 1–9 的长度切出 `body`，校验 `body` 的 CRC32 与字段 10 相等后再解析；`side_c` 之后不允许存在任何额外字节。`codec` 为 `SIDE_PPMD` 时用 PPMd（order 16，内存 1 GiB）解压，其余取值用 LZMA 解压，得到 QPS1 侧表 blob。

## 三、QPK1 内核字节布局

由 Rust 内核写出（encode）与读取（decode）：

| 顺序 | 字段 | 类型 | 长度 | 说明 |
|---|---|---|---|---|
| 1 | magic | bytes | 8 | `QPK1 00 00 00 00` |
| 2 | raw_len | u32 | 4 | 元数据解压后的原始字节数 |
| 3 | meta_clen | u32 | 4 | 压缩元数据 `meta_c` 的字节数 |
| 4 | meta_c | bytes | meta_clen | GenCtx 通用模型压缩后的元数据 |
| 5 | side_len | u64 | 8 | 原始 side_blob 字节数 |
| 6 | side_blob | bytes | side_len | 原始侧表拼接（Python 编排时该长度为 0） |
| 7 | arith_len | u64 | 8 | daily 主码流字节数 |
| 8 | arith | bytes | arith_len | daily 区间编码码流 |

### 元数据原始结构（meta raw，压缩前）

`meta_c` 由下列原始字节流经 GenCtx 通用模型压缩得到：

| 顺序 | 字段 | 类型 | 说明 |
|---|---|---|---|
| 1 | nd | u32 | daily 文件数 |
| 2 | 每个 daily 文件 | — | `name_len(u16) + name + ne(u16) + ne×(row:u32 + line_len:u16 + line)` |
| 3 | ncal | u32 | 交易日历天数 |
| 4 | calendar | u32[ncal] | 日期序数值 |
| 5 | header_len | u16 | 表头字节数 |
| 6 | header | bytes | 14 列表头 |
| 7 | ns | u32 | 侧表文件数 |
| 8 | 每个侧表文件 | — | `name_len(u16) + name + len(u64)` |

每个 daily 文件的 `ne` 组例外记录即"原样例外通道"：记录行号与整行原始字节，解码时按行号覆盖回重建结果，保证异常行逐字节一致。

## 四、侧表编解码器枚举（QPK2 的 codec 字节）

| 取值 | 名称 | 侧表内容 | 压缩后端 |
|---|---|---|---|
| 1 | `SIDE_RAW` | 原始侧表 blob，不做语义列编码 | LZMA（pb0, lc4, preset 9e） |
| 2 | `SIDE_SEM` | 语义列编码后的 QPS1 blob | LZMA（pb0, lc4, preset 9e） |
| 3 | `SIDE_PPMD` | 语义列编码后的 QPS1 blob | PPMd（max_order 16, mem 1 GiB） |

打包时同时生成三种候选，按压缩后字节数最小者选定 codec。

## 五、QPS1 侧表结构与 kind 语义

QPS1 是 codec 为 `SIDE_SEM` 或 `SIDE_PPMD` 时、进入压缩后端之前的侧表容器结构：

| 顺序 | 字段 | 类型 | 说明 |
|---|---|---|---|
| 1 | magic | bytes | `QPS1` |
| 2 | count | u32 | 侧表文件数 |
| 3 | 每个文件 | — | `name_len(u16) + name(utf-8) + marker(u8) + payload` |

### marker 语义（文件级 kind）

| marker | 含义 | payload 结构 |
|---|---|---|
| 0 | 原始字节文件 | `len(u32) + data(len)` |
| 1 | 语义列编码 CSV | `enc_csv` 产生的字节流 |

仅当文件名以 `.csv` 结尾且原始长度大于 64 字节时尝试语义编码；编码后须经解码往返自检与原数据逐字节一致，否则回退为 marker 0。

### 列 kind 语义（enc_csv 内部）

`enc_csv` 的字节流以 1 字节 flags 起始（bit 0 表示末尾是否含空行，bit 1 表示行尾是否为 CRLF），随后为列数、表头、行数，再逐列给出：

| kind | 列类型 | 附加参数 | 值的编码 |
|---|---|---|---|
| 0 | 常量或空列 | `len(varint) + bytes` | 无逐行值，重建时整列取该字节串 |
| 1 | 整数列 | 无 | 空值位图 + zigzag varint 差分（前值为初值 0） |
| 2 | 定点小数列 | `d(u8) + g(u8)` | 先按 `10^g` 去尾零，再 zigzag varint 差分；解码乘回 `10^g` 并按 d 位小数格式化 |
| 3 | 日期列 | 无 | 转为距 1970-01-01 的日序数，zigzag varint 差分，解码还原 `YYYY-MM-DD` |
| 4 | 原始列 | 无 | 每格 `len(varint) + bytes` |

整数、定点小数、日期三类列在差分前先写 1 字节"是否有空值"标志；若为 1，再写 `(n+7)/8` 字节的空值位图。

### adjust 派生市场段（ADJ2）

侧表条目集可包含一个虚拟条目 `股市/adjust/.derived`（marker 0，payload 为 ADJ2 市场段）。其覆盖的 `adjust/adj_<代码>.csv` 文件不再单独出现在侧表中，解包时按段内元数据表逐文件重建并写回 `股市/adjust/` 下。段结构（多字节整数为 zigzag varint）：

| 顺序 | 字段 | 类型 | 说明 |
|---|---|---|---|
| 1 | magic | bytes[4] | `ADJ2` |
| 2 | n_files | varint | 段内文件数 |
| 3 | 文件元数据 × n_files | — | `len(code) + code + flags + n_expl + n_out + anchor + k_back` |
| 4 | 五条流 × 5 | — | 每条为 `len(comp) + comp`，comp 为 raw LZMA1（preset 9e）压缩后的流 |

- `code`：ASCII 股票代码（如 `sh600000`）。
- `flags`：`(n_der << 2) | trailing | (crlf << 1)`；`n_der` 为派生行数，`trailing` 表示原文以行尾结束，`crlf` 表示行尾为 `\r\n`。
- `n_expl` / `n_out`：日历内非派生行数 / 日历外行数；总行数 = 三者之和。
- `anchor` / `k_back`：首个与末个派生行的 back 值（1e-6 整数）。
- 五条流依次为 dates / kinds / backs / fores / adjfs，按文件元数据表顺序、文件内按日期升序拼接：
  - dates：日期（yyyymmdd）差分的 zigzag varint，文件首行为绝对值；
  - kinds：每行 1 字节，低 2 位 sel（0=adjustFactor 等于 back，1=等于 fore，2=显式），bit2 为派生行标志；
  - backs：派生行为 back 减链式预测，其他行为与前行 back 之差；
  - fores：fore 减 `round_half_up(back * 1e6 / k_back)`；
  - adjfs：仅 sel==2 的行写与前行 adjustFactor 之差。

派生行集合由解码端独立计算：读取同日线明文，`preclose != 前日 close` 的日期即派生行；`back` 链式预测为 `round_half_up(anchor_{t-1} × 前日close / preclose)`。派生段不携带日线，因此解码 adjust 必须先解出 daily 明文。

## 六、daily 主码流列变换与模型

区间编码器对 daily 流逐列编码，模型为 Bit/Sym 自适应。各列变换与上下文如下（各通道的实测成本见 `BENCHMARKS.md`）：

| 列 | 变换 | 上下文 |
|---|---|---|
| `date` | 文件首日 + 日期间隔 | 前间隔 |
| `ts/isST` | 位模型 | 前两日取值 |
| `preclose` | 首行绝对值；其后 `pc − 前日close` | — |
| `close` | 首行 `c − pc`；其后 `c − 前日close`；涨跌停行由限价通道确定 | (前次 \|Δ\| 桶, 价格档, 前日振幅桶) |
| `open` | `o − preclose` | (前次 \|Δ\| 桶, 价格档, 前日振幅桶) |
| `high` | `h − max(o,c)`（≥0） | (前次 \|Δ\| 桶, 价格档, 当日实体桶, 前日振幅桶) |
| `low` | `min(o,c) − l`（≥0） | 同 high |
| `volume` | 零标志位(前 rem==0, 年份) + 非零 rem 符号(上下文=前 rem) + `q=v/100` 桶/尾数 | q 桶=前日量级×前2量级/8×当日振幅桶 |
| `amount` | 零标志位(前 rem==0, 年份) + 非零 rem 符号(上下文=前 rem) + `q=a/100` 残差 | 量纲桶(v·(h−l))×前残差 |
| `turn` | 股本分段 S（吸附 10^k 整除 + 尾零 k 编码）+ `round_g(v·10^8/S)` 残差 | 前残差量级 |
| `pctChg` | 双管线零比特通道（4 位小数精确有理数 / f32 管线，标志位=前两次标志×年份；其余残差） | flag 上下文 + 残差桶 |
| 段表/例外 | 段表 10 的幂次编码；例外行原样保存 | — |
| 缺失与空值标志 | 位模型 | 交易状态、成交额、换手率等 |
| 文件行数 | 变长无符号整数 | 全局单一模型 |

Sym 先验按各列实际字母表收缩（close 18、open 18、high/low 16、volume 33、segstart 32 等）。`amount` 预测器权重为 `(15h + 16l + 5c − 3o − pc)/32`。

## 七、码流不变量与固化参数

下列参数已在代码中固化为编译期常量，**改动任一值都会改变码流**：

| 常量 | 固化值 | 含义 |
|---|---|---|
| shift | 5 | 区间编码/量纲相关位移 |
| limit | 32768 | Sym 上限 |
| padapt | 2 | 自适应预测参数 |
| amt_off | 20 | 金额量纲偏移 |
| amt_pred | 1（mid_w32） | 金额预测器选择 |
| sign_ctx | 0 | 符号上下文选择 |
| vol_ctx | 1 | 成交量上下文选择 |
| ctx2 | 4 | 扩展上下文维度 |
| GEN_BITS | 22 | 元数据通用模型表宽 |
| CUT_INDEX_KEY | 20200824 | 创业板涨跌停幅度分界日 |

归档魔数（QPK1/QPK2/QPS1/ADJ2）、归一化阈值、range coder 域、模型维度、涨跌停规则与 pct 浮点管线均属码流契约，只可补注释，不可改值。

## 八、解码防护上限

解码器对畸形归档先做边界与上限校验再分配内存；合法归档远低于这些限值，行为不变：

| 防护项 | 上限/规则 |
|---|---|
| 元数据原始长度 `raw_len` | ≤ 64 MiB |
| 单文件解码行数 | ≤ 1,000,000 |
| 单文件解码段数 | ≤ 1,000,000 |
| 元数据计数预分配 | 按 `raw_len` 收紧，不信任原始计数 |
| 条目名（daily / side） | 拒绝空组件、`.`、`..`、绝对路径与含 `:`（盘符）组件，禁止写出输出目录 |
| 外层布局 | `side_c` 之后不允许存在任何额外字节 |

## 九、版本兼容矩阵

| 版本 | 格式相关变更 | 兼容影响 |
|---|---|---|
| 1.0.0 | 首个公开发布版本：QPK2 含 CRC32 尾字段；QPK1/QPS1/ADJ2 如上文 | — |

# -*- coding: utf-8 -*-
"""常量配置中心。

集中声明外部工具路径、编解码器参数、进程调度参数与格式常量。其中
"格式常量"直接决定语义编码准入、源文件集合或解压布局，取值变更会改变
归档字节或输出目录结构，因此只在此处集中声明，不在调用点重新求值。
"""
import lzma
import os

PACKAGE_DIR = os.path.dirname(os.path.abspath(__file__))
PROJECT_DIR = os.path.dirname(PACKAGE_DIR)

# Rust 核心可执行文件，按包位置解析到仓库内 core 的构建产物目录。
QPK_BIN = os.path.join(
    PROJECT_DIR, 'core', 'target', 'release',
    'qpk.exe' if os.name == 'nt' else 'qpk',
)

# 归档容器魔数。QPK1 为交给 Rust 解码器的内部布局标识。
MAGIC = b'QPK2\x00\x00\x00\x00'
QPK1_MAGIC = b'QPK1\x00\x00\x00\x00'
SIDE_MAGIC = b'QPS1'

# 侧表压缩后端枚举；打包时对三种候选按压缩后体积择优。
SIDE_RAW = 1
SIDE_SEM = 2
SIDE_PPMD = 3
SIDE_CODECS = (SIDE_RAW, SIDE_SEM, SIDE_PPMD)
SIDE_CODEC_LABELS = {
    SIDE_SEM: 'sem+lzma',
    SIDE_RAW: 'raw+lzma',
    SIDE_PPMD: 'sem+ppmd16',
}

PPMD_MAX_ORDER = 16
PPMD_MEM_SIZE = 1024 << 20
LZ_FILTERS = [
    {'id': lzma.FILTER_LZMA2, 'preset': 9 | lzma.PRESET_EXTREME, 'pb': 0, 'lc': 4},
]

# 进程调度参数。MAX_WORKERS / CHUNKSIZE 用于内容校验的进程池；
# gunzip 走线程池即可并行，因为 zlib 解压期间会释放 GIL。
MAX_WORKERS = 20
CHUNKSIZE = 64
GUNZIP_WORKERS = 8
TEMP_PREFIX = 'qpk-'

# 子进程 stdout 的截断长度，仅用于日志展示。
ENCODE_LOG_LIMIT = 1400
DECODE_LOG_LIMIT = 500

# ---------------------------------------------------------------------------
# 格式常量（取值冻结）
# ---------------------------------------------------------------------------
MAX_COLUMNS = 40            # 语义列式编码的列数上限，超限回退原始字节
SEMANTIC_MIN_BYTES = 64     # 短于该长度的 CSV 不做语义编码
EXCLUDE_DIRS = ('.git', '__pycache__', '.pytest_cache')  # 源枚举排除的目录名
DAILY_MARKER = '/daily/'    # 路径含该片段且以 .csv.gz 结尾的文件按日线处理
DAILY_DIR = 'daily'
MARKET_DIR = '股市'
DAILY_SUFFIX = '.csv.gz'
ARCHIVE_SUFFIX = '.qpk'
CSV_SUFFIX = '.csv'
GZIP_SUFFIX = '.gz'
REGZIP_LEVEL = 9            # --regzip 重建 .csv.gz 的压缩级别

# adjust 表派生段的虚拟条目名：不对应真实文件，解码端据此拆回原 CSV。
ADJUST_DERIVED_NAME = '股市/adjust/.derived'

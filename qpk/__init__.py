# -*- coding: utf-8 -*-
"""ZenithPack 存档工具的 Python 封装。

对 A 股日线（.csv.gz）及侧文件提供无损打包、解包与内容校验能力，
支持 QPK1 / QPK2 归档布局；命令行入口见 ``python -m qpk``。
"""
from .container import compress, decompress
from .semantic_csv import dec_csv_stream, enc_csv
from .sidecar import pack_side, unpack_side
from .verify import verify

__version__ = '1.0.0'

__all__ = [
    'compress', 'decompress', 'verify',
    'enc_csv', 'dec_csv_stream', 'pack_side', 'unpack_side',
    '__version__',
]

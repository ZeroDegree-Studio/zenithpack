# -*- coding: utf-8 -*-
"""ZenithPack 存档工具命令行入口。

用法：
  python -m qpk compress   <源目录> <输出.qpk>
  python -m qpk decompress <存档.qpk> <输出目录> [--regzip]
  python -m qpk verify     <源目录> <解压后的输出目录>

无损定义（内容级）：解压出的每个文件内容（SHA-256）与源文件（.gz 解压后）
逐字节一致。
"""
import sys

from .container import compress, decompress
from .verify import verify


def main(argv=None):
    argv = sys.argv if argv is None else argv
    cmd = argv[1] if len(argv) > 1 else ''
    if cmd == 'compress':
        if len(argv) < 4:
            print(__doc__)
            return 2
        compress(argv[2], argv[3])
    elif cmd == 'decompress':
        if len(argv) < 4:
            print(__doc__)
            return 2
        decompress(argv[2], argv[3], regzip='--regzip' in argv)
    elif cmd == 'verify':
        if len(argv) < 4:
            print(__doc__)
            return 2
        return 0 if verify(argv[2], argv[3]) else 1
    else:
        print(__doc__)
    return 0

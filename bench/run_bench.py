# -*- coding: utf-8 -*-
"""端到端基准：压缩 -> 解压 -> 内容校验。

对指定源目录执行完整流水线并输出各阶段耗时与体积。基准数字的口径与复现
方式见 docs/BENCHMARKS.md。

用法：
    python bench/run_bench.py --src <数据集目录> --work <工作目录>
"""
import argparse
import os
import shutil
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

from qpk.container import compress, decompress
from qpk.verify import verify


def main(argv=None):
    ap = argparse.ArgumentParser(description='ZenithPack 端到端基准')
    ap.add_argument('--src', required=True, help='源数据集目录')
    ap.add_argument('--work', required=True, help='产物输出目录（存档与解压结果）')
    ap.add_argument('--keep', action='store_true', help='保留解压目录；默认校验后删除')
    args = ap.parse_args(argv)

    os.makedirs(args.work, exist_ok=True)
    archive = os.path.join(args.work, 'bench.qpk')
    outdir = os.path.join(args.work, 'out')

    t0 = time.time()
    total = compress(args.src, archive)
    t_comp = time.time() - t0

    t1 = time.time()
    decompress(archive, outdir)
    t_dec = time.time() - t1

    t2 = time.time()
    ok = verify(args.src, outdir)
    t_ver = time.time() - t2

    src_bytes = sum(os.path.getsize(os.path.join(r, f))
                    for r, _d, fs in os.walk(args.src) for f in fs)
    plain = 0
    for root, _dirs, files in os.walk(outdir):
        for f in files:
            plain += os.path.getsize(os.path.join(root, f))
    print()
    print('=== benchmark ===')
    print('source files (gz)      : %.2f MB' % (src_bytes / 1e6))
    print('plain content          : %.2f MB' % (plain / 1e6))
    print('archive                : %.2f MB' % (total / 1e6))
    print('ratio vs plain content : %.2f x' % (plain / total))
    print('ratio vs gz on disk    : %.2f x' % (src_bytes / total))
    print('compress / decompress / verify : %.0f s / %.0f s / %.0f s' % (t_comp, t_dec, t_ver))
    print('lossless               :', ok)
    if not args.keep:
        shutil.rmtree(outdir, ignore_errors=True)
    return 0 if ok else 1


if __name__ == '__main__':
    sys.exit(main())

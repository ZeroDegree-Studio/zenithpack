# -*- coding: utf-8 -*-
"""通用压缩器对照基准。

对同一源目录的全部内容逐文件执行通用压缩（LZMA/XZ 与 PPMd order 16），
累加体积与耗时，与 ZenithPack 存档形成对照。通用压缩器不理解列语义，
对照结果体现领域建模带来的差距。

用法：
    python bench/compare_generic.py --src <数据集目录>
"""
import argparse
import lzma
import os
import sys
import time

sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))

import pyppmd

from qpk.container import find_src_files, read_content


def main(argv=None):
    ap = argparse.ArgumentParser(description='通用压缩器对照基准')
    ap.add_argument('--src', required=True, help='源数据集目录')
    args = ap.parse_args(argv)

    daily, side = find_src_files(args.src)
    rels = daily + side
    payloads = [(rel, read_content(os.path.join(args.src, rel))) for rel in rels]
    plain = sum(len(d) for _, d in payloads)
    print('files %d, plain %.2f MB' % (len(payloads), plain / 1e6))

    t0 = time.time()
    xz_total = 0
    for _rel, data in payloads:
        xz_total += len(lzma.compress(data, format=lzma.FORMAT_XZ,
                                      preset=9 | lzma.PRESET_EXTREME))
    t_xz = time.time() - t0

    t0 = time.time()
    ppmd_total = 0
    for _rel, data in payloads:
        ppmd_total += len(pyppmd.compress(data, max_order=16, mem_size=1024 << 20))
    t_ppmd = time.time() - t0

    print('xz -9e per-file        : %.2f MB (%.0f s)' % (xz_total / 1e6, t_xz))
    print('PPMd order-16 per-file : %.2f MB (%.0f s)' % (ppmd_total / 1e6, t_ppmd))
    print('plain                  : %.2f MB' % (plain / 1e6))


if __name__ == '__main__':
    main()

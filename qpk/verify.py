# -*- coding: utf-8 -*-
"""解压结果的内容级校验。

以源文件经 gzip 解压后的字节为基准，对解压目录中的对应文件计算 SHA-256
并比对。校验按内容判定而非文件名或时间戳，避免压缩容器差异带来的误判。
"""
import hashlib
import os

from .config import CHUNKSIZE, MAX_WORKERS
from .container import find_src_files, out_name, read_content


def _read_bytes(path):
    with open(path, 'rb') as f:
        return f.read()


def _vjob(args):
    sp, op, rel = args
    if not os.path.isfile(op):
        return (rel, 'MISSING', 0)
    try:
        a = hashlib.sha256(read_content(sp)).hexdigest()
        b = hashlib.sha256(_read_bytes(op)).hexdigest()
    except (OSError, EOFError):
        return (rel, 'UNREADABLE', 0)
    return (rel, 'OK' if a == b else 'DIFF', os.path.getsize(op))


def verify(src, outdir):
    """校验解压目录与源目录的内容一致性，返回是否零差异。"""
    from concurrent.futures import ProcessPoolExecutor
    daily, side = find_src_files(src)
    jobs = [(os.path.join(src, rel), os.path.join(outdir, out_name(rel)), rel) for rel in daily + side]
    bad = []; n = 0; tot = 0
    with ProcessPoolExecutor(max_workers=MAX_WORKERS) as ex:
        for rel, st, sz in ex.map(_vjob, jobs, chunksize=CHUNKSIZE):
            n += 1; tot += sz
            if st != 'OK':
                bad.append((rel, st))
    print(f'[qpk] verified {n} files, content bytes {tot/1e6:.1f} MB, mismatches={len(bad)}')
    if bad:
        print(bad[:30])
    return len(bad) == 0

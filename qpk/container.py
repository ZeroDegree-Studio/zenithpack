# -*- coding: utf-8 -*-
"""QPK2 / QPK1 归档布局与打包解包流程。

归档由 QPK2 魔数、元数据长度、元数据块、daily 主码流、侧文件块以及末尾
4 字节 CRC32 校验和组成；校验和覆盖其之前的全部归档字节，解包时先校验
再解析。交给 Rust 解码器时按 QPK1 布局重组，侧块留空。本模块同时负责源
文件枚举、临时工作目录管理、侧文件回写与可选的 gzip 复压。
"""
import gzip
import json
import lzma
import os
import shutil
import struct
import tempfile
import time
import zlib
from concurrent.futures import ThreadPoolExecutor

import pyppmd

from . import qpk_binary
from .config import (
    ARCHIVE_SUFFIX, CSV_SUFFIX, DAILY_DIR, DAILY_MARKER, DAILY_SUFFIX,
    DECODE_LOG_LIMIT, ENCODE_LOG_LIMIT, EXCLUDE_DIRS, GUNZIP_WORKERS,
    GZIP_SUFFIX, LZ_FILTERS, MAGIC, MARKET_DIR, PPMD_MAX_ORDER,
    PPMD_MEM_SIZE, QPK1_MAGIC, REGZIP_LEVEL, SIDE_CODEC_LABELS,
    SIDE_CODECS, SIDE_PPMD, SIDE_RAW, SIDE_SEM, TEMP_PREFIX,
    ADJUST_DERIVED_NAME,
)
from .adjust_derived import dec_market, enc_market
from .sidecar import pack_side, unpack_side


# ---------------------------------------------------------------- file system helpers
def find_src_files(src):
    """枚举源目录，返回 (daily, side) 两类相对路径，各自按名称排序。"""
    daily, side = [], []
    for root, dirs, files in os.walk(src):
        dirs[:] = sorted(d for d in dirs if d not in EXCLUDE_DIRS)
        for f in sorted(files):
            rel = os.path.relpath(os.path.join(root, f), src).replace('\\', '/')
            if (DAILY_MARKER in '/' + rel) and f.endswith(DAILY_SUFFIX):
                daily.append(rel)
            elif f.endswith(ARCHIVE_SUFFIX):
                continue
            else:
                side.append(rel)
    daily.sort(); side.sort()
    return daily, side


def read_content(path):
    """读取源文件；.gz 容器在此处解开，进入归档的统一是明文字节。"""
    with open(path, 'rb') as f:
        b = f.read()
    if path.endswith(GZIP_SUFFIX):
        return gzip.decompress(b)
    return b


def out_name(rel):
    """源相对路径对应的解压输出路径（去掉 .gz 容器后缀）。"""
    return rel[:-len(GZIP_SUFFIX)] if rel.endswith(GZIP_SUFFIX) else rel


def lz_comp(b):
    return lzma.compress(b, format=lzma.FORMAT_XZ, filters=LZ_FILTERS)


def _safe_out_path(outdir, name):
    """把归档内条目名解析到输出目录下；拒绝绝对路径、盘符与 .. 组件。"""
    parts = name.replace('\\', '/').split('/')
    if not name or any(p in ('', '.', '..') or ':' in p for p in parts):
        raise ValueError('unsafe archive entry name: %r' % name)
    return os.path.join(outdir, *parts)


def decompress_side(codec, blob):
    """按侧块 codec 解压，返回原始字节；解压异常保持原样传播。"""
    if codec == SIDE_PPMD:
        return pyppmd.decompress(
            blob, max_order=PPMD_MAX_ORDER, mem_size=PPMD_MEM_SIZE,
        )
    return lzma.decompress(blob)


def _verify_side(side_c, codec, items):
    """对最终选定的侧块做一次往返校验，失败时抛出异常。"""
    side_blob = decompress_side(codec, side_c)
    if unpack_side(side_blob) != items:
        raise ValueError('sidecar round-trip verification failed')


# ---------------------------------------------------------------- compress / decompress
def compress(src, out):
    """枚举源文件、编码侧表并生成 QPK2 归档，返回归档字节数。

    日线源文件先解压到独立临时目录再交给 Rust 核心；临时目录在返回或
    异常退出时清理。
    """
    t0 = time.time()
    daily, side = find_src_files(src)
    print(f'[qpk] src={src}  daily.gz={len(daily)}  side={len(side)}')
    work = tempfile.mkdtemp(prefix=TEMP_PREFIX)
    try:
        plain_daily = os.path.join(work, 'plain_daily')
        empty_root = os.path.join(work, 'empty_root')
        os.makedirs(plain_daily, exist_ok=True)
        os.makedirs(empty_root, exist_ok=True)
        seen_names = set()
        jobs = []
        for rel in daily:
            name = os.path.basename(rel)[:-len(GZIP_SUFFIX)]
            if name in seen_names:
                continue
            seen_names.add(name)
            jobs.append((os.path.join(src, rel), os.path.join(plain_daily, name)))

        def _gunzip(job):
            sp, dp = job
            with gzip.open(sp, 'rb') as fi:
                data = fi.read()
            with open(dp, 'wb') as fo:
                fo.write(data)

        # zlib 解压期间释放 GIL，线程池即可并行；worker 数见 GUNZIP_WORKERS。
        with ThreadPoolExecutor(max_workers=GUNZIP_WORKERS) as ex:
            list(ex.map(_gunzip, jobs, chunksize=16))
        print(f'[qpk] daily gunzip done ({time.time()-t0:.0f}s)')
        core = os.path.join(work, 'core.qpk')
        proc = qpk_binary.encode(plain_daily, empty_root, core)
        print(proc.stdout[-ENCODE_LOG_LIMIT:].strip())
        if proc.returncode != 0:
            print(proc.stderr)
            raise SystemExit('core encode failed')
        with open(core, 'rb') as fi:
            b = fi.read()
        p = 8
        raw_len, meta_len = struct.unpack_from('<II', b, p); p += 8
        meta_c = b[p:p + meta_len]; p += meta_len
        _side_skip_len, = struct.unpack_from('<Q', b, p); p += 8 + _side_skip_len
        arith_len, = struct.unpack_from('<Q', b, p); p += 8
        arith = b[p:p + arith_len]
        items = []
        for rel in side:
            items.append((out_name(rel), read_content(os.path.join(src, rel))))
        # adjust 表尝试全市场派生编码：成功则以单个虚拟条目替代原文件集合；
        # 任一文件回读不一致则整体回退到语义列式编码。
        adj_prefix = ADJUST_DERIVED_NAME[:ADJUST_DERIVED_NAME.rfind('/') + 1]
        adj_pairs = [(nm, d) for nm, d in items if nm.startswith(adj_prefix)]
        if adj_pairs:
            mres = enc_market(adj_pairs, plain_daily)
            if mres is not None:
                d_names, d_blob = mres
                dropped = set(d_names)
                items = [(nm, d) for nm, d in items if nm not in dropped]
                items.append((ADJUST_DERIVED_NAME, d_blob))
                print(f'[qpk] adjust derived: {len(d_names)}/{len(adj_pairs)} files -> {len(d_blob)/1e6:.3f} MB segment')
            else:
                print('[qpk] adjust derived: fallback to semantic packing')
        print(f'[qpk] side items: {len(items)}  raw {sum(len(d) for _, d in items)/1e6:.2f} MB ({time.time()-t0:.0f}s)')
        blob_raw, _ = pack_side(items, force_raw=True)
        blob_sem, n_csv = pack_side(items, force_raw=False)
        print(f'[qpk] side pack: raw={len(blob_raw)/1e6:.2f}MB semantic={len(blob_sem)/1e6:.2f}MB (csv-semantic files={n_csv})')
        c_raw = lz_comp(blob_raw); c_sem = lz_comp(blob_sem)
        c_ppmd = pyppmd.compress(blob_sem, max_order=PPMD_MAX_ORDER, mem_size=PPMD_MEM_SIZE)
        print(f'[qpk] side options: raw+lzma={len(c_raw)/1e6:.2f}MB  sem+lzma={len(c_sem)/1e6:.2f}MB  sem+ppmd{PPMD_MAX_ORDER}={len(c_ppmd)/1e6:.2f}MB')
        opts = [(len(c_raw), SIDE_RAW, c_raw), (len(c_sem), SIDE_SEM, c_sem), (len(c_ppmd), SIDE_PPMD, c_ppmd)]
        _, codec, side_c = min(opts, key=lambda t: t[0])
        _verify_side(side_c, codec, items)
        header = b''.join((
            MAGIC,
            struct.pack('<II', raw_len, len(meta_c)),
            meta_c,
            struct.pack('<Q', len(arith)),
            arith,
            struct.pack('<BQ', codec, len(side_c)),
            side_c,
        ))
        crc = zlib.crc32(header) & 0xFFFFFFFF
        with open(out, 'wb') as f:
            f.write(header)
            f.write(struct.pack('<I', crc))
        total = os.path.getsize(out)
        print(f'[qpk] OUTPUT {out}: {total/1e6:.2f} MB = daily {len(arith)/1e6:.2f} + side {len(side_c)/1e6:.2f} + meta {(len(meta_c)+37)/1e3:.0f}KB   time {time.time()-t0:.0f}s')
        stat = {
            'archive': out, 'bytes': total, 'arith_bytes': len(arith),
            'meta_bytes': len(meta_c), 'side_bytes': len(side_c),
            'side_codec': SIDE_CODEC_LABELS[codec],
            'daily_files': len(daily), 'side_files': len(side),
        }
        with open(os.path.join(work, 'stats.json'), 'w') as f:
            json.dump(stat, f, indent=1)
        return total
    finally:
        shutil.rmtree(work, ignore_errors=True)


def decompress(qpk, outdir, regzip=False):
    """解析 QPK2 归档、调用 Rust 解码器并回写侧文件。

    regzip 为真时将解出的 .csv 重新压缩为 .csv.gz。daily 部分的解压产物
    位于 <输出目录>/股市/daily/。
    """
    t0 = time.time()
    with open(qpk, 'rb') as fi:
        b = fi.read()
    if b[:len(MAGIC)] != MAGIC:
        raise ValueError('archive magic mismatch: expected QPK2 archive')
    if len(b) < len(MAGIC) + 4:
        raise ValueError('archive truncated: shorter than header + checksum')
    body, (crc_stored,) = b[:-4], struct.unpack_from('<I', b, len(b) - 4)
    crc_actual = zlib.crc32(body) & 0xFFFFFFFF
    if crc_actual != crc_stored:
        raise ValueError('archive checksum mismatch: stored %08x actual %08x' % (crc_stored, crc_actual))
    p = 8
    raw_len, meta_len = struct.unpack_from('<II', body, p); p += 8
    meta_c = body[p:p + meta_len]; p += meta_len
    arith_len, = struct.unpack_from('<Q', body, p); p += 8
    arith = body[p:p + arith_len]; p += arith_len
    codec, side_clen = struct.unpack_from('<BQ', body, p); p += 9
    side_c = body[p:p + side_clen]
    if p + side_clen != len(body):
        raise ValueError('archive length mismatch: trailing bytes after side section')
    if codec not in SIDE_CODECS:
        raise ValueError('unsupported side codec: %r' % codec)
    side_blob = decompress_side(codec, side_c)
    items = unpack_side(side_blob)
    print(f'[qpk] archive parsed: side {len(side_c)/1e6:.2f}MB -> {len(side_blob)/1e6:.2f}MB ({len(items)} files), arith {arith_len/1e6:.2f}MB ({time.time()-t0:.0f}s)')
    work = tempfile.mkdtemp(prefix=TEMP_PREFIX)
    try:
        rust_qpk = os.path.join(work, 'core_dec.qpk')
        with open(rust_qpk, 'wb') as f:
            f.write(QPK1_MAGIC)
            f.write(struct.pack('<II', raw_len, len(meta_c))); f.write(meta_c)
            f.write(struct.pack('<Q', 0))
            f.write(struct.pack('<Q', len(arith))); f.write(arith)
        proc = qpk_binary.decode(rust_qpk, outdir)
        print(proc.stdout[-DECODE_LOG_LIMIT:].strip())
        if proc.returncode != 0:
            print(proc.stderr)
            raise SystemExit('core decode failed')
    finally:
        shutil.rmtree(work, ignore_errors=True)
    ddir = os.path.join(outdir, DAILY_DIR)
    if os.path.isdir(ddir) and any(f.endswith(CSV_SUFFIX) for f in os.listdir(ddir)):
        tgt = os.path.join(outdir, MARKET_DIR, DAILY_DIR)
        os.makedirs(os.path.dirname(tgt), exist_ok=True)
        if not os.path.isdir(tgt):
            os.replace(ddir, tgt)
        else:
            for f in os.listdir(ddir):
                os.replace(os.path.join(ddir, f), os.path.join(tgt, f))
            os.rmdir(ddir)
    n_written = len(items)
    for name, data in items:
        if name == ADJUST_DERIVED_NAME:
            adj_dir = os.path.join(outdir, MARKET_DIR, DAILY_DIR)
            rebuilt = dec_market(data, adj_dir)
            for aname, adata in rebuilt.items():
                dst = _safe_out_path(outdir, MARKET_DIR + '/' + aname)
                os.makedirs(os.path.dirname(dst), exist_ok=True)
                with open(dst, 'wb') as f:
                    f.write(adata)
            n_written += len(rebuilt) - 1
            print(f'[qpk] adjust derived segment -> {len(rebuilt)} csv files')
            continue
        dst = _safe_out_path(outdir, name)
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        with open(dst, 'wb') as f:
            f.write(data)
    print(f'[qpk] side files written: {n_written} ({time.time()-t0:.0f}s)')
    if regzip:
        n = 0
        for root, dirs, files in os.walk(outdir):
            for f in files:
                if f.endswith(CSV_SUFFIX):
                    pth = os.path.join(root, f)
                    with open(pth, 'rb') as fi:
                        data = fi.read()
                    fd, staged = tempfile.mkstemp(
                        prefix='.qpk-regzip-', suffix=GZIP_SUFFIX, dir=root,
                    )
                    os.close(fd)
                    with gzip.open(staged, 'wb', compresslevel=REGZIP_LEVEL) as fo:
                        fo.write(data)
                    os.replace(staged, pth + GZIP_SUFFIX)
                    os.remove(pth)
                    n += 1
        print(f'[qpk] regzip {n} csv files -> .csv.gz')
    print(f'[qpk] decompressed to {outdir} in {time.time()-t0:.0f}s')

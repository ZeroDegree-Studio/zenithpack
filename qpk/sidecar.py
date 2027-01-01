# -*- coding: utf-8 -*-
"""侧文件容器 QPS1 的打包与解包。

容器按文件名、内容长度与内容逐项序列化。内容可选择语义编码标记或原始
字节标记；标记 0 表示原始字节，标记 1 表示列式编码 payload。
"""
import logging
import struct

from .config import SEMANTIC_MIN_BYTES, SIDE_MAGIC
from .semantic_csv import dec_csv_stream, enc_csv

logger = logging.getLogger(__name__)
logger.addHandler(logging.NullHandler())


def pack_side(items, force_raw=False):
    out = bytearray(SIDE_MAGIC)
    out += struct.pack('<I', len(items))
    n_csv = 0
    for name, data in items:
        nb = name.encode('utf-8')
        out += struct.pack('<H', len(nb)); out += nb
        enc = None
        if (not force_raw) and name.endswith('.csv') and len(data) > SEMANTIC_MIN_BYTES:
            try:
                enc = enc_csv(data)
                if enc is not None:
                    chk, p2 = dec_csv_stream(enc, 0)
                    if chk != data or p2 != len(enc):
                        enc = None
            except Exception as exc:
                # 语义编解码的任何异常都退化为原始字节标记，保证无损。
                logger.debug('semantic encoding fallback for %s: %r', name, exc)
                enc = None
        if enc is not None:
            out.append(1); out += enc; n_csv += 1
        else:
            out.append(0); out += struct.pack('<I', len(data)); out += data
    return bytes(out), n_csv


def unpack_side(blob):
    if blob[:len(SIDE_MAGIC)] != SIDE_MAGIC:
        raise ValueError('sidecar magic mismatch')
    p = len(SIDE_MAGIC)
    cnt, = struct.unpack_from('<I', blob, p); p += 4
    items = []
    for _ in range(cnt):
        nl, = struct.unpack_from('<H', blob, p); p += 2
        name = blob[p:p + nl].decode('utf-8'); p += nl
        marker = blob[p]; p += 1
        if marker == 0:
            l, = struct.unpack_from('<I', blob, p); p += 4
            data = blob[p:p + l]; p += l
        else:
            data, p = dec_csv_stream(blob, p)
        items.append((name, data))
    if p != len(blob):
        raise ValueError('sidecar length mismatch: %d != %d' % (p, len(blob)))
    return items

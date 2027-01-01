# -*- coding: utf-8 -*-
"""CSV 语义编码与解码。

本模块实现无外部 IO 的字节级编解码：varint 与 zigzag 整数、列类型判定、
列式 payload 的编码与流式解码。编码结果用于侧文件的压缩候选之一。
"""
import datetime

from .config import MAX_COLUMNS


# ---------------------------------------------------------------- varint helpers
def put_varint(out, n):
    while True:
        b = n & 0x7F
        n >>= 7
        if n:
            out.append(b | 0x80)
        else:
            out.append(b)
            break


def get_varint(b, p):
    n = 0; sh = 0
    while True:
        c = b[p]; p += 1
        n |= (c & 0x7F) << sh
        if not (c & 0x80):
            break
        sh += 7
    return n, p


def zz(n):
    return (n << 1) if n >= 0 else ((-n << 1) - 1)


def unzz(n):
    return (n >> 1) if (n & 1) == 0 else -((n + 1) >> 1)


# ---------------------------------------------------------------- semantic CSV codec
def try_parse_int(v):
    if not v or not v.isdigit():
        return None
    iv = int(v)
    if str(iv).encode() != v:
        return None
    return iv


def try_parse_dec(v, decs):
    neg = v.startswith(b'-')
    s = v[1:] if neg else v
    if b'.' not in s:
        return None
    ip, fp = s.split(b'.', 1)
    if not ip.isdigit() or not fp.isdigit() or len(fp) == 0:
        return None
    decs.add(len(fp))
    iv = int(ip) * (10 ** len(fp)) + int(fp)
    if neg:
        iv = -iv
    return iv


def fmt_dec(iv, d):
    neg = iv < 0
    a = -iv if neg else iv
    pw = 10 ** d
    s = (str(a // pw) + '.' + str(a % pw).zfill(d)).encode()
    return (b'-' + s) if neg else s


def fmt_date(iv):
    y = iv // 10000; m = (iv // 100) % 100; d = iv % 100
    return ('%04d-%02d-%02d' % (y, m, d)).encode()


_EPOCH = datetime.date(1970, 1, 1)


def to_days(iv):
    return (datetime.date(iv // 10000, (iv // 100) % 100, iv % 100) - _EPOCH).days


def from_days(days):
    d = _EPOCH + datetime.timedelta(days=days)
    return d.year * 10000 + d.month * 100 + d.day


def enc_csv(b):
    """将 CSV 内容编码为列式 payload；结构不适合列化时返回 None。

    判定条件包括列数超限、行宽不一致或列内类型混杂。列式编码覆盖整数、
    定点小数与日期三类，日期以相对纪元的序数差分保存，定点小数按尾零
    约简后与精度一并写入，解码时据此无损还原原始文本。
    """
    eol = b'\r\n' if b'\r\n' in b[:400] else b'\n'
    lines = b.split(eol)
    trailing = (len(lines) > 0 and lines[-1] == b'')
    if trailing:
        lines = lines[:-1]
    if len(lines) < 2:
        return None
    hdr = lines[0].split(b',')
    nc = len(hdr)
    if nc > MAX_COLUMNS:
        return None
    rows = [l.split(b',') for l in lines[1:]]
    if any(len(r) != nc for r in rows):
        return None
    n = len(rows)
    kinds = []
    cols_data = []
    for c in range(nc):
        vals = [r[c] for r in rows]
        ne = [v for v in vals if v != b'']
        if not ne:
            kinds.append((0, b'')); cols_data.append(None); continue
        if len(set(ne)) == 1:
            kinds.append((0, ne[0])); cols_data.append(None); continue
        # 整数列判定。
        ok = True
        ivs = []
        for v in vals:
            if v == b'':
                ivs.append(None); continue
            iv = try_parse_int(v)
            if iv is None:
                ok = False; break
            ivs.append(iv)
        if ok:
            kinds.append((1, 0)); cols_data.append(ivs); continue
        # 定点小数列判定。
        decs = set(); ok = True; ivs = []
        for v in vals:
            if v == b'':
                ivs.append(None); continue
            iv = try_parse_dec(v, decs)
            if iv is None or len(decs) > 1:
                ok = False; break
            ivs.append(iv)
        if ok and len(decs) == 1:
            d = decs.pop()
            if all(fmt_dec(iv, d) == v for v, iv in zip([x for x in vals if x != b''], [x for x in ivs if x is not None])):
                # 约简尾零以缩小整数；约简位数随压缩流保存以便无损还原。
                allv = [x for x in ivs if x is not None]
                pw = 10; g = 0
                while pw <= 10 ** d and all(x % pw == 0 for x in allv):
                    g += 1; pw *= 10
                if g > 0:
                    ivs = [None if x is None else x // (10 ** g) for x in ivs]
                kinds.append((2, (d, g))); cols_data.append(ivs); continue
        # 日期列判定。
        ok = True; ivs = []
        for v in vals:
            if v == b'':
                ivs.append(None); continue
            if len(v) == 10 and v[4:5] == b'-' and v[7:8] == b'-' and v[:4].isdigit() and v[5:7].isdigit() and v[8:10].isdigit():
                iv = int(v[:4]) * 10000 + int(v[5:7]) * 100 + int(v[8:10])
                if fmt_date(iv) == v:
                    ivs.append(iv); continue
            ok = False; break
        if ok:
            # 日期需可转换为序数；否则退化为原始字节以保证无损。
            try:
                for x in ivs:
                    if x is not None:
                        to_days(x)
                kinds.append((3, 0)); cols_data.append(ivs); continue
            except ValueError:
                pass
        # 无法归类时保留原始字节。
        kinds.append((4, 0)); cols_data.append(vals)

    out = bytearray()
    flags = (1 if trailing else 0) | (2 if eol == b'\r\n' else 0)
    out.append(flags)
    put_varint(out, nc)
    hb = b','.join(hdr)
    put_varint(out, len(hb)); out += hb
    put_varint(out, n)
    for c in range(nc):
        k, arg = kinds[c]
        out.append(k)
        if k == 0:
            put_varint(out, len(arg)); out += arg
        elif k == 2:
            out.append(arg[0]); out.append(arg[1])
        if k in (1, 2, 3):
            ivs = cols_data[c]
            empt = [i for i, x in enumerate(ivs) if x is None]
            if empt:
                out.append(1)
                bm = bytearray((n + 7) // 8)
                for i in empt:
                    bm[i >> 3] |= 1 << (i & 7)
                out += bm
            else:
                out.append(0)
            prev = 0
            prev_days = 0
            for iv in ivs:
                if iv is None:
                    continue
                if k == 3:
                    dnow = to_days(iv)
                    put_varint(out, zz(dnow - prev_days)); prev_days = dnow
                else:
                    put_varint(out, zz(iv - prev)); prev = iv
        elif k == 4:
            for v in cols_data[c]:
                put_varint(out, len(v)); out += v
    return bytes(out)


def dec_csv_stream(blob, p):
    flags = blob[p]; p += 1
    nc, p = get_varint(blob, p)
    hl, p = get_varint(blob, p)
    hdr = blob[p:p + hl].split(b','); p += hl
    n, p = get_varint(blob, p)
    cols = []
    for c in range(nc):
        k = blob[p]; p += 1
        if k == 0:
            l, p = get_varint(blob, p)
            cols.append(blob[p:p + l]); p += l
        elif k in (1, 2, 3):
            d = 0; g = 0
            if k == 2:
                d = blob[p]; g = blob[p + 1]; p += 2
            has = blob[p]; p += 1
            if has:
                nb = (n + 7) // 8
                bm = blob[p:p + nb]; p += nb
                es = set(i for i in range(n) if (bm[i >> 3] >> (i & 7)) & 1)
            else:
                es = set()
            vals = [None] * n
            prev = 0
            prev_days = 0
            for i in range(n):
                if i in es:
                    vals[i] = b''; continue
                z, p = get_varint(blob, p)
                if k == 3:
                    prev_days += unzz(z)
                    vals[i] = fmt_date(from_days(prev_days))
                else:
                    iv = prev + unzz(z); prev = iv
                    if k == 1:
                        vals[i] = str(iv).encode()
                    else:
                        vals[i] = fmt_dec(iv * (10 ** g), d)
            cols.append(vals)
        elif k == 4:
            vals = []
            for _ in range(n):
                l, p = get_varint(blob, p)
                vals.append(blob[p:p + l]); p += l
            cols.append(vals)
        else:
            raise ValueError('bad kind')
    eol = b'\r\n' if (flags & 2) else b'\n'
    out = bytearray()
    out += b','.join(hdr) + eol
    for i in range(n):
        row = []
        for col in cols:
            row.append(col[i] if isinstance(col, list) else col)
        out += b','.join(row) + eol
    if not (flags & 1):
        out = out[:-len(eol)]
    return bytes(out), p

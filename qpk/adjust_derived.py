# -*- coding: utf-8 -*-
"""adjust 表派生编码：复权因子链式重建。

编码端利用同一股票日线中的除权跳变（``preclose != 前日 close``）推导后复权
因子的递推关系 ``back_t = round6(back_{t-1} * close_{t-1} / preclose_t)``；
前复权因子按 ``fore = round6(back / k_back)``（``k_back`` 为末个派生行的
back）推导，仅对残差与少数显式字段编码。舍入统一采用整数半入
（``(2*num + den) // (2*den)``，等价于十进制 ``ROUND_HALF_UP``）。任何一步
失败（缺日线、格式不符、行序异常、回读不一致）均返回 ``None``，调用方回退
到语义列式编码，保证无损。

全市场打包（``enc_market``）将各文件片段拼入五条同质流后整体压缩::

    b'ADJ2'                          # 市场段魔数
    zz-varint n_files
    n_files × (                      # 文件元数据表
        zz-varint len(code), code    # code 形如 sh600000
        zz-varint flags              # (n_der << 2) | trailing | (crlf << 1)
        zz-varint n_expl             # 日历内非派生行数
        zz-varint n_out              # 日历外行数
        zz-varint anchor             # 首个派生行的 back（1e-6 整数）
        zz-varint k_back             # 末个派生行的 back（1e-6 整数）
    )
    5 × (zz-varint len(comp), comp)  # raw LZMA1，依次为下列五条流

五条流按全市场文件顺序拼接，每个文件的历史行按日期升序写入::

    dates   zz-varint  与上一行日期（yyyymmdd）之差；文件首行为绝对值
    kinds   u8         低 2 位为 sel（0=同 back, 1=同 fore, 2=显式），bit2 为派生行标志
    backs   zz-varint  派生行: back - 链式预测；其他行: 与前行 back 之差
    fores   zz-varint  fore - round_half_up(back * 1e6 / k_back)
    adjfs   zz-varint  仅 sel==2 的行: 与前行 adjustFactor 之差

dates/kinds/backs/fores 每行恰占一个 varint 或一个字节，可按行数定位；adjfs
为变长稀疏流，解码端以全局游标顺序消费。行类别由解码端按日期是否命中除权日
集合自行推导，流中仅存 sel 与派生标志。

日线明文按“命中日期”惰性提取：``_daily_info`` 逐行扫描日线首列日期，
只对 adjust 表中出现的日期解析 close/preclose 并计算除权比率，其余行不解析、
不建对象；编解码两侧共用该函数，保证派生行判定一致。
"""
import lzma
import os

_HEADER = b'code,dividOperateDate,foreAdjustFactor,backAdjustFactor,adjustFactor'
_COLUMNS = 5
_MICRO = 1_000_000
_SEL_SAME_BACK = 0
_SEL_SAME_FORE = 1
_SEL_EXPLICIT = 2
_KIND_DERIVED = 4


def _int(b):
    return int(b.decode('ascii'))


def _put_varint(out, n):
    v = (n << 1) if n >= 0 else ((-n << 1) - 1)
    while True:
        b = v & 0x7F
        v >>= 7
        if v:
            out.append(b | 0x80)
        else:
            out.append(b)
            return


def _get_varint(blob, p):
    v = 0
    shift = 0
    while True:
        c = blob[p]
        p += 1
        v |= (c & 0x7F) << shift
        if not (c & 0x80):
            break
        shift += 7
    n = v >> 1
    return (-n - 1) if (v & 1) else n, p


def _parse_micro(v):
    """解析六位小数文本为 1e-6 整数；非规范表示返回 None。"""
    neg = v.startswith(b'-')
    s = v[1:] if neg else v
    if b'.' not in s:
        return None
    ip, fp = s.split(b'.', 1)
    if not ip.isdigit() or len(fp) != 6 or not fp.isdigit():
        return None
    if ip.startswith(b'0') and len(ip) > 1:
        return None
    iv = _int(ip) * _MICRO + _int(fp)
    return -iv if neg else iv


def _fmt_micro(iv):
    neg = iv < 0
    a = -iv if neg else iv
    return (b'-' if neg else b'') + str(a // _MICRO).encode() + b'.' + str(a % _MICRO).zfill(6).encode()


def _fmt_date(dv):
    return b'%04d-%02d-%02d' % (dv // 10000, (dv // 100) % 100, dv % 100)


def _parse_date(d):
    if len(d) != 10 or d[4:5] != b'-' or d[7:8] != b'-':
        return None
    try:
        return _int(d[:4]) * 10000 + _int(d[5:7]) * 100 + _int(d[8:10])
    except ValueError:
        return None


def _half_up(num, den):
    """正有理数 num/den 的四舍五入（half-up）整数商；den 必须为正。"""
    return (2 * num + den) // (2 * den)


def _load_adj(data):
    """解析 adjust 表，返回 (rows, eol, trailing)；行序必须严格日期升序。"""
    eol = b'\r\n' if data[:400].count(b'\r\n') else b'\n'
    lines = data.split(eol)
    trailing = bool(lines) and lines[-1] == b''
    if trailing:
        lines = lines[:-1]
    if len(lines) < 2 or lines[0] != _HEADER:
        return None
    rows = []
    prev_date = None
    for ln in lines[1:]:
        f = ln.split(b',')
        if len(f) != _COLUMNS:
            return None
        dv = _parse_date(f[1])
        if dv is None or (prev_date is not None and dv <= prev_date):
            return None
        prev_date = dv
        fore = _parse_micro(f[2])
        back = _parse_micro(f[3])
        adjf = _parse_micro(f[4])
        if back is None or back <= 0 or fore is None or adjf is None:
            return None
        rows.append((dv, fore, back, adjf))
    return rows, eol, trailing


def _daily_px(field):
    """日线价格字段 -> 0.01 元整数分；与原 float 解析口径一致，非法返回 None。"""
    try:
        return int(round(float(field.decode('ascii')) * 100))
    except (ValueError, UnicodeDecodeError):
        return None


def _daily_info(daily_path, wanted):
    """扫描日线明文，仅对 wanted 中的日期提取除权跳变。

    wanted: 需要判定的日期整数集合（yyyymmdd）。
    返回 {dv: None 或 (prev_close, preclose)}：dv 命中日线行时出现，值为 None
    表示该日非除权日（preclose == 前日 close），否则给出计算比率所需的两列
    （单位：0.01 元的整数分）。日线缺失、行数不足、命中行或前一行格式异常
    时返回 None。未命中行只比较首列日期，不解析、不校验。
    """
    try:
        with open(daily_path, 'rb') as fi:
            raw = fi.read()
    except OSError:
        return None
    lines = raw.split(b'\n')
    if lines and not lines[-1]:
        lines.pop()
    if len(lines) < 3:
        return None
    keys = {}
    for dv in wanted:
        keys[_fmt_date(dv)] = dv
    info = {}
    # 仅解析日期命中的行（及命中的前一行的 close），其余行停在字节前缀比较。
    hits = [(i, ln) for i, ln in enumerate(lines) if i and ln[:10] in keys]
    for i, ln in hits:
        f = ln.split(b',')
        if len(f) != 14 or not f[5] or not f[6] or f[0] != ln[:10]:
            return None
        close = _daily_px(f[5])
        pc = _daily_px(f[6])
        if close is None or pc is None or close <= 0 or pc <= 0:
            return None
        ratio = None
        if i > 1:
            pf = lines[i - 1].split(b',')
            if len(pf) != 14 or not pf[5]:
                return None
            pclose = _daily_px(pf[5])
            if pclose is None or pclose <= 0:
                return None
            if pc != pclose:
                ratio = (pclose, pc)
        info[keys[ln[:10]]] = ratio
    return info


def _sel_of(adjf, back, fore):
    if adjf == back:
        return _SEL_SAME_BACK
    if adjf == fore:
        return _SEL_SAME_FORE
    return _SEL_EXPLICIT


def _rebuild(code, rows, trailing, eol):
    """按整数行重建 CSV 原文。rows: (dv, fore, back, adjf)。"""
    code_field = code[:2] + b'.' + code[2:]
    out = bytearray(_HEADER + eol)
    for dv, fore, back, adjf in rows:
        out += code_field + b',' + _fmt_date(dv) + b',' + _fmt_micro(fore) + b',' + _fmt_micro(back) + b',' + _fmt_micro(adjf) + eol
    if not trailing:
        out = out[:-len(eol)]
    return bytes(out)


def enc_piece(data, daily_path, code):
    """编码单个 adjust 表为派生片段；返回 (meta, pieces, info) 或 None（回退语义编码）。

    meta: (code, flags, n_expl, n_out, anchor, k_back)
    pieces: (dates, kinds, backs, fores, adjfs) 五条同质 varint/字节流，
    由调用方拼接为全市场级流后统一压缩。
    info: 该文件日期集合在日线中的除权信息，供调用方做片段级回读校验。
    """
    parsed = _load_adj(data)
    if parsed is None:
        return None
    rows, eol, trailing = parsed
    if not rows:
        return None
    info = _daily_info(daily_path, {r[0] for r in rows})
    if info is None:
        return None

    derived_rows = [r for r in rows if info.get(r[0]) is not None]
    if not derived_rows:
        return None
    n_expl = sum(1 for r in rows if r[0] in info and info[r[0]] is None)
    n_out = sum(1 for r in rows if r[0] not in info)
    anchor = derived_rows[0][2]
    k_back = derived_rows[-1][2]

    n_der = 0
    chain_anchor = anchor
    prev_back = anchor
    prev_adjf = 0
    prev_d = None
    s_dates = bytearray()
    s_kinds = bytearray()
    s_backs = bytearray()
    s_fores = bytearray()
    s_adjfs = bytearray()
    for dv, fore, back, adjf in rows:
        _put_varint(s_dates, dv if prev_d is None else dv - prev_d)
        prev_d = dv
        ratio = info.get(dv)
        is_derived = ratio is not None
        if is_derived:
            if n_der == 0:
                back_field = back - anchor  # 首个派生行即锚点，残差恒 0
            else:
                pclose, pc = ratio
                pred = _half_up(chain_anchor * pclose, pc)
                back_field = back - pred
            n_der += 1
            chain_anchor = back  # 链式锚点推进到当前派生行
        else:
            back_field = back - prev_back
        fore_pred = _half_up(back * _MICRO, k_back)
        fore_res = fore - fore_pred
        sel = _sel_of(adjf, back, fore)
        s_kinds.append(sel | (_KIND_DERIVED if is_derived else 0))
        _put_varint(s_backs, back_field)
        _put_varint(s_fores, fore_res)
        if sel == _SEL_EXPLICIT:
            _put_varint(s_adjfs, adjf - prev_adjf)
        prev_back = back
        prev_adjf = adjf

    flags = (n_der << 2) | (1 if trailing else 0) | ((1 if eol == b'\r\n' else 0) << 1)
    meta = (code, flags, n_expl, n_out, anchor, k_back)
    return meta, (bytes(s_dates), bytes(s_kinds), bytes(s_backs), bytes(s_fores), bytes(s_adjfs)), info


def dec_piece(meta, pieces, info, adjfs_state=None):
    """按 meta 从五流片段重建单个 adjust 表原文。

    pieces: (dates, kinds, backs, fores) 为本文件对应的 memoryview 切片；
    adjfs 为全市场 memoryview，adjfs_state 为 ``[pos]`` 游标（仅 sel==2 行
    有字段，按全市场顺序连续消费）；为 None 时从 adjfs 起点读取且不外推。
    info 为 ``_daily_info`` 返回值。返回 (content, adjfs_consumed)；adjfs_state
    为 None 时 consumed 恒 0。
    """
    code_b, flags, n_expl, n_out, anchor, k_back = meta
    dates, kinds, backs, fores, adjfs = pieces
    n_der = flags >> 2
    trailing = bool(flags & 1)
    eol = b'\r\n' if (flags & 2) else b'\n'

    rows = []
    n_der_seen = 0
    prev_d = None
    prev_back = anchor
    prev_adjf = 0
    pd = pb = pf = 0  # dates/backs/fores 三条流各自独立游标（每行恰一个 varint）
    a0 = adjfs_state[0] if adjfs_state is not None else 0
    ap = a0
    for _ in range(n_der + n_expl + n_out):
        dv, pd = _get_varint(dates, pd)
        dv = dv if prev_d is None else dv + prev_d
        prev_d = dv
        kind = kinds[len(rows)]
        sel = kind & 0x3
        is_derived = bool(kind & _KIND_DERIVED)
        field, pb = _get_varint(backs, pb)
        if is_derived:
            if n_der_seen == 0:
                back = anchor + field
            else:
                ratio = info.get(dv) if info is not None else None
                if ratio is None:
                    raise ValueError('adjust derived decode: missing daily ratio for %d' % dv)
                pclose, pc = ratio
                back = _half_up(anchor * pclose, pc) + field
            n_der_seen += 1
            anchor = back  # 链式锚点推进到当前派生行
        else:
            back = prev_back + field
        prev_back = back
        fore_pred = _half_up(back * _MICRO, k_back)
        fore_res, pf = _get_varint(fores, pf)
        fore = fore_pred + fore_res
        if sel == _SEL_SAME_BACK:
            adjf = back
        elif sel == _SEL_SAME_FORE:
            adjf = fore
        else:
            adjf_delta, ap = _get_varint(adjfs, ap)
            adjf = prev_adjf + adjf_delta
        prev_adjf = adjf
        rows.append((dv, fore, back, adjf))
    if n_der_seen != n_der:
        raise ValueError('adjust derived row counts mismatch')
    content = _rebuild(code_b, rows, trailing, eol)
    consumed = (ap - a0) if adjfs_state is not None else 0
    return content, consumed


def _stream_len(blob, p, count):
    """从 p 起连续读 count 个 varint，返回流结束位置。"""
    for _ in range(count):
        _, p = _get_varint(blob, p)
    return p


def _decode_dates(stream, pos, count):
    """解码 count 个差分日期，返回 (日期列表, 结束位置)。"""
    out = []
    prev = None
    for _ in range(count):
        delta, pos = _get_varint(stream, pos)
        dv = delta if prev is None else prev + delta
        prev = dv
        out.append(dv)
    return out, pos


# ---------------------------------------------------------------- market-level packing

MARKET_MAGIC = b'ADJ2'
_LZ_RAW_FILTERS = [{'id': lzma.FILTER_LZMA1, 'preset': 9 | lzma.PRESET_EXTREME}]


def _lz_raw(data):
    if not data:
        return b''
    return lzma.compress(data, format=lzma.FORMAT_RAW, filters=_LZ_RAW_FILTERS)


def _lz_raw_dec(data):
    if not data:
        return b''
    return lzma.decompress(data, format=lzma.FORMAT_RAW, filters=_LZ_RAW_FILTERS)


def _vbytes(n):
    v = (n << 1) if n >= 0 else ((-n << 1) - 1)
    b = bytearray()
    while True:
        x = v & 0x7F
        v >>= 7
        if v:
            b.append(x | 0x80)
        else:
            b.append(x)
            return bytes(b)


def enc_market(adj_items, daily_dir):
    """全市场级 adjust 派生编码。

    adj_items: [(name, data)]，name 形如 ``股市/adjust/adj_{code}.csv``（源文件相对名）。
    daily_dir: 日线明文目录（含 ``d_{code}.csv``）。
    返回 (names, blob)：names 为成功派生的文件名（从侧包 items 移除，由 blob
    重建）；每个片段编码后立即用自身流片段与日线信息回读校验，任一文件不一致
    则整体返回 None（全部回退原路径）。
    """
    metas = []
    streams = [bytearray(), bytearray(), bytearray(), bytearray(), bytearray()]
    names = []
    for name, data in adj_items:
        code = os.path.basename(name)[len('adj_'):-len('.csv')].encode('ascii')
        piece = enc_piece(data, os.path.join(daily_dir, 'd_%s.csv' % code.decode('ascii')), code)
        if piece is None:
            continue
        meta, pieces, info = piece
        views = tuple(memoryview(p) for p in pieces)
        content, _ = dec_piece(meta, views, info)
        if content != data:
            return None
        metas.append(meta)
        names.append(name)
        for i in range(5):
            streams[i] += pieces[i]
    if not metas:
        import sys
        print('[adjust_derived] no derivable files', file=sys.stderr)
        return None
    out = bytearray(MARKET_MAGIC)
    out += _vbytes(len(metas))
    for code, flags, n_expl, n_out, anchor, k_back in metas:
        out += _vbytes(len(code)) + code
        out += _vbytes(flags)
        out += _vbytes(n_expl)
        out += _vbytes(n_out)
        out += _vbytes(anchor)
        out += _vbytes(k_back)
    for i in range(5):
        comp = _lz_raw(bytes(streams[i]))
        out += _vbytes(len(comp)) + comp
    return names, bytes(out)


def dec_market(blob, daily_dir):
    """解码市场段，返回 {'adjust/adj_<code>.csv': content}。"""
    if blob[:4] != MARKET_MAGIC:
        raise ValueError('adjust market magic mismatch')
    p = 4
    n_files, p = _get_varint(blob, p)
    metas = []
    for _ in range(n_files):
        clen, p = _get_varint(blob, p)
        code = blob[p:p + clen]; p += clen
        flags, p = _get_varint(blob, p)
        n_expl, p = _get_varint(blob, p)
        n_out, p = _get_varint(blob, p)
        anchor, p = _get_varint(blob, p)
        k_back, p = _get_varint(blob, p)
        metas.append((code, flags, n_expl, n_out, anchor, k_back))
    streams = []
    for _ in range(5):
        l, p = _get_varint(blob, p)
        streams.append(memoryview(_lz_raw_dec(blob[p:p + l]))); p += l
    s_dates, s_kinds, s_backs, s_fores, s_adjfs = streams
    result = {}
    d_pos = k_pos = b_pos = f_pos = 0
    adjfs_state = [0]
    for meta in metas:
        code, flags, n_expl, n_out, a, kb = meta
        n_rows = (flags >> 2) + n_expl + n_out
        dvs, d_end = _decode_dates(s_dates, d_pos, n_rows)
        b_end = _stream_len(s_backs, b_pos, n_rows)
        f_end = _stream_len(s_fores, f_pos, n_rows)
        code_s = code.decode('ascii')
        daily_path = os.path.join(daily_dir, 'd_%s.csv' % code_s)
        info = _daily_info(daily_path, set(dvs))
        if info is None:
            raise ValueError('adjust derived decode: daily plaintext unavailable')
        content, a_used = dec_piece(
            meta,
            (s_dates[d_pos:d_end], s_kinds[k_pos:k_pos + n_rows],
             s_backs[b_pos:b_end], s_fores[f_pos:f_end], s_adjfs),
            info, adjfs_state,
        )
        adjfs_state[0] += a_used
        result['adjust/adj_%s.csv' % code_s] = content
        d_pos, k_pos, b_pos, f_pos = d_end, k_pos + n_rows, b_end, f_end
    return result

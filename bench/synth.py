# -*- coding: utf-8 -*-
"""合成 A 股日线数据集生成器。

生成结构与真实行情数据一致的合成语料：14 列日线 CSV（gzip 容器）、复权
因子表、交易日历与股票列表。生成器按压缩引擎的语义规则构造数据——除权日
按后复权因子链式关系生成、涨跌幅按两条舍入管线生成、换手率按股本与年代
粒度取整生成——使各条派生通道在合成集上真实命中，基准结果因此可复现真实
数据上的压缩行为。

统计特征（价格随机游走、成交量对数正态、涨跌停与停牌占比、尾数偏斜等）
取公开市场常识量级；生成过程完全确定性，同一参数与随机种子得到字节相同
的数据集。

用法：
    python bench/synth.py --out <输出目录> [--stocks 1200] [--start 2015-01-01]
                          [--end 2024-12-31] [--seed 42]
"""
import argparse
import gzip
import io
import math
import os
import random
import struct
from datetime import date, timedelta

DAILY_HEADER = 'date,code,open,high,low,close,preclose,volume,amount,adjustflag,turn,tradestatus,pctChg,isST'
ADJ_HEADER = 'code,dividOperateDate,foreAdjustFactor,backAdjustFactor,adjustFactor'

# 与 core/src/config.rs 的 CUT_INDEX_KEY 一致：创业板涨跌停幅度的分界日。
CUT_DATE = 20200824
MICRO = 1_000_000
# 市场根目录名：与解压布局一致（qpk.config.MARKET_DIR）。
MARKET_DIR = '股市'
# 市场根目录名：与解压布局一致（qpk.config.MARKET_DIR）。
MARKET_DIR = '股市'


# --------------------------------------------------------------------------
# 引擎公式镜像（与 core/src/transform.rs 逐位一致，供生成端使用）
# --------------------------------------------------------------------------
def half_up(num, den):
    """正整数有理数 num/den 的四舍五入；den > 0。"""
    return (2 * num + den) // (2 * den)


def pct_pred4(c, pc):
    """4 位小数管线：round_half_up((c-pc)*1e6/pc) * 100。"""
    n = (c - pc) * MICRO
    q = half_up(n, pc) if n >= 0 else -half_up(-n, pc)
    return q * 100


def f32(x):
    return struct.unpack('<f', struct.pack('<f', x))[0]


def pct_pred6(c, pc):
    """6 位小数管线：f32 域计算涨跌幅后取整到 1e-6。"""
    a = f32(c / 100.0)
    b = f32(pc / 100.0)
    v = f32((a - b) / b * 100.0)
    x = v * 1e6
    return int(math.floor(x + 0.5)) if x >= 0 else -int(math.floor(-x + 0.5))


def pred_turn(v, s, g):
    """换手率：round(v * 1e8 / (s * g)) * g（1e-6 百分比单位）。"""
    if s <= 0 or v <= 0:
        return 0
    num = 2 * v * 100_000_000
    den = 2 * s * g
    return (num + den // 2) // den * g


def limit_pct(code, st, ymd):
    """涨跌停幅度：北交所 30%、科创板 20%、创业板按分界日 20%/10%、ST 5%、其余 10%。"""
    ex, num = code[:2], code[3:]
    if ex == 'bj':
        return 30
    if ex == 'sh' and num.startswith('688'):
        return 20
    if ex == 'sz' and (num.startswith('300') or num.startswith('301')):
        return 20 if ymd >= CUT_DATE else 10
    return 5 if st else 10


def lim_price(pc, p, up):
    """涨跌停参考价：round_half_up(pc * (100 ± p) / 100)。"""
    if up:
        return (pc * (100 + p) + 50) // 100
    return max(1, (pc * (100 - p) + 50) // 100)


# --------------------------------------------------------------------------
# 文本格式化（与 core/src/format.rs 的输出一致）
# --------------------------------------------------------------------------
def fmt_price(cents):
    """分 -> 四位小数文本（末两位恒为 0）。"""
    return '%d.%02d00' % (cents // 100, cents % 100)


def fmt_micro(v):
    """1e-6 整数 -> 六位小数文本。"""
    neg = v < 0
    a = -v if neg else v
    s = '%d.%06d' % (a // MICRO, a % MICRO)
    return ('-' + s) if neg else s


def build_calendar(start, end):
    """交易日序列：周一至周五，剔除一组固定节假日近似。"""
    holidays = set()
    for y in range(start.year, end.year + 1):
        holidays.add(date(y, 1, 1))
        holidays.update(date(y, 5, d) for d in (1, 2, 3))
        holidays.update(date(y, 10, d) for d in range(1, 8))
    days = []
    d = start
    while d <= end:
        if d.weekday() < 5 and d not in holidays:
            days.append(d)
        d += timedelta(days=1)
    return days


def ymd(d):
    return d.year * 10000 + d.month * 100 + d.day


# 板块代码池：（交易所前缀，起始编号，编号跨度）
POOLS = (
    ('sh', 600000, 1000),
    ('sz', 1, 3000),
    ('sz', 300000, 2000),
    ('sh', 688000, 1000),
    ('bj', 830000, 1000),
)


def make_codes(rng, n):
    """按板块权重分配不重复代码。"""
    per = (n + len(POOLS) - 1) // len(POOLS)
    codes = []
    for ex, base, span in POOLS:
        take = min(per, span)
        for off in rng.sample(range(span), take):
            codes.append('%s.%06d' % (ex, base + off))
    return sorted(codes[:n])


def write_gz(path, data):
    """gzip 容器写入；mtime 固定为 0 保证输出字节确定。"""
    buf = io.BytesIO()
    with gzip.GzipFile(fileobj=buf, mode='wb', compresslevel=9, mtime=0) as gz:
        gz.write(data)
    with open(path, 'wb') as f:
        f.write(buf.getvalue())


class StockGen:
    """单只股票的日线与复权序列。

    行记录先以结构化形式生成，复权链在全部行确定后统一计算，最后渲染为
    CSV 文本。行类别：
      - 普通行：完整 14 列；
      - 缺失行：停牌（量额换手涨跌幅为空，价格为当日参考序列）；
      - 例外行：整行停牌（全列空）或非规范价格，压缩器按原样字节保存。
    """

    def __init__(self, code, cal, rng, ipo_idx):
        self.code = code
        self.cal = cal
        self.rng = rng
        self.ipo = ipo_idx
        self.shares = rng.randrange(3, 30) * 10 ** 8
        self.st_until = -1

    def _walk(self, ref, sigma):
        r = self.rng.gauss(0.0003, sigma)
        return max(1, half_up(ref * (1_000_000 + int(r * 1_000_000)), 1_000_000))

    def gen(self):
        rng = self.rng
        n = len(self.cal) - self.ipo
        # 除权日与例外行下标：例外行避开除权日及其前一行，
        # 否则除权行的"前一日收盘"解析会失败，导致整只股票不可派生。
        n_div = max(1, min(10, int(rng.expovariate(1 / 4.0)) + 1))
        slots = list(range(max(3, n // 12), n - 2))
        div_idx = sorted(rng.sample(slots, min(n_div, len(slots)))) if slots else [n - 3]
        banned = set()
        for i in div_idx:
            banned.update((i, i - 1, i + 1))
        pool = [i for i in range(1, n - 1) if i not in banned]
        exc_idx = set(rng.sample(pool, min(len(pool), max(1, n // 800))))
        offgrid_idx = set(rng.sample(pool, min(2, len(pool)))) - exc_idx

        records = []
        prev_close = self._walk(rng.randint(200, 8000), 0.0)
        prev_vol = rng.randrange(2, 20) * 10 ** 5
        div_set = set(div_idx)
        for k in range(self.ipo, len(self.cal)):
            i = k - self.ipo
            d = self.cal[k]
            dv = d.isoformat()
            y = ymd(d)
            if i >= self.st_until and i > 0 and rng.random() < 0.0005:
                self.st_until = i + rng.randint(60, 400)
            st = 1 if i < self.st_until else 0
            p = limit_pct(self.code, st, y)

            if i in exc_idx:
                records.append({'kind': 'raw', 'date': dv,
                                'text': '%s,%s,,,,,,,,3,,0,,0' % (dv, self.code)})
                continue

            if i == 0:
                preclose = prev_close
            elif i in div_set:
                ratio = rng.uniform(0.02, 0.12)
                preclose = max(1, half_up(prev_close * (1_000_000 - int(1_000_000 * ratio)), 1_000_000))
                if preclose == prev_close:
                    preclose = max(1, preclose - 1)
            else:
                preclose = prev_close

            # 收盘：日收益率截断到涨跌停幅度内，保证价格过程长期有界；
            # 极端日按概率精确落在涨跌停参考价上，使限价通道自然命中。
            u = rng.random()
            if u < 0.015:
                close = lim_price(preclose, p, True) if rng.random() < 0.8 else self._walk(preclose, 0.004)
            elif u < 0.024:
                close = lim_price(preclose, p, False) if rng.random() < 0.8 else self._walk(preclose, 0.004)
            else:
                ret = max(-p / 100.0, min(p / 100.0, rng.gauss(0.0003, 0.015)))
                close = max(1, min(50000, half_up(preclose * (1_000_000 + int(ret * 1_000_000)), 1_000_000)))
            open_ = self._walk(preclose, 0.007)
            hi = max(open_, close) + rng.randint(0, max(1, preclose // 80))
            lo = max(1, min(open_, close) - rng.randint(0, max(1, preclose // 80)))
            prev_close = close

            if i in offgrid_idx:
                # 非规范价格：close 末位小数破坏 0.01 元格约定，整行转例外通道
                #（列数保持 14，保证其后续行的"前一行"仍可正常解析）。
                text = ','.join((dv, self.code, fmt_price(open_), fmt_price(hi),
                                 fmt_price(lo), fmt_price(close)[:-1] + '5',
                                 fmt_price(preclose), '', '', '3', '', '1', '', '0'))
                records.append({'kind': 'raw', 'date': dv, 'text': text})
                continue

            scale = 1.0 + 2.5 * abs((close - preclose) / max(preclose, 1))
            vol = int(min(8e7, prev_vol * math.exp(rng.gauss(0, 0.55)) * scale)) + rng.randrange(1, 100)
            if rng.random() < 0.85:
                vol = max(100, vol // 100 * 100)
            prev_vol = max(1000, vol)

            if rng.random() < 0.0015:
                records.append({'kind': 'miss', 'date': dv, 'o': open_, 'h': hi, 'l': lo,
                                'c': close, 'pc': preclose, 'st': st})
                continue

            # 成交额：独立 VWAP 估计乘以成交量，与引擎预测器统计独立，
            # 保留与真实数据同量级的残差。
            vwap = (hi + lo + 2 * close) / 4.0 * (1.0 + rng.gauss(0, 0.002))
            amt = max(100, int(vwap * vol))
            p0 = {2014: 0.9, 2015: 0.9, 2016: 0.85}.get(d.year, 0.2 if d.year >= 2021 else 0.45)
            if rng.random() < p0:
                amt = amt // 100 * 100

            g = 100 if d.year >= 2022 else 1
            turn = '' if rng.random() < 0.03 else fmt_micro(pred_turn(vol, self.shares, g))

            pu = rng.random()
            if pu < 0.001:
                pct = ''
            elif pu < 0.82:
                pct = fmt_micro(pct_pred4(close, preclose))
            elif pu < 0.995:
                pct = fmt_micro(pct_pred6(close, preclose))
            else:
                pct = fmt_micro(pct_pred6(close, preclose) + rng.choice((-3, -2, -1, 1, 2, 3)))

            records.append({'kind': 'norm', 'date': dv, 'ymd': y, 'o': open_, 'h': hi,
                            'l': lo, 'c': close, 'pc': preclose, 'vol': vol, 'amt': amt,
                            'turn': turn, 'st': st, 'pct': pct})

        # ---- 复权因子链 ----
        # 派生行 = 除权行（preclose != 前行 close）；back 逐行链式推进；
        # 派生行之外的日历内行沿用当前链值；上市前行（日历外）取 1.000000。
        derived = [i for i, r in enumerate(records) if i in div_set]
        back = MICRO
        backs = {}
        for j, i in enumerate(derived):
            if j > 0:
                prev_r = records[derived[j - 1]]
                cur = records[i]
                back = half_up(back * prev_r['c'], cur['pc'])
            backs[i] = back
        k_back = backs[derived[-1]]
        # 复权表形态对齐真实数据：派生行为主体，另补少量日历内非派生行
        # （expl 路径）与上市前日历外行（out 路径）。补样行的前一行不能是
        # 例外行，否则该行在日线中的"前一日收盘"无法解析。
        non_der = [i for i, r in enumerate(records)
                   if r['kind'] != 'raw' and i not in backs
                   and (i == 0 or records[i - 1]['kind'] != 'raw')]
        extra = set(rng.sample(non_der, min(3, len(non_der)))) if non_der else set()
        adj_rows = []
        for i in sorted(derived + list(extra)):
            r = records[i]
            if i in backs:
                b = backs[i]
            elif i < derived[0]:
                b = MICRO
            else:
                b = backs[max(j for j in derived if j < i)]
            fore = half_up(b * MICRO, k_back)
            if rng.random() < 0.03:
                fore += rng.choice((-3, -2, -1, 1, 2, 3))
            u = rng.random()
            if u < 0.45:
                adjf = b
            elif u < 0.80:
                adjf = fore
            else:
                adjf = b + rng.choice((-4096, -1024, 1024, 4096))
            adj_rows.append((r['date'], fore, b, adjf))
        # 上市前的日历日作为日历外行补样（back 恒为 1.000000）。
        pre = [self.cal[self.ipo - 1 - t] for t in range(min(2, self.ipo))]
        for d in pre:
            fore = half_up(MICRO * MICRO, k_back)
            adj_rows.append((d.isoformat(), fore, MICRO, fore))
        adj_rows.sort(key=lambda r: r[0])

        return records, adj_rows

    def render_daily(self, records):
        lines = [DAILY_HEADER]
        for r in records:
            if r['kind'] == 'raw':
                lines.append(r['text'])
                continue
            f = [r['date'], self.code, fmt_price(r['o']), fmt_price(r['h']),
                 fmt_price(r['l']), fmt_price(r['c']), fmt_price(r['pc'])]
            if r['kind'] == 'miss':
                # 停牌行：价格保留当日参考序列，量额换手涨跌幅为空
                f += ['', '', '3', '', '0', '']
            else:
                f += [str(r['vol']), fmt_price(r['amt']), '3', r['turn'], '1', r['pct']]
            f.append(str(r['st']))
            lines.append(','.join(f))
        return '\r\n'.join(lines) + '\r\n'

    @staticmethod
    def render_adjust(code, adj_rows):
        lines = [ADJ_HEADER]
        for dt, fo, ba, af in adj_rows:
            lines.append('%s,%s,%s,%s,%s' % (code, dt, fmt_micro(fo), fmt_micro(ba), fmt_micro(af)))
        return '\r\n'.join(lines) + '\r\n'


def main(argv=None):
    ap = argparse.ArgumentParser(description='生成合成 A 股日线数据集')
    ap.add_argument('--out', required=True, help='输出目录')
    ap.add_argument('--stocks', type=int, default=1200)
    ap.add_argument('--start', default='2015-01-01')
    ap.add_argument('--end', default='2024-12-31')
    ap.add_argument('--seed', type=int, default=42)
    args = ap.parse_args(argv)

    rng = random.Random(args.seed)
    start = date.fromisoformat(args.start)
    end = date.fromisoformat(args.end)
    cal = build_calendar(start, end)
    assert len(cal) > 300, 'calendar too short'

    # 目录布局与解压产物一致：市场目录下分 daily / adjust，根级为参考表。
    mkt = os.path.join(args.out, MARKET_DIR)
    daily_dir = os.path.join(mkt, 'daily')
    adj_dir = os.path.join(mkt, 'adjust')
    os.makedirs(daily_dir, exist_ok=True)
    os.makedirs(adj_dir, exist_ok=True)

    codes = make_codes(rng, args.stocks)
    total_rows = 0
    for idx, code in enumerate(codes):
        ipo = rng.randrange(0, max(1, len(cal) // 2))
        sg = StockGen(code, cal, rng, ipo)
        records, adj_rows = sg.gen()
        tag = code.replace('.', '')
        write_gz(os.path.join(daily_dir, 'd_%s.csv.gz' % tag),
                 sg.render_daily(records).encode('ascii'))
        write_gz(os.path.join(adj_dir, 'adj_%s.csv.gz' % tag),
                 sg.render_adjust(code, adj_rows).encode('ascii'))
        total_rows += len(records)
        if (idx + 1) % 100 == 0:
            print('  synth %d/%d stocks, %d rows' % (idx + 1, len(codes), total_rows))

    cal_csv = 'date\r\n' + '\r\n'.join(d.isoformat() for d in cal) + '\r\n'
    write_gz(os.path.join(mkt, 'trade_dates.csv.gz'), cal_csv.encode('ascii'))
    basic = 'code,name,board,list_date\r\n' + '\r\n'.join(
        '%s,SYN%04d,%s,%s' % (c, i, c[:2], cal[0].isoformat()) for i, c in enumerate(codes)) + '\r\n'
    write_gz(os.path.join(mkt, 'stock_basic.csv.gz'), basic.encode('ascii'))
    print('done: %d stocks, %d rows, calendar %d days -> %s' % (len(codes), total_rows, len(cal), args.out))


if __name__ == '__main__':
    main()

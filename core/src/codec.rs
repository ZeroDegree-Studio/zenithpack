//! 区间编码核心：比特模型、符号模型、区间编码器/解码器与整数编码。
//!
//! 本模块实现 QPK1 使用的二进制区间编码。域固定为 4096、renormalization
//! 阈值为 `1<<24`、flush 固定 5 次；这些数值是码流契约，改动会破坏兼容。
//! 编码与解码两侧共用同一套模型自适应规则，避免实现漂移。

use crate::config::{ADAPT_BITS, CODE_SHIFT, RESYNC_LIMIT};

/// 二进制概率模型，`p` 为符号 0 的概率，取值域 [1, 4095]。
#[derive(Clone, Copy)]
pub struct Bit {
    pub p: u16,
}

impl Bit {
    #[inline]
    pub fn new() -> Self {
        Bit { p: 2048 }
    }
}

/// 多符号概率模型。字母表大小 `n` 与初始等概率计数 `c[i]=1` 共同决定初始概率，
/// 修改 `n` 即改变码流。
pub struct Sym {
    pub c: [u16; 128],
    pub n: u32,
    pub total: u32,
}

impl Sym {
    pub fn new(n: u32) -> Self {
        let mut c = [0u16; 128];
        for i in 0..n as usize {
            c[i] = 1;
        }
        Sym { c, n, total: n }
    }

    #[inline]
    fn upd(&mut self, s: usize) {
        self.c[s] += 1;
        self.total += 1;
        // 达到阈值后统一右移一位重归一化；该阈值是码流不变量。
        if self.total >= RESYNC_LIMIT {
            let mut t = 0u32;
            for i in 0..self.n as usize {
                self.c[i] = (self.c[i] + 1) >> 1;
                t += self.c[i] as u32;
            }
            self.total = t;
        }
    }
}

pub struct REnc {
    low: u64,
    range: u32,
    cache: u8,
    cache_size: u64,
    pub out: Vec<u8>,
    pub cur: usize,
}

impl REnc {
    pub fn new() -> Self {
        REnc { low: 0, range: 0xFFFF_FFFF, cache: 0, cache_size: 1, out: Vec::new(), cur: 0 }
    }

    fn shift_low(&mut self) {
        // 低 32 位溢出或低于阈值时触发进位传播；边界判定是 range coder 核心。
        if (self.low as u32) < 0xFF00_0000 || (self.low >> 32) != 0 {
            let mut temp = self.cache;
            let carry = (self.low >> 32) as u8;
            loop {
                self.out.push(temp.wrapping_add(carry));
                temp = 0xFF;
                self.cache_size -= 1;
                if self.cache_size == 0 {
                    break;
                }
            }
            self.cache = ((self.low >> 24) & 0xFF) as u8;
        }
        self.cache_size += 1;
        self.low = ((self.low as u32) << 8) as u64;
    }

    #[inline]
    pub fn encode(&mut self, start: u32, size: u32, total: u32) {
        self.range /= total;
        self.low += (start as u64) * (self.range as u64);
        self.range *= size;
        while self.range < (1 << 24) {
            self.range <<= 8;
            self.shift_low();
        }
    }

    pub fn flush(&mut self) {
        for _ in 0..5 {
            self.shift_low();
        }
    }
}

pub struct RDec<'a> {
    code: u32,
    range: u32,
    buf: &'a [u8],
    pos: usize,
}

impl<'a> RDec<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        let mut d = RDec { code: 0, range: 0xFFFF_FFFF, buf, pos: 0 };
        for _ in 0..5 {
            d.code = (d.code << 8) | (d.next() as u32);
        }
        d
    }

    #[inline]
    fn next(&mut self) -> u8 {
        // 越过尾部时补 0，决定尾字节解码行为，不得改变。
        let b = if self.pos < self.buf.len() { self.buf[self.pos] } else { 0 };
        self.pos += 1;
        b
    }

    #[inline]
    pub fn get(&mut self, total: u32) -> u32 {
        self.range /= total;
        let v = self.code / self.range;
        // 钳制到 total-1 是解码防御不变量，合法码流不触达。
        if v >= total { total - 1 } else { v }
    }

    #[inline]
    pub fn decode_sym(&mut self, start: u32, size: u32) {
        self.code -= start * self.range;
        self.range *= size;
        while self.range < (1 << 24) {
            self.code = (self.code << 8) | (self.next() as u32);
            self.range <<= 8;
        }
    }
}

pub trait Op {
    fn bit(&mut self, m: &mut Bit, b: u32) -> u32;
    fn sym(&mut self, m: &mut Sym, s: u32) -> u32;
    fn rawbit(&mut self, b: u32) -> u32;
    #[inline]
    fn stream(&mut self, _s: usize) {}
}

impl Op for REnc {
    #[inline]
    fn bit(&mut self, m: &mut Bit, b: u32) -> u32 {
        let p = m.p as u32;
        let sh = CODE_SHIFT;
        if b == 0 {
            self.encode(0, p, 4096);
            m.p += ((4096 - p) >> sh) as u16;
        } else {
            self.encode(p, 4096 - p, 4096);
            m.p -= m.p >> sh;
        }
        b
    }

    #[inline]
    fn sym(&mut self, m: &mut Sym, s: u32) -> u32 {
        let s = s as usize;
        assert!(
            s < m.n as usize,
            "symbol {} exceeds alphabet {} in stream '{}'",
            s,
            m.n,
            Stream::NAMES.get(self.cur).copied().unwrap_or("<unknown>")
        );
        let mut cum = 0u32;
        for i in 0..s {
            cum += m.c[i] as u32;
        }
        self.encode(cum, m.c[s] as u32, m.total);
        m.upd(s);
        s as u32
    }

    #[inline]
    fn rawbit(&mut self, b: u32) -> u32 {
        if b == 0 {
            self.encode(0, 2048, 4096);
        } else {
            self.encode(2048, 2048, 4096);
        }
        b
    }

    #[inline]
    fn stream(&mut self, s: usize) {
        self.cur = s;
    }
}

impl<'a> Op for RDec<'a> {
    #[inline]
    fn bit(&mut self, m: &mut Bit, _b: u32) -> u32 {
        let p = m.p as u32;
        let v = self.get(4096);
        let sh = CODE_SHIFT;
        if v < p {
            self.decode_sym(0, p);
            m.p += ((4096 - p) >> sh) as u16;
            0
        } else {
            self.decode_sym(p, 4096 - p);
            m.p -= m.p >> sh;
            1
        }
    }

    #[inline]
    fn sym(&mut self, m: &mut Sym, _s: u32) -> u32 {
        let v = self.get(m.total);
        let mut cum = 0u32;
        let mut s = 0usize;
        loop {
            let f = m.c[s] as u32;
            if v < cum + f {
                break;
            }
            cum += f;
            s += 1;
            if s >= m.n as usize {
                s -= 1;
                cum -= f;
                break;
            }
        }
        self.decode_sym(cum, m.c[s] as u32);
        m.upd(s);
        s as u32
    }

    #[inline]
    fn rawbit(&mut self, _b: u32) -> u32 {
        let v = self.get(4096);
        if v < 2048 {
            self.decode_sym(0, 2048);
            0
        } else {
            self.decode_sym(2048, 2048);
            1
        }
    }
}

#[inline]
pub fn bitlen(v: u64) -> usize {
    if v == 0 { 0 } else { 64 - v.leading_zeros() as usize }
}

/// 尾数与长度编码的比特模型表规模：长度位 k ∈ [0,64]，每段 64 个位置。
pub const MANT_SIZE: usize = 65 * 64;

/// 编码无符号整数：先编码长度 `k`，再按位置编码各有效位。
/// `k` 钳制到 63 以避免长度 64 越界访问符号表；合法数据的长度位远小于该界。
#[inline]
pub fn code_uint<O: Op>(op: &mut O, b: &mut Sym, m: &mut [Bit], v: u64) -> u64 {
    let k = bitlen(v).min(63);
    let k = op.sym(b, k as u32) as usize;
    if k == 0 {
        return 0;
    }
    let mut r: u64 = 1u64 << (k - 1);
    for i in (0..k - 1).rev() {
        let p = k - 2 - i;
        let bit = ((v >> i) & 1) as u32;
        let bv = if p < ADAPT_BITS { op.bit(&mut m[k * 64 + p], bit) } else { op.rawbit(bit) };
        r |= (bv as u64) << i;
    }
    r
}

/// 编码有符号整数：与 `code_uint` 仅多一位符号位，其余逻辑相同。
/// `k<=63` 保证 `r as i64` 非负语义，取负不会反转。
#[inline]
pub fn code_int<O: Op>(op: &mut O, b: &mut Sym, m: &mut [Bit], sg: &mut Bit, v: i64) -> i64 {
    let a = v.unsigned_abs();
    let k = bitlen(a).min(63);
    let k = op.sym(b, k as u32) as usize;
    if k == 0 {
        return 0;
    }
    let s = op.bit(sg, if v < 0 { 1 } else { 0 });
    let mut r: u64 = 1u64 << (k - 1);
    for i in (0..k - 1).rev() {
        let p = k - 2 - i;
        let bit = ((a >> i) & 1) as u32;
        let bv = if p < ADAPT_BITS { op.bit(&mut m[k * 64 + p], bit) } else { op.rawbit(bit) };
        r |= (bv as u64) << i;
    }
    if s == 1 { -(r as i64) } else { r as i64 }
}

/// 流的枚举，`as usize` 得到统计索引；数值顺序 0..=14 是码流契约，不可重排。
#[derive(Clone, Copy)]
pub enum Stream {
    NRows = 0,
    Date = 1,
    Seg = 2,
    Pc = 3,
    Close = 4,
    Open = 5,
    High = 6,
    Low = 7,
    Ts = 8,
    St = 9,
    Flag = 10,
    Vol = 11,
    Amt = 12,
    Turn = 13,
    Pct = 14,
}

impl Stream {
    pub const COUNT: usize = 15;
    pub const NAMES: [&'static str; Self::COUNT] = [
        "nrows", "dates", "segments", "preclose", "close", "open", "high", "low", "tradestatus", "isST", "flags",
        "volume", "amount", "turn", "pctChg",
    ];
}

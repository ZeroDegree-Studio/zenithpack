//! 解析逻辑（编码侧）：日期键、价格/百分比/成交量解析与日线行解析。
//!
//! 解析中的规范化回读校验决定哪些行列被标记为异常并原样保存，
//! 直接影响 exception 集合与还原文本，属格式兼容点，判定规则不可改动。

use std::collections::HashMap;

use crate::format::{write_micro, write_price, write_u64};
use crate::model::Cols;

/// 空字段占位切片，用于栈上定长字段数组。
const EMPTY: &[u8] = &[];

#[inline]
pub fn date_key(f: &[u8]) -> Option<u32> {
    if f.len() != 10 || f[4] != b'-' || f[7] != b'-' {
        return None;
    }
    let mut y = 0u32;
    for &c in &f[0..4] {
        if !c.is_ascii_digit() {
            return None;
        }
        y = y * 10 + (c - b'0') as u32;
    }
    let mut m = 0u32;
    for &c in &f[5..7] {
        if !c.is_ascii_digit() {
            return None;
        }
        m = m * 10 + (c - b'0') as u32;
    }
    let mut d = 0u32;
    for &c in &f[8..10] {
        if !c.is_ascii_digit() {
            return None;
        }
        d = d * 10 + (c - b'0') as u32;
    }
    Some(y * 10000 + m * 100 + d)
}

#[inline]
pub fn parse_dec_cents(f: &[u8]) -> Option<i64> {
    if f.is_empty() {
        return None;
    }
    let dot = f.iter().position(|&c| c == b'.')?;
    if dot == 0 || f.len() - dot - 1 != 4 {
        return None;
    }
    let mut ip: i64 = 0;
    for &c in &f[..dot] {
        if !c.is_ascii_digit() {
            return None;
        }
        ip = ip.checked_mul(10)?.checked_add((c - b'0') as i64)?;
    }
    let fr = &f[dot + 1..];
    for &c in fr {
        if !c.is_ascii_digit() {
            return None;
        }
    }
    if fr[2] != b'0' || fr[3] != b'0' {
        return None;
    }
    let frac2 = ((fr[0] - b'0') as i64) * 10 + (fr[1] - b'0') as i64;
    let v = ip.checked_mul(100)?.checked_add(frac2)?;
    // 回读格式化结果校验规范化表示，拒绝 "01.20" 等非规范写法，保证解压字节一致。
    let mut tmp = [0u8; 24];
    let k = write_price(&mut tmp, v);
    if &tmp[..k] != f {
        return None;
    }
    Some(v)
}

#[inline]
pub fn parse_micro(f: &[u8]) -> Option<i64> {
    if f.is_empty() {
        return None;
    }
    let (neg, s) = if f[0] == b'-' { (true, &f[1..]) } else { (false, f) };
    let dot = s.iter().position(|&c| c == b'.')?;
    if dot == 0 || s.len() - dot - 1 != 6 {
        return None;
    }
    let mut ip: i64 = 0;
    for &c in &s[..dot] {
        if !c.is_ascii_digit() {
            return None;
        }
        ip = ip.checked_mul(10)?.checked_add((c - b'0') as i64)?;
    }
    let mut fr: i64 = 0;
    for &c in &s[dot + 1..] {
        if !c.is_ascii_digit() {
            return None;
        }
        fr = fr * 10 + (c - b'0') as i64;
    }
    let v = ip * 1_000_000 + fr;
    let v = if neg { -v } else { v };
    let mut tmp = [0u8; 24];
    let k = write_micro(&mut tmp, v);
    if &tmp[..k] != f {
        return None;
    }
    Some(v)
}

#[inline]
pub fn parse_vol(f: &[u8]) -> Option<i64> {
    if f.is_empty() {
        return None;
    }
    let mut v: i64 = 0;
    for &c in f {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v.checked_mul(10)?.checked_add((c - b'0') as i64)?;
    }
    let mut tmp = [0u8; 24];
    let k = write_u64(&mut tmp, v as u64);
    if &tmp[..k] != f {
        return None;
    }
    Some(v)
}

pub fn parse_daily(content: &[u8], expected_code: &[u8], dmap: &HashMap<u32, i32>) -> (Cols, Vec<(u32, Vec<u8>)>) {
    let mut lines: Vec<&[u8]> = content.split(|&b| b == b'\n').collect();
    // 丢弃文件末尾由换行产生的空行，保证 n 与实际数据行一致。
    while let Some(l) = lines.last() {
        if l.is_empty() {
            lines.pop();
        } else {
            break;
        }
    }
    // 统一 CRLF/LF：去掉行尾 \r，使字段解析不受换行风格影响。
    let mut clean: Vec<&[u8]> = Vec::with_capacity(lines.len());
    for l in &lines {
        if l.ends_with(b"\r") {
            clean.push(&l[..l.len() - 1]);
        } else {
            clean.push(l);
        }
    }
    let rows = if clean.is_empty() { &clean[..] } else { &clean[1..] };
    let n = rows.len();
    let mut cf = Cols::new(n);
    let mut excs: Vec<(u32, Vec<u8>)> = Vec::new();
    for (i, &ln) in rows.iter().enumerate() {
        let mut exc = false;
        // 栈上定长字段数组：恰好 14 列才有效，多于或少于均按异常行处理。
        let mut f: [&[u8]; 14] = [EMPTY; 14];
        {
            let mut it = ln.split(|&b| b == b',');
            let mut filled = 0usize;
            for slot in f.iter_mut() {
                match it.next() {
                    Some(x) => {
                        *slot = x;
                        filled += 1;
                    }
                    None => break,
                }
            }
            if it.next().is_some() {
                exc = true; // 超过 14 列
            } else if filled != 14 {
                exc = true; // 不足 14 列
            }
        }
        if !exc {
            // date
            let mut dk = None;
            if let Some(k) = date_key(f[0]) {
                if let Some(&idx) = dmap.get(&k) {
                    cf.date[i] = idx;
                    dk = Some(());
                }
            }
            if dk.is_none() || f[1] != expected_code {
                exc = true;
            }
            // prices o h l c pc
            if !exc {
                let mut vals = [0i64; 5];
                for (k, idx) in (2..7).enumerate() {
                    match parse_dec_cents(f[idx]) {
                        Some(v) => vals[k] = v,
                        None => {
                            exc = true;
                            break;
                        }
                    }
                }
                if !exc {
                    cf.o[i] = vals[0];
                    cf.h[i] = vals[1];
                    cf.l[i] = vals[2];
                    cf.c[i] = vals[3];
                    cf.pc[i] = vals[4];
                }
            }
            if !exc {
                // volume
                if f[7].is_empty() {
                    cf.mvol[i] = 1;
                    if !f[8].is_empty() {
                        // vol 为空时 amt 必须为空，否则数据不合规：整行按异常原样保存。
                        exc = true;
                    } else {
                        cf.mamt[i] = 1;
                    }
                } else {
                    match parse_vol(f[7]) {
                        Some(v) => cf.vol[i] = v,
                        None => exc = true,
                    }
                    if !exc {
                        if f[8].is_empty() {
                            cf.mamt[i] = 1;
                        } else {
                            match parse_dec_cents(f[8]) {
                                Some(v) => cf.amt[i] = v,
                                None => exc = true,
                            }
                        }
                    }
                }
                // adjustflag
                if !exc && f[9] != b"3" {
                    exc = true;
                }
                // turn
                if !exc {
                    if f[10].is_empty() {
                        cf.mturn[i] = 1;
                    } else {
                        match parse_micro(f[10]) {
                            Some(v) => cf.turn[i] = v,
                            None => exc = true,
                        }
                    }
                }
                // tradestatus
                if !exc {
                    if f[11] == b"1" {
                        cf.ts[i] = 1;
                    } else if f[11] == b"0" {
                        cf.ts[i] = 0;
                    } else {
                        exc = true;
                    }
                }
                // pctChg
                if !exc {
                    if f[12].is_empty() {
                        cf.mpct[i] = 1;
                    } else {
                        match parse_micro(f[12]) {
                            Some(v) => cf.pct[i] = v,
                            None => exc = true,
                        }
                    }
                }
                // isST
                if !exc {
                    if f[13] == b"1" {
                        cf.st[i] = 1;
                    } else if f[13] == b"0" {
                        cf.st[i] = 0;
                    } else {
                        exc = true;
                    }
                }
            }
        }
        if exc {
            cf.exc[i] = 1;
            excs.push((i as u32, ln.to_vec()));
        }
    }
    (cf, excs)
}

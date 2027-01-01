//! 数值到 CSV 文本的格式化。
//!
//! 小数位数与尾随零数量决定解压后 CSV 的文本等价性，属格式契约，不得改动。
//! `write_*` 系列写入定长栈缓冲并返回长度，供解析期回读校验使用（热路径免堆分配）；
//! `fmt_*`/`push_u64` 写入 `Vec`，供解压端输出使用，二者字节序列完全一致。

/// 将 `v` 的十进制表示写入 `out`，返回字节数。`out` 需至少 20 字节。
#[inline]
pub fn write_u64(out: &mut [u8], mut v: u64) -> usize {
    let mut tmp = [0u8; 24];
    let mut k = 0;
    if v == 0 {
        out[0] = b'0';
        return 1;
    }
    while v > 0 {
        tmp[k] = b'0' + (v % 10) as u8;
        v /= 10;
        k += 1;
    }
    for i in 0..k {
        out[i] = tmp[k - 1 - i];
    }
    k
}

/// 将分计价格 `cents` 写为定长四位小数文本（如 `1234.5600`），返回字节数。
#[inline]
pub fn write_price(out: &mut [u8], cents: i64) -> usize {
    let neg = cents < 0;
    let a = cents.unsigned_abs();
    let mut k = 0;
    if neg {
        out[0] = b'-';
        k = 1;
    }
    k += write_u64(&mut out[k..], a / 100);
    out[k] = b'.';
    k += 1;
    let f = (a % 100) as u8;
    out[k] = b'0' + f / 10;
    out[k + 1] = b'0' + f % 10;
    // 价格字段固定四位小数，末两位恒为零。
    out[k + 2] = b'0';
    out[k + 3] = b'0';
    k + 4
}

/// 将微缩整数 `v`（1e-6 缩放）写为六位小数文本（如 `-3.456789`），返回字节数。
#[inline]
pub fn write_micro(out: &mut [u8], v: i64) -> usize {
    let neg = v < 0;
    let a = v.unsigned_abs();
    let mut k = 0;
    if neg {
        out[0] = b'-';
        k = 1;
    }
    k += write_u64(&mut out[k..], a / 1_000_000);
    out[k] = b'.';
    k += 1;
    let f = a % 1_000_000;
    let mut div = 100_000u64;
    loop {
        out[k] = b'0' + ((f / div) % 10) as u8;
        k += 1;
        if div == 1 {
            break;
        }
        div /= 10;
    }
    k
}

#[inline]
pub fn push_u64(buf: &mut Vec<u8>, v: u64) {
    let mut tmp = [0u8; 24];
    let k = write_u64(&mut tmp, v);
    buf.extend_from_slice(&tmp[..k]);
}

#[inline]
pub fn fmt_price(buf: &mut Vec<u8>, cents: i64) {
    let mut tmp = [0u8; 24];
    let k = write_price(&mut tmp, cents);
    buf.extend_from_slice(&tmp[..k]);
}

#[inline]
pub fn fmt_micro(buf: &mut Vec<u8>, v: i64) {
    let mut tmp = [0u8; 24];
    let k = write_micro(&mut tmp, v);
    buf.extend_from_slice(&tmp[..k]);
}

/// 解析期已校验日期合法性，调用方据此可直接写入结果缓冲区。
pub fn fmt_date(buf: &mut [u8; 10], key: u32) -> bool {
    let y = key / 10000;
    let m = (key / 100) % 100;
    let d = key % 100;
    if y > 9999 || m > 99 || d > 99 {
        return false;
    }
    buf[0] = b'0' + (y / 1000) as u8;
    buf[1] = b'0' + ((y / 100) % 10) as u8;
    buf[2] = b'0' + ((y / 10) % 10) as u8;
    buf[3] = b'0' + (y % 10) as u8;
    buf[4] = b'-';
    buf[5] = b'0' + (m / 10) as u8;
    buf[6] = b'0' + (m % 10) as u8;
    buf[7] = b'-';
    buf[8] = b'0' + (d / 10) as u8;
    buf[9] = b'0' + (d % 10) as u8;
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stack_and_vec_writers_agree() {
        for v in [0i64, 1, -1, 975, 1025, -123456, 12345678901] {
            let mut a = Vec::new();
            fmt_price(&mut a, v);
            let mut b = [0u8; 24];
            let k = write_price(&mut b, v);
            assert_eq!(a, &b[..k]);
        }
        for v in [0i64, 5128205, -1658537, 1, -1, 999999999999] {
            let mut a = Vec::new();
            fmt_micro(&mut a, v);
            let mut b = [0u8; 24];
            let k = write_micro(&mut b, v);
            assert_eq!(a, &b[..k]);
        }
        for v in [0u64, 1, 16333311, u64::MAX] {
            let mut a = Vec::new();
            push_u64(&mut a, v);
            let mut b = [0u8; 24];
            let k = write_u64(&mut b, v);
            assert_eq!(a, &b[..k]);
        }
    }
}

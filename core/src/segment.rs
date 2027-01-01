//! 换手率分段构建器（编码侧）。
//!
//! `build_segments` 依据每行的成交量与换手率反推总股本 s 的可行区间，
//! 在区间交集断裂处切分并选定每段代表值。区间交集与 s/k 的选择逻辑是码流契约，
//! 改动会同时改变段表与换手率残差。

use crate::model::Cols;
use crate::transform::pred_turn;

#[derive(Clone, Copy)]
pub struct Seg {
    pub start: u32,
    pub s: i64,
    pub k: u8,
}

fn frac_gt(an: i128, ad: i128, bn: i128, bd: i128) -> bool {
    an * bd > bn * ad
}

fn frac_lt(an: i128, ad: i128, bn: i128, bd: i128) -> bool {
    an * bd < bn * ad
}

fn score_s(cf: &Cols, a: usize, b: usize, s: i64) -> u32 {
    let mut bad = 0u32;
    for i in a..b {
        if cf.exc[i] != 0 || cf.mturn[i] != 0 || cf.vol[i] <= 0 || cf.turn[i] <= 0 {
            continue;
        }
        let t = cf.turn[i];
        let g: i64 = if t % 100 == 0 { 100 } else { 1 };
        if pred_turn(cf.vol[i], s, g) != t {
            bad += 1;
        }
    }
    bad
}

fn choose_s(cf: &Cols, a: usize, b: usize, lo_n: i128, lo_d: i128, hi_n: i128, hi_d: i128, prev_hint: i64) -> (i64, u8) {
    let ceil_i = ((lo_n + lo_d - 1) / lo_d) as i64;
    let floor_i = (hi_n / hi_d) as i64;
    if ceil_i > 0 && ceil_i <= floor_i {
        let mut best_k: usize = 0;
        for k in (1..=9usize).rev() {
            let m = 10i64.pow(k as u32);
            let lo_m = (ceil_i + m - 1) / m;
            let hi_m = floor_i / m;
            if lo_m <= hi_m {
                best_k = k;
                break;
            }
        }
        let m = 10i64.pow(best_k as u32);
        let lo_m = (ceil_i + m - 1) / m;
        let hi_m = floor_i / m;
        let q = if prev_hint > 0 {
            let h = (prev_hint + m / 2) / m;
            h.clamp(lo_m, hi_m)
        } else {
            (lo_m + hi_m) / 2
        };
        let s = q * m;
        if score_s(cf, a, b, s) == 0 {
            return (s, best_k as u8);
        }
    }
    // 整十候选不可行时退化为候选点打分搜索。
    let mid = (((lo_n as f64) / (lo_d as f64) + (hi_n as f64) / (hi_d as f64)) / 2.0).round() as i64;
    let cands = [ceil_i, floor_i, mid, mid - 1, mid + 1, ceil_i - 1, ceil_i + 1];
    let mut best = mid;
    let mut best_score = u32::MAX;
    for c in cands {
        if c <= 0 {
            continue;
        }
        let sc = score_s(cf, a, b, c);
        if sc < best_score {
            best_score = sc;
            best = c;
        }
        if sc == 0 {
            break;
        }
    }
    (best, 0)
}

pub fn build_segments(cf: &Cols) -> Vec<Seg> {
    let mut segs: Vec<Seg> = Vec::new();
    let n = cf.n;
    let mut have = false;
    let mut lo_n: i128 = 0;
    let mut lo_d: i128 = 1;
    let mut hi_n: i128 = 0;
    let mut hi_d: i128 = 1;
    let mut seg_start: usize = 0;
    let mut prev_chosen: i64 = 0;
    for i in 0..n {
        if cf.exc[i] != 0 || cf.mturn[i] != 0 || cf.vol[i] <= 0 || cf.turn[i] <= 0 {
            continue;
        }
        let v = cf.vol[i] as i128;
        let t = cf.turn[i] as i128;
        let g: i128 = if t % 100 == 0 { 100 } else { 1 };
        let num = 2 * v * 100_000_000i128;
        let a_n = num;
        let a_d = 2 * t + g;
        let b_n = num;
        let b_d = 2 * t - g;
        if !have {
            lo_n = a_n;
            lo_d = a_d;
            hi_n = b_n;
            hi_d = b_d;
            have = true;
            seg_start = i;
            continue;
        }
        // 收紧可行区间：下界取各样本下界的最大值，上界取各样本上界的最小值。
        let mut nlo_n = lo_n;
        let mut nlo_d = lo_d;
        if frac_gt(a_n, a_d, lo_n, lo_d) {
            nlo_n = a_n;
            nlo_d = a_d;
        }
        let mut nhi_n = hi_n;
        let mut nhi_d = hi_d;
        if frac_lt(b_n, b_d, hi_n, hi_d) {
            nhi_n = b_n;
            nhi_d = b_d;
        }
        if frac_gt(nlo_n, nlo_d, nhi_n, nhi_d) {
            // 交集为空：以 [seg_start, i) 为一段定 s，并从 i 开始新段。
            let (s, k) = choose_s(cf, seg_start, i, lo_n, lo_d, hi_n, hi_d, prev_chosen);
            segs.push(Seg { start: seg_start as u32, s, k });
            prev_chosen = s;
            lo_n = a_n;
            lo_d = a_d;
            hi_n = b_n;
            hi_d = b_d;
            seg_start = i;
        } else {
            lo_n = nlo_n;
            lo_d = nlo_d;
            hi_n = nhi_n;
            hi_d = nhi_d;
        }
    }
    if have {
        let (s, k) = choose_s(cf, seg_start, n, lo_n, lo_d, hi_n, hi_d, prev_chosen);
        segs.push(Seg { start: seg_start as u32, s, k });
    }
    segs
}

//! 概率模型与列数据容器。
//!
//! `Models` 保存全部上下文模型；各数组的维度（尤其 `c_b/h_b/l_b/vol_b`）
//! 决定上下文划分与初始概率，是码流契约，改动即破坏字节兼容。
//! `Cols` 保存单只证券的解析后列数据。

use crate::codec::{Bit, Sym, MANT_SIZE};

pub struct Models {
    pub nrow_b: Sym,
    pub nrow_m: Vec<Bit>,
    pub fd_b: Vec<Sym>,
    pub fd_m: Vec<Bit>,
    pub gap_b: Vec<Sym>,
    pub gap_m: Vec<Bit>,
    pub segcnt_b: Sym,
    pub segcnt_m: Vec<Bit>,
    pub segstart_b: Vec<Sym>,
    pub segstart_m: Vec<Bit>,
    /// 段商符号模型；仅使用 [0]/[1] 两个上下文，数组长度保持为 2。
    pub segq_b: Vec<Sym>,
    pub segs_m: Vec<Bit>,
    /// 段商符号位模型；仅使用 [0]，数组长度保持为 2。
    pub segq_s: Vec<Bit>,
    pub segk_b: Vec<Sym>,
    pub ts_m: Vec<Bit>,
    pub st_m: Vec<Bit>,
    pub mvol_m: Vec<Bit>,
    pub mamt_m: Vec<Bit>,
    pub mturn_m: Vec<Bit>,
    pub mpct_m: Vec<Bit>,
    pub pc_b: Vec<Sym>,
    pub pc_m: Vec<Bit>,
    pub pc_s: Vec<Bit>,
    pub c_b: Vec<Sym>,
    pub c_m: Vec<Bit>,
    pub c_s: Vec<Bit>,
    pub o_b: Vec<Sym>,
    pub o_m: Vec<Bit>,
    pub o_s: Vec<Bit>,
    pub h_b: Vec<Sym>,
    pub h_m: Vec<Bit>,
    pub h_s: Vec<Bit>,
    pub l_b: Vec<Sym>,
    pub l_m: Vec<Bit>,
    pub l_s: Vec<Bit>,
    pub vol_b: Vec<Sym>,
    pub vol_m: Vec<Bit>,
    pub vol_rem_z: Vec<Bit>,
    pub vol_rem_nz: Vec<Sym>,
    pub amt_rem_z: Vec<Bit>,
    pub amt_rem_nz: Vec<Sym>,
    pub lim_flag: Vec<Sym>,
    pub amt_b: Vec<Sym>,
    pub amt_m: Vec<Bit>,
    pub amt_s: Vec<Bit>,
    pub turn_b: Vec<Sym>,
    pub turn_m: Vec<Bit>,
    pub turn_s: Vec<Bit>,
    pub pct_b: Vec<Sym>,
    pub pct_m: Vec<Bit>,
    pub pct_s: Vec<Bit>,
    pub pct_flag: Vec<Bit>,
    pub pct_is6: Vec<Bit>,
}

impl Models {
    pub fn new() -> Self {
        let syms = |n: usize| -> Vec<Sym> { (0..n).map(|_| Sym::new(64)).collect() };
        let symsk = |n: usize, k: u32| -> Vec<Sym> { (0..n).map(|_| Sym::new(k)).collect() };
        let bits = |n: usize| -> Vec<Bit> { (0..n).map(|_| Bit::new()).collect() };
        Models {
            nrow_b: Sym::new(64),
            nrow_m: bits(MANT_SIZE),
            fd_b: syms(1),
            fd_m: bits(MANT_SIZE),
            gap_b: syms(8),
            gap_m: bits(MANT_SIZE),
            segcnt_b: Sym::new(32),
            segcnt_m: bits(MANT_SIZE),
            segstart_b: symsk(8, 32),
            segstart_m: bits(MANT_SIZE),
            segq_b: syms(2),
            segs_m: bits(MANT_SIZE),
            segq_s: bits(2),
            segk_b: (0..2).map(|_| Sym::new(10)).collect(),
            ts_m: bits(4),
            st_m: bits(4),
            mvol_m: bits(2),
            mamt_m: bits(2),
            mturn_m: bits(2),
            mpct_m: bits(2),
            pc_b: syms(2),
            pc_m: bits(MANT_SIZE),
            pc_s: bits(1),
            c_b: symsk(13 * 18 * 12, 18),
            c_m: bits(MANT_SIZE),
            c_s: bits(32),
            o_b: symsk(13 * 18 * 16, 18),
            o_m: bits(MANT_SIZE),
            o_s: bits(32),
            h_b: symsk(13 * 18 * 16 * 9, 16),
            h_m: bits(MANT_SIZE),
            h_s: bits(32),
            l_b: symsk(13 * 18 * 16 * 9, 16),
            l_m: bits(MANT_SIZE),
            l_s: bits(32),
            vol_b: symsk(165 * 11, 33),
            vol_m: bits(MANT_SIZE),
            vol_rem_z: bits(80),
            vol_rem_nz: (0..100).map(|_| Sym::new(99)).collect(),
            amt_rem_z: bits(80),
            amt_rem_nz: (0..100).map(|_| Sym::new(99)).collect(),
            lim_flag: (0..12).map(|_| Sym::new(3)).collect(),
            amt_b: syms(128),
            amt_m: bits(MANT_SIZE),
            amt_s: bits(16),
            turn_b: syms(8),
            turn_m: bits(MANT_SIZE),
            turn_s: bits(1),
            pct_b: syms(8),
            pct_m: bits(MANT_SIZE),
            pct_s: bits(1),
            pct_flag: bits(4 * 40),
            pct_is6: bits(2 * 40),
        }
    }
}

/// 单只证券解析后的列数据。
pub struct Cols {
    pub n: usize,
    pub date: Vec<i32>,
    pub o: Vec<i64>,
    pub h: Vec<i64>,
    pub l: Vec<i64>,
    pub c: Vec<i64>,
    pub pc: Vec<i64>,
    pub vol: Vec<i64>,
    pub amt: Vec<i64>,
    pub turn: Vec<i64>,
    pub pct: Vec<i64>,
    pub ts: Vec<u8>,
    pub st: Vec<u8>,
    pub exc: Vec<u8>,
    pub mvol: Vec<u8>,
    pub mamt: Vec<u8>,
    pub mturn: Vec<u8>,
    pub mpct: Vec<u8>,
}

impl Cols {
    pub fn new(n: usize) -> Self {
        Cols {
            n,
            date: vec![0; n],
            o: vec![0; n],
            h: vec![0; n],
            l: vec![0; n],
            c: vec![0; n],
            pc: vec![0; n],
            vol: vec![0; n],
            amt: vec![0; n],
            turn: vec![0; n],
            pct: vec![0; n],
            ts: vec![0; n],
            st: vec![0; n],
            exc: vec![0; n],
            mvol: vec![0; n],
            mamt: vec![0; n],
            mturn: vec![0; n],
            mpct: vec![0; n],
        }
    }

    pub fn resize(&mut self, n: usize) {
        if self.n == n {
            return;
        }
        *self = Cols::new(n);
    }
}

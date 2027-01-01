//! 单个文件的核心编解码（编码与解码共用）。
//!
//! 这是唯一的码流编排点：15 个流的 `op.stream(...)` 调用顺序、每个字段的
//! 上下文索引公式、预测残差计算与 `prev_*` 状态更新顺序共同定义码流本身，
//! 必须逐字保持。上下文配置为（ctx2=4 / sign_ctx=0 /
//! vol_ctx=1 / amt_pred=1）。
//!
//! 本函数按行单遍编排码流：15 个流的调用顺序与每行 `prev_*` 状态更新顺序
//! 共同构成格式不变量，不得拆分或重排。

use crate::codec::{code_int, code_uint, bitlen, Op, Stream};
use crate::config::{AMOUNT_SCALE_SHIFT, MAX_ROWS_PER_FILE, MAX_SEGMENTS_PER_FILE};
use crate::model::{Cols, Models};
use crate::segment::Seg;
use crate::transform::{div_round, limit_pct, mid_w32, pclass, pct_pred4, pct_pred6, pred_turn};

/// 年份桶：与原先内联表达式逐字等价，供 vol / pct 两处共用。
fn year_bucket(cal: &[u32], date_idx: i32) -> usize {
    let yr = cal[date_idx as usize] / 10000;
    (yr as i64 - 1990).clamp(0, 39) as usize
}

pub fn code_file<O: Op>(
    op: &mut O,
    md: &mut Models,
    cf: &mut Cols,
    segs: &mut Vec<Seg>,
    exc_rows: &[(u32, Vec<u8>)],
    code: &str,
    cut_idx: i32,
    cal: &[u32],
) {
    // 1. nrows
    op.stream(Stream::NRows as usize);
    let n = code_uint(op, &mut md.nrow_b, &mut md.nrow_m, cf.n as u64) as usize;
    if cf.n != n {
        assert!(n <= MAX_ROWS_PER_FILE, "decoded row count {} exceeds limit {}", n, MAX_ROWS_PER_FILE);
        cf.resize(n);
    }
    for (r, _) in exc_rows {
        assert!((*r as usize) < n, "exception row {} out of range for {} rows", r, n);
        cf.exc[*r as usize] = 1;
    }
    if n == 0 {
        segs.clear();
        return;
    }
    // 2. dates
    op.stream(Stream::Date as usize);
    let d0 = code_uint(op, &mut md.fd_b[0], &mut md.fd_m, cf.date[0] as u64) as i64;
    cf.date[0] = d0 as i32;
    let mut prev_gap: i64 = 0;
    for i in 1..n {
        let g = cf.date[i] as i64 - cf.date[i - 1] as i64 - 1;
        let ctx = prev_gap.min(7) as usize;
        let gv = code_uint(op, &mut md.gap_b[ctx], &mut md.gap_m, g as u64) as i64;
        cf.date[i] = (cf.date[i - 1] as i64 + 1 + gv) as i32;
        prev_gap = gv;
    }
    // 3. segments
    op.stream(Stream::Seg as usize);
    let ns = code_uint(op, &mut md.segcnt_b, &mut md.segcnt_m, segs.len() as u64) as usize;
    if segs.len() != ns {
        assert!(ns <= MAX_SEGMENTS_PER_FILE, "decoded segment count {} exceeds limit {}", ns, MAX_SEGMENTS_PER_FILE);
        segs.resize(ns, Seg { start: 0, s: 0, k: 0 });
    }
    let mut prev_seg_s: i64 = 0;
    for j in 0..ns {
        let st = if j == 0 { segs[0].start as i64 } else { segs[j].start as i64 - segs[j - 1].start as i64 };
        let ctx = j.min(7);
        let stv = code_uint(op, &mut md.segstart_b[ctx], &mut md.segstart_m, st as u64) as i64;
        let newstart = if j == 0 { stv } else { segs[j - 1].start as i64 + stv };
        let sval: i64;
        let kk: usize;
        if j == 0 {
            kk = op.sym(&mut md.segk_b[0], segs[0].k as u32) as usize;
            let m = 10i64.pow(kk as u32);
            let q = code_uint(op, &mut md.segq_b[0], &mut md.segs_m, (segs[0].s / m) as u64) as i64;
            sval = q * m;
        } else {
            kk = op.sym(&mut md.segk_b[1], segs[j].k as u32) as usize;
            let m = 10i64.pow(kk as u32);
            let qprev = (prev_seg_s + m / 2) / m;
            let d = segs[j].s / m - qprev;
            let dv = code_int(op, &mut md.segq_b[1], &mut md.segs_m, &mut md.segq_s[0], d);
            sval = (qprev + dv) * m;
        }
        prev_seg_s = sval;
        segs[j] = Seg { start: newstart as u32, s: sval, k: kk as u8 };
    }
    // 4. rows
    let mut si = 0usize;
    let mut prev_ts: u8 = 1;
    let mut prev_ts2: u8 = 1;
    let mut prev_st: u8 = 0;
    let mut prev_st2: u8 = 0;
    let mut prev_c: i64 = 0;
    let mut first = true;
    let mut prev_dc_l: usize = 0;
    let mut prev_do_l: usize = 0;
    let mut prev_dh_l: usize = 0;
    let mut prev_dl_l: usize = 0;
    let mut prev_vol_l2: usize = 0;
    let mut prev_vol_rem: i64 = 0;
    let mut prev_amt_rem: i64 = 0;
    let mut prev_lim: usize = 0;
    let mut prev_amp_l: usize = 0;
    let mut prev_vol_l: usize = 0;
    let mut prev_amt_l: usize = 0;
    let mut prev_turn_l: usize = 0;
    let mut prev_pct_l: usize = 0;
    let mut prev_pf1: usize = 0;
    let mut prev_pf2: usize = 0;
    let mut prev_i6: usize = 0;
    let mut g_state: i64 = 1;

    for i in 0..n {
        if cf.exc[i] != 0 {
            continue;
        }
        // ts
        op.stream(Stream::Ts as usize);
        let tctx = ((prev_ts << 1) | prev_ts2) as usize;
        let tsv = op.bit(&mut md.ts_m[tctx], cf.ts[i] as u32) as u8;
        cf.ts[i] = tsv;
        prev_ts2 = prev_ts;
        prev_ts = tsv;
        // st
        op.stream(Stream::St as usize);
        let sctx = ((prev_st << 1) | prev_st2) as usize;
        let stv = op.bit(&mut md.st_m[sctx], cf.st[i] as u32) as u8;
        cf.st[i] = stv;
        prev_st2 = prev_st;
        prev_st = stv;
        // pc
        op.stream(Stream::Pc as usize);
        let pcv: i64;
        if first {
            pcv = code_uint(op, &mut md.pc_b[0], &mut md.pc_m, cf.pc[i] as u64) as i64;
        } else {
            let d = cf.pc[i] - prev_c;
            pcv = prev_c + code_int(op, &mut md.pc_b[1], &mut md.pc_m, &mut md.pc_s[0], d);
        }
        cf.pc[i] = pcv;
        let plvl = (bitlen(pcv.max(1) as u64)).min(17);
        // close (with deterministic limit-price channel)
        op.stream(Stream::Close as usize);
        let mut lim_kind: usize = 0;
        let mut lim_p: i64 = 0;
        let mut lim_up: i64 = 0;
        let mut lim_dn: i64 = 0;
        if !first && pcv > 0 {
            lim_p = limit_pct(code, cf.st[i], cf.date[i], cut_idx);
            lim_up = ((pcv as i128 * (100 + lim_p) as i128 + 50) / 100) as i64;
            lim_dn = ((pcv as i128 * (100 - lim_p) as i128 + 50) / 100) as i64;
            lim_kind = if cf.c[i] == lim_up && cf.c[i] != lim_dn { 1 } else if cf.c[i] == lim_dn && cf.c[i] != lim_up { 2 } else { 0 };
        }
        let fctx = prev_lim * 4 + if first { 1 } else { pclass(lim_p) };
        let vdc: i64;
        let cv: i64;
        if !first {
            lim_kind = op.sym(&mut md.lim_flag[fctx], lim_kind as u32) as usize;
        }
        if lim_kind != 0 {
            cv = if lim_kind == 1 { lim_up } else { lim_dn };
            vdc = cv - prev_c;
            prev_lim = lim_kind;
        } else {
            let d_c = if first { cf.c[i] - pcv } else { cf.c[i] - prev_c };
            let ctx = (prev_dc_l.min(12) * 18 + plvl) * 12 + prev_amp_l.min(11);
            let sctx = prev_dc_l.min(15);
            vdc = code_int(op, &mut md.c_b[ctx], &mut md.c_m, &mut md.c_s[sctx], d_c);
            cv = if first { pcv + vdc } else { prev_c + vdc };
            prev_lim = 0;
        }
        cf.c[i] = cv;
        // open
        op.stream(Stream::Open as usize);
        let d_o = cf.o[i] - pcv;
        let ctx = (prev_do_l.min(12) * 18 + plvl) * 16 + prev_amp_l.min(15);
        let sctx = prev_do_l.min(15);
        let vdo = code_int(op, &mut md.o_b[ctx], &mut md.o_m, &mut md.o_s[sctx], d_o);
        let ov = pcv + vdo;
        cf.o[i] = ov;
        // high
        op.stream(Stream::High as usize);
        let mx = ov.max(cv);
        let d_h = cf.h[i] - mx;
        let ocb = bitlen((ov - cv).unsigned_abs()).min(15);
        let ctx = ((prev_dh_l.min(12) * 18 + plvl) * 16 + ocb) * 9 + (prev_amp_l >> 1).min(8);
        let sctx = prev_dh_l.min(15);
        let vdh = code_int(op, &mut md.h_b[ctx], &mut md.h_m, &mut md.h_s[sctx], d_h);
        let hv = mx + vdh;
        cf.h[i] = hv;
        // low
        op.stream(Stream::Low as usize);
        let mn = ov.min(cv);
        let d_l = mn - cf.l[i];
        let ctx = ((prev_dl_l.min(12) * 18 + plvl) * 16 + ocb) * 9 + (prev_amp_l >> 1).min(8);
        let sctx = prev_dl_l.min(15);
        let vdl = code_int(op, &mut md.l_b[ctx], &mut md.l_m, &mut md.l_s[sctx], d_l);
        let lv = mn - vdl;
        cf.l[i] = lv;
        // vol
        op.stream(Stream::Flag as usize);
        let mvol = op.bit(&mut md.mvol_m[tsv as usize], cf.mvol[i] as u32) as u8;
        cf.mvol[i] = mvol;
        let yb = year_bucket(cal, cf.date[i]);
        let mut volv: i64 = 0;
        if mvol == 0 {
            op.stream(Stream::Vol as usize);
            let vrem0 = cf.vol[i] % 100;
            let vzc = (if prev_vol_rem == 0 { 1usize } else { 0 }) * 40 + yb;
            let visz = op.bit(&mut md.vol_rem_z[vzc], if vrem0 == 0 { 1 } else { 0 });
            let vrem = if visz == 1 { 0 } else {
                let vnc = prev_vol_rem.clamp(0, 99) as usize;
                (op.sym(&mut md.vol_rem_nz[vnc], (vrem0 - 1) as u32) as i64) + 1
            };
            // 波动率桶：floor(log2((h-l)/pc * 1e4)) 分 0..=10 档。
            // 整数实现：floor(log2(floor(x))) 与浮点 floor(log2(x)) 在 x>=1 时等价；q=0（一字板）落在 0 档。
            let volat_b = if pcv > 0 {
                let q = (hv - lv).max(0) * 10_000 / pcv;
                (bitlen(q as u64) as i64 - 1).clamp(0, 10) as usize
            } else {
                0
            };
            let vctx = (prev_vol_l.min(32) + 33 * (prev_vol_l2 / 8).min(4)) * 11 + volat_b;
            let qv = code_uint(op, &mut md.vol_b[vctx], &mut md.vol_m, (cf.vol[i] / 100) as u64) as i64;
            volv = qv * 100 + vrem;
            prev_vol_rem = vrem;
        }
        cf.vol[i] = volv;
        // amt
        op.stream(Stream::Flag as usize);
        let mamt = op.bit(&mut md.mamt_m[mvol as usize], cf.mamt[i] as u32) as u8;
        cf.mamt[i] = mamt;
        let mut amtv: i64 = 0;
        if mamt == 0 {
            op.stream(Stream::Amt as usize);
            let pred = if mvol != 0 || volv == 0 { 0 } else { mid_w32(volv, ov, hv, lv, cv, pcv) };
            let arem0 = cf.amt[i] % 100;
            let azc = (if prev_amt_rem == 0 { 1usize } else { 0 }) * 40 + yb;
            let aisz = op.bit(&mut md.amt_rem_z[azc], if arem0 == 0 { 1 } else { 0 });
            let arem = if aisz == 1 { 0 } else {
                let anc = prev_amt_rem.clamp(0, 99) as usize;
                (op.sym(&mut md.amt_rem_nz[anc], (arem0 - 1) as u32) as i64) + 1
            };
            let pred_q = div_round(pred - arem, 100);
            let qv = cf.amt[i] / 100;
            let r = qv - pred_q;
            let rg = (volv * (hv - lv).max(0)).max(0) as u64;
            let sc = (bitlen(rg) as i64 - AMOUNT_SCALE_SHIFT).clamp(0, 15) as usize;
            let ctx = sc * 8 + prev_amt_l.min(7);
            let rv = code_int(op, &mut md.amt_b[ctx], &mut md.amt_m, &mut md.amt_s[prev_amt_l.min(15)], r);
            let qval = pred_q + rv;
            amtv = qval * 100 + arem;
            prev_amt_l = bitlen(rv.unsigned_abs()).min(7);
            prev_amt_rem = arem;
        }
        cf.amt[i] = amtv;
        // turn
        op.stream(Stream::Flag as usize);
        let mturn = op.bit(&mut md.mturn_m[(volv == 0) as usize], cf.mturn[i] as u32) as u8;
        cf.mturn[i] = mturn;
        let mut turnv: i64 = 0;
        if mturn == 0 {
            op.stream(Stream::Turn as usize);
            while si < segs.len() && segs[si].start <= i as u32 {
                si += 1;
            }
            let s = if si == 0 { 0 } else { segs[si - 1].s };
            let pred = pred_turn(volv, s, g_state);
            let r = cf.turn[i] - pred;
            let rv = code_int(op, &mut md.turn_b[prev_turn_l.min(7)], &mut md.turn_m, &mut md.turn_s[0], r);
            turnv = pred + rv;
            g_state = if turnv > 0 && turnv % 100 == 0 { 100 } else { 1 };
            prev_turn_l = bitlen(rv.unsigned_abs()).min(7);
        }
        cf.turn[i] = turnv;
        // pct
        op.stream(Stream::Flag as usize);
        let mpct = op.bit(&mut md.mpct_m[mvol as usize], cf.mpct[i] as u32) as u8;
        cf.mpct[i] = mpct;
        let mut pctv: i64 = 0;
        if mpct == 0 {
            op.stream(Stream::Pct as usize);
            let stored = cf.pct[i];
            if pcv > 0 && cv > 0 {
                let p4 = pct_pred4(cv, pcv);
                let p6 = pct_pred6(cv, pcv);
                let yb = year_bucket(cal, cf.date[i]);
                let mctx = (prev_pf1 * 2 + prev_pf2) * 40 + yb;
                let not4 = op.bit(&mut md.pct_flag[mctx], if stored == p4 { 0 } else { 1 });
                if not4 == 0 {
                    pctv = p4;
                    prev_pf2 = prev_pf1;
                    prev_pf1 = 0;
                } else {
                    let i6ctx = prev_i6 * 40 + yb;
                    let not6 = op.bit(&mut md.pct_is6[i6ctx], if stored == p6 { 0 } else { 1 });
                    if not6 == 0 {
                        pctv = p6;
                    } else {
                        let r = stored - p6;
                        let rv = code_int(op, &mut md.pct_b[prev_pct_l.min(7)], &mut md.pct_m, &mut md.pct_s[0], r);
                        pctv = p6 + rv;
                        prev_pct_l = bitlen(rv.unsigned_abs()).min(7);
                    }
                    prev_pf2 = prev_pf1;
                    prev_pf1 = 1;
                    prev_i6 = if not6 == 0 { 0 } else { 1 };
                }
            } else {
                let r = stored;
                let rv = code_int(op, &mut md.pct_b[prev_pct_l.min(7)], &mut md.pct_m, &mut md.pct_s[0], r);
                pctv = rv;
                prev_pct_l = bitlen(rv.unsigned_abs()).min(7);
            }
        }
        cf.pct[i] = pctv;

        // state update
        first = false;
        prev_dc_l = bitlen(vdc.unsigned_abs()).min(15);
        prev_do_l = bitlen(vdo.unsigned_abs()).min(15);
        prev_dh_l = bitlen(vdh.unsigned_abs()).min(15);
        prev_dl_l = bitlen(vdl.unsigned_abs()).min(15);
        prev_vol_l2 = prev_vol_l;
        prev_vol_l = bitlen((volv / 100) as u64).min(32);
        prev_amp_l = bitlen((hv - lv).unsigned_abs()).min(15);
        prev_c = cv;
    }
}

//! 轻量回归测试：区间编码往返、通用字节编码往返与 pct 双管线样例。

use qpk::codec::{Bit, Op, RDec, REnc, Sym};
use qpk::generic::{gen_code, GenCtx};
use qpk::transform::{pct_pred4, pct_pred6};

#[test]
fn range_coder_bit_roundtrip() {
    let mut enc = REnc::new();
    let mut bm = [Bit::new(), Bit::new()];
    let bits: Vec<u32> = (0..2000).map(|i| ((i * 7 + 3) % 11 > 4) as u32).collect();
    for (i, &b) in bits.iter().enumerate() {
        enc.bit(&mut bm[i % 2], b);
    }
    enc.flush();

    let mut dec = RDec::new(&enc.out);
    let mut bm2 = [Bit::new(), Bit::new()];
    for (i, &b) in bits.iter().enumerate() {
        assert_eq!(dec.bit(&mut bm2[i % 2], 0), b, "bit mismatch at {}", i);
    }
}

#[test]
fn range_coder_sym_roundtrip() {
    let mut enc = REnc::new();
    let mut sm = Sym::new(8);
    let syms: Vec<u32> = (0..500).map(|i| ((i * 13 + 5) % 8) as u32).collect();
    for &s in &syms {
        enc.sym(&mut sm, s);
    }
    enc.flush();

    let mut dec = RDec::new(&enc.out);
    let mut sm2 = Sym::new(8);
    for (i, &s) in syms.iter().enumerate() {
        assert_eq!(dec.sym(&mut sm2, 0), s, "symbol mismatch at {}", i);
    }
}

#[test]
fn generic_code_roundtrip() {
    let data: Vec<u8> = (0..5000).map(|i| ((i * 37 + (i / 7) * 13) % 256) as u8).collect();
    let mut enc = REnc::new();
    let mut g1 = GenCtx::new();
    let mut buf = data.clone();
    gen_code(&mut enc, &mut g1, &mut buf);
    enc.flush();

    let mut dec = RDec::new(&enc.out);
    let mut g2 = GenCtx::new();
    let mut out = vec![0u8; data.len()];
    gen_code(&mut dec, &mut g2, &mut out);
    assert_eq!(out, data);
}

#[test]
fn pct_dual_pipeline_samples() {
    // pct_pred4 使用四位小数有理数管线：(c-pc)/pc 以 1e-6 百分比存储。
    assert_eq!(pct_pred4(10000, 10000), 0);
    assert_eq!(pct_pred4(10100, 10000), 1_000_000);
    assert_eq!(pct_pred4(9900, 10000), -1_000_000);

    // 对 4 位小数可精确表示的变化，两条管线命中同一结果。
    for &(c, pc) in &[(10000, 10000), (10100, 10000), (10050, 10000)] {
        assert_eq!(pct_pred4(c, pc), pct_pred6(c, pc), "c={} pc={}", c, pc);
    }
    // f32 管线在不可精确表示处与有理数管线分离，须保留该差异。
    assert_eq!(pct_pred4(9999, 10000), -10_000);
    assert_eq!(pct_pred6(9999, 10000), -10_002);
}

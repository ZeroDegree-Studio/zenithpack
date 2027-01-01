//! 元数据的通用字节编码器。
//!
//! 使用上下文哈希的二进制区间编码压缩元数据。`GEN_BITS` 与四个哈希乘数
//! 决定上下文索引序列，是元数据码流契约，改动会使归档元数据解码错乱。

use crate::codec::{Bit, Op};

/// 上下文哈希表的位宽，表大小为 `1<<GEN_BITS`。
pub const GEN_BITS: usize = 22;

/// 四个哈希乘数，与节点值异或后取低位作为上下文索引。
const HASH_H1: u32 = 0x9E37_79B1;
const HASH_H2: u32 = 0x85EB_CA77;
const HASH_H3: u32 = 0xC2B2_AE35;
const HASH_NODE: u32 = 0x27D4_EB2F;

pub struct GenCtx {
    tab: Vec<Bit>,
}

impl GenCtx {
    pub fn new() -> Self {
        GenCtx { tab: vec![Bit::new(); 1 << GEN_BITS] }
    }
}

pub fn gen_code<O: Op>(op: &mut O, gm: &mut GenCtx, data: &mut [u8]) {
    let mask = (1usize << GEN_BITS) - 1;
    let mut h1: u32 = 0;
    let mut h2: u32 = 0;
    let mut h3: u32 = 0;
    for b in data.iter_mut() {
        let mut node: u32 = 1;
        let mut val: u8 = 0;
        for i in (0..8).rev() {
            let hsh = h1.wrapping_mul(HASH_H1) ^ h2.wrapping_mul(HASH_H2) ^ h3.wrapping_mul(HASH_H3) ^ node.wrapping_mul(HASH_NODE);
            let idx = (hsh as usize) & mask;
            let bit = ((*b >> i) & 1) as u32;
            let bb = op.bit(&mut gm.tab[idx], bit);
            val = (val << 1) | (bb as u8);
            node = (node << 1) | bb;
        }
        *b = val;
        h3 = h2;
        h2 = h1;
        h1 = val as u32;
    }
}

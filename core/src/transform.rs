//! 编解码共用的纯函数变换：涨跌停、取整、价格/成交额/涨跌幅/换手率预测。
//!
//! 本模块中的公式、权重与浮点管线是码流契约。编码与解码必须走同一实现，
//! 任何重排或精度调整都会改变上下文判定与残差，从而改变归档字节。

/// 涨跌停幅度：北交所 30%，科创板 20%，创业板按注册制分界取 20%/10%，
/// ST 证券 5%，其余 10%。分界日期由调用方以 `cut_idx` 传入，属格式不变量。
#[inline]
pub fn limit_pct(code: &str, stv: u8, didx: i32, cut_idx: i32) -> i64 {
    let ex = &code[0..2];
    let num = &code[3..];
    if ex == "bj" { return 30; }
    if ex == "sh" && num.starts_with("688") { return 20; }
    if ex == "sz" && (num.starts_with("300") || num.starts_with("301")) {
        return if didx >= cut_idx { 20 } else { 10 };
    }
    if stv == 1 { 5 } else { 10 }
}

/// 涨跌停幅度类别：5/10/20/其他映射到 0/1/2/3。
#[inline]
pub fn pclass(p: i64) -> usize {
    match p { 5 => 0, 10 => 1, 20 => 2, _ => 3 }
}

/// 对称四舍五入（half away from zero）：正负两侧按同一偏移取整，避免负数偏向零。
#[inline]
pub fn div_round(x: i64, d: i64) -> i64 {
    if x >= 0 { (x + d / 2) / d } else { -((-x + d / 2) / d) }
}

/// 成交额预测：对 o,h,l,c,pc 取权重 (-3,15,16,5,-1)/32 的加权值乘以成交量。
/// 权重和为 32，等价于加权平均；按 half away from zero 取整是该预测的组成部分。
#[inline]
pub fn mid_w32(v: i64, o: i64, h: i64, l: i64, c: i64, pc: i64) -> i64 {
    let x = v as i128 * (-3 * o as i128 + 15 * h as i128 + 16 * l as i128 + 5 * c as i128 - pc as i128);
    if x >= 0 { ((2 * x + 32) / 64) as i64 } else { -((-2 * x + 32) / 64) as i64 }
}

/// 四位小数百分比预测：round_half_up((c-pc)*1e6/pc) * 100。
/// 数据主体由该有理数管线生成，改动取整会造成 pct 分支改判。
#[inline]
pub fn pct_pred4(c: i64, pc: i64) -> i64 {
    let n = (c - pc) as i128 * 1_000_000i128;
    let d = pc as i128;
    let q = if n >= 0 { (2 * n + d) / (2 * d) } else { -((-2 * n + d) / (2 * d)) };
    (q * 100) as i64
}

/// 六位小数百分比预测：刻意复现数据源的 f32 -> f64 浮点管线。
/// 必须与数据源浮点行为逐位一致，否则 p6 命中判定改变并影响码流。
#[inline]
pub fn pct_pred6(c: i64, pc: i64) -> i64 {
    // float32 pipeline: a = f32(f32(c)/100); b = f32(f32(pc)/100); v = f32(f32(a-b)/b * 100); round6
    let a = (c as f32) / 100.0f32;
    let b = (pc as f32) / 100.0f32;
    let v = ((a - b) / b) * 100.0f32;
    let x = (v as f64) * 1e6;
    if x >= 0.0 { (x + 0.5).floor() as i64 } else { -((-x + 0.5).floor() as i64) }
}

/// 换手率预测：v/s 按比例因子 1e8 计算并按 g 分档饱和取整。
/// `q*g` 的顺序与饱和取整决定残差，不可改动。
#[inline]
pub fn pred_turn(v: i64, s: i64, g: i64) -> i64 {
    if s <= 0 || v <= 0 {
        return 0;
    }
    let num = 2i128 * (v as i128) * 100_000_000i128;
    let den = 2i128 * (s as i128) * (g as i128);
    let q = (num + den / 2) / den;
    (q * g as i128) as i64
}

//! 归档读写：序列化原语、元数据、归档头、长度校验与 encode/decode 流程。
//!
//! 归档魔数、各段长度字段的类型与顺序、元数据字段顺序均为 QPK1 格式契约，
//! 必须逐字保留。解码侧的长度与边界检查只影响非法归档的报错行为，不改变合法归档语义。

use std::collections::{BTreeSet, HashMap};
use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::codec::{REnc, RDec};
use crate::code_file::code_file;
use crate::config::CUT_INDEX_KEY;
use crate::format::{fmt_date, fmt_micro, fmt_price, push_u64};
use crate::generic::{gen_code, GenCtx};
use crate::model::Cols;
use crate::parse::{date_key, parse_daily};
use crate::segment::build_segments;

/// 归档头魔数：8 字节，前四字节参与校验。
pub const MAGIC: &[u8; 8] = b"QPK1\0\0\0\0";

/// 解码侧元数据原始长度上限（防护畸形归档以超大长度触发巨额分配）。
/// 上限远高于合法归档的实际规模。
pub const MAX_META_RAW: usize = 64 << 20;

fn put_u16(v: &mut Vec<u8>, x: u16) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn put_u32(v: &mut Vec<u8>, x: u32) {
    v.extend_from_slice(&x.to_le_bytes());
}
fn put_u64(v: &mut Vec<u8>, x: u64) {
    v.extend_from_slice(&x.to_le_bytes());
}

/// 写入 u16 前的长度检查：超长字段无法用 u16 表示，合法数据不触发。
fn checked_u16(len: usize, what: &str) -> u16 {
    assert!(len <= u16::MAX as usize, "{} length {} exceeds u16", what, len);
    len as u16
}

fn get_u16(b: &[u8], p: &mut usize) -> u16 {
    let s = b.get(*p..*p + 2).expect("archive truncated at u16");
    let x = u16::from_le_bytes([s[0], s[1]]);
    *p += 2;
    x
}
fn get_u32(b: &[u8], p: &mut usize) -> u32 {
    let s = b.get(*p..*p + 4).expect("archive truncated at u32");
    let x = u32::from_le_bytes([s[0], s[1], s[2], s[3]]);
    *p += 4;
    x
}
fn get_u64(b: &[u8], p: &mut usize) -> u64 {
    let s = b.get(*p..*p + 8).expect("archive truncated at u64");
    let x = u64::from_le_bytes([s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7]]);
    *p += 8;
    x
}

struct DailyMeta {
    name: String,
    excs: Vec<(u32, Vec<u8>)>,
}
struct SideMeta {
    name: String,
    len: u64,
}
struct Meta {
    daily: Vec<DailyMeta>,
    calendar: Vec<u32>,
    header: Vec<u8>,
    side: Vec<SideMeta>,
}

/// 由文件名（可含目录）推导 `sh.600000` 形式的证券代码。
/// 编码侧传入裸文件名、解码侧传入 `daily/...` 路径，规则一致：
/// 取 basename、去掉扩展名、去掉 `d_` 前缀，再按前两位/余下部分拆分。
fn code_from_name(name: &str) -> String {
    let base = name.rsplit('/').next().unwrap_or(name);
    if base.len() < 4 || !base.is_ascii() {
        return String::new();
    }
    let stem = &base[..base.len() - 4];
    let body = if stem.starts_with("d_") { &stem[2..] } else { stem };
    if body.len() >= 8 {
        format!("{}.{}", &body[..2], &body[2..])
    } else {
        String::new()
    }
}

/// 把归档内的相对条目名解析到输出根目录下；拒绝绝对路径、盘符与 `..` 组件，
/// 防止畸形归档把文件写到输出目录之外（条目名仅用于落盘，不参与码流）。
fn safe_out_path(root: &Path, rel: &str) -> PathBuf {
    assert!(!rel.is_empty(), "empty archive entry name");
    let mut p = root.to_path_buf();
    for comp in rel.split(['/', '\\']) {
        assert!(!comp.is_empty() && comp != "." && comp != "..", "unsafe archive entry name: {:?}", rel);
        assert!(!comp.contains(':'), "unsafe archive entry name: {:?}", rel);
        p.push(comp);
    }
    p
}

fn collect_side_files(root: &Path, rel: &str, out: &mut Vec<String>) {
    let dir = if rel.is_empty() { root.to_path_buf() } else { root.join(rel) };
    let mut ents: Vec<_> = fs::read_dir(&dir).unwrap().map(|e| e.unwrap()).collect();
    ents.sort_by_key(|e| e.file_name());
    for e in ents {
        let name = e.file_name().to_string_lossy().to_string();
        let r = if rel.is_empty() { name.clone() } else { format!("{}/{}", rel, name) };
        let p = e.path();
        if p.is_dir() {
            collect_side_files(root, &r, out);
        } else {
            if r.starts_with("daily/") {
                continue;
            }
            out.push(r);
        }
    }
}

pub fn encode(plain_daily: &str, stock_root: &str, out_path: &str) {
    let t0 = Instant::now();
    // list daily files
    let mut names: Vec<String> = fs::read_dir(plain_daily)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".csv"))
        .collect();
    names.sort();
    println!("daily files: {}", names.len());

    // pass 1: build calendar
    let mut cal_set: BTreeSet<u32> = BTreeSet::new();
    for nm in &names {
        let content = fs::read(Path::new(plain_daily).join(nm)).unwrap();
        let mut it = content.split(|&b| b == b'\n');
        it.next(); // header
        for ln in it {
            let l = if ln.ends_with(b"\r") { &ln[..ln.len() - 1] } else { ln };
            if l.is_empty() {
                continue;
            }
            if let Some(p) = l.iter().position(|&c| c == b',') {
                if let Some(k) = date_key(&l[..p]) {
                    cal_set.insert(k);
                }
            }
        }
    }
    let calendar: Vec<u32> = cal_set.into_iter().collect();
    let mut dmap: HashMap<u32, i32> = HashMap::new();
    for (i, k) in calendar.iter().enumerate() {
        dmap.insert(*k, i as i32);
    }
    println!("calendar days: {} ({:.1}s)", calendar.len(), t0.elapsed().as_secs_f64());

    // side files
    let mut side_names: Vec<String> = Vec::new();
    collect_side_files(Path::new(stock_root), "", &mut side_names);
    let mut side_blob: Vec<u8> = Vec::new();
    let mut side_meta: Vec<SideMeta> = Vec::new();
    for r in &side_names {
        let bytes = fs::read(Path::new(stock_root).join(r)).unwrap();
        side_meta.push(SideMeta { name: r.clone(), len: bytes.len() as u64 });
        side_blob.extend_from_slice(&bytes);
    }
    println!("side files: {} ({} MB)", side_meta.len(), side_blob.len() / 1_000_000);

    // main pass
    let mut op = REnc::new();
    let mut md = crate::model::Models::new();
    let mut meta = Meta { daily: Vec::new(), calendar: calendar.clone(), header: Vec::new(), side: side_meta };
    let header0: Vec<u8> = {
        let c = fs::read(Path::new(plain_daily).join(&names[0])).unwrap();
        let end = c.iter().position(|&b| b == b'\n').unwrap();
        let h = &c[..end];
        if h.ends_with(b"\r") { h[..h.len() - 1].to_vec() } else { h.to_vec() }
    };
    meta.header = header0.clone();
    let mut total_rows: u64 = 0;
    let mut total_exc: u64 = 0;
    let mut total_segs: u64 = 0;
    for (fi, nm) in names.iter().enumerate() {
        let content = fs::read(Path::new(plain_daily).join(nm)).unwrap();
        let code = code_from_name(nm);
        let (mut cf, excs) = parse_daily(&content, code.as_bytes(), &dmap);
        total_rows += cf.n as u64;
        total_exc += excs.len() as u64;
        let mut segs = build_segments(&cf);
        total_segs += segs.len() as u64;
        let cut_idx = calendar.iter().position(|&k| k >= CUT_INDEX_KEY).map(|x| x as i32).unwrap_or(i32::MAX);
        code_file(&mut op, &mut md, &mut cf, &mut segs, &excs, &code, cut_idx, &calendar);
        meta.daily.push(DailyMeta { name: format!("daily/{}", nm), excs });
        if (fi + 1) % 500 == 0 {
            println!("  encoded {}/{} files, arith out {:.1} MB, {:.1}s", fi + 1, names.len(), op.out.len() as f64 / 1e6, t0.elapsed().as_secs_f64());
        }
    }
    op.flush();
    println!("encoded rows {} exceptions {} segs {} arith {:.2} MB ({:.1}s)", total_rows, total_exc, total_segs, op.out.len() as f64 / 1e6, t0.elapsed().as_secs_f64());

    // serialize meta
    let mut raw: Vec<u8> = Vec::new();
    put_u32(&mut raw, meta.daily.len() as u32);
    for d in &meta.daily {
        put_u16(&mut raw, checked_u16(d.name.len(), "daily name"));
        raw.extend_from_slice(d.name.as_bytes());
        put_u16(&mut raw, checked_u16(d.excs.len(), "daily exception count"));
        for (r, line) in &d.excs {
            put_u32(&mut raw, *r);
            put_u16(&mut raw, checked_u16(line.len(), "exception line"));
            raw.extend_from_slice(line);
        }
    }
    put_u32(&mut raw, meta.calendar.len() as u32);
    for k in &meta.calendar {
        put_u32(&mut raw, *k);
    }
    put_u16(&mut raw, checked_u16(meta.header.len(), "header"));
    raw.extend_from_slice(&meta.header);
    put_u32(&mut raw, meta.side.len() as u32);
    for s in &meta.side {
        put_u16(&mut raw, checked_u16(s.name.len(), "side name"));
        raw.extend_from_slice(s.name.as_bytes());
        put_u64(&mut raw, s.len);
    }
    // compress meta using generic coder
    let mut op2 = REnc::new();
    let mut gm = GenCtx::new();
    let mut buf = raw.clone();
    gen_code(&mut op2, &mut gm, &mut buf);
    op2.flush();
    println!("meta raw {} -> compressed {} bytes", raw.len(), op2.out.len());

    // write archive
    let mut f = File::create(out_path).unwrap();
    f.write_all(MAGIC).unwrap();
    f.write_all(&(raw.len() as u32).to_le_bytes()).unwrap();
    f.write_all(&(op2.out.len() as u32).to_le_bytes()).unwrap();
    f.write_all(&op2.out).unwrap();
    f.write_all(&(side_blob.len() as u64).to_le_bytes()).unwrap();
    f.write_all(&side_blob).unwrap();
    f.write_all(&(op.out.len() as u64).to_le_bytes()).unwrap();
    f.write_all(&op.out).unwrap();
    let tot = 16 + op2.out.len() + 8 + side_blob.len() + 8 + op.out.len();
    println!("archive written: {} bytes ({:.2} MB), total {:.1}s", tot, tot as f64 / 1e6, t0.elapsed().as_secs_f64());
}

pub fn decode(arch: &str, out_dir: &str) {
    let t0 = Instant::now();
    let data = fs::read(arch).unwrap();
    assert!(data.len() >= 8, "archive shorter than header");
    assert!(&data[..4] == &MAGIC[..4], "bad archive magic");
    let mut p = 8usize;
    let raw_len = get_u32(&data, &mut p) as usize;
    let meta_clen = get_u32(&data, &mut p) as usize;
    assert!(raw_len <= MAX_META_RAW, "meta raw length {} exceeds limit {}", raw_len, MAX_META_RAW);
    let meta_end = p.checked_add(meta_clen).expect("metadata length overflow");
    let meta_c = data.get(p..meta_end).expect("archive truncated in metadata section");
    p = meta_end;
    let side_len = get_u64(&data, &mut p) as usize;
    let side_end = p.checked_add(side_len).expect("side length overflow");
    let side_blob = data.get(p..side_end).expect("archive truncated in side section");
    p = side_end;
    let arith_len = get_u64(&data, &mut p) as usize;
    let arith_end = p.checked_add(arith_len).expect("arithmetic length overflow");
    let arith = data.get(p..arith_end).expect("archive truncated in arithmetic section");

    let mut op = RDec::new(meta_c);
    let mut gm = GenCtx::new();
    let mut raw = vec![0u8; raw_len];
    gen_code(&mut op, &mut gm, &mut raw);

    let mut q = 0usize;
    // 元数据来自解码结果或外部归档，计数先按 raw 长度收紧再预分配，避免超额分配。
    let nd = get_u32(&raw, &mut q) as usize;
    let mut daily: Vec<DailyMeta> = Vec::with_capacity(nd.min(raw.len() / 4));
    for _ in 0..nd {
        let nl = get_u16(&raw, &mut q) as usize;
        let name = String::from_utf8(raw.get(q..q + nl).expect("truncated daily name").to_vec()).unwrap();
        q += nl;
        let ne = get_u16(&raw, &mut q) as usize;
        let mut excs = Vec::with_capacity(ne.min(raw.len() / 6));
        for _ in 0..ne {
            let r = get_u32(&raw, &mut q);
            let ll = get_u16(&raw, &mut q) as usize;
            let line = raw.get(q..q + ll).expect("truncated exception line").to_vec();
            q += ll;
            excs.push((r, line));
        }
        daily.push(DailyMeta { name, excs });
    }
    let ncal = get_u32(&raw, &mut q) as usize;
    let mut calendar: Vec<u32> = Vec::with_capacity(ncal.min(raw.len() / 4));
    for _ in 0..ncal {
        calendar.push(get_u32(&raw, &mut q));
    }
    let hl = get_u16(&raw, &mut q) as usize;
    let header = raw.get(q..q + hl).expect("truncated header").to_vec();
    q += hl;
    let ns = get_u32(&raw, &mut q) as usize;
    let mut side: Vec<SideMeta> = Vec::with_capacity(ns.min(raw.len() / 10));
    for _ in 0..ns {
        let nl = get_u16(&raw, &mut q) as usize;
        let name = String::from_utf8(raw.get(q..q + nl).expect("truncated side name").to_vec()).unwrap();
        q += nl;
        let len = get_u64(&raw, &mut q);
        side.push(SideMeta { name, len });
    }

    let out_root = PathBuf::from(out_dir);
    fs::create_dir_all(out_root.join("daily")).unwrap();
    // write side files
    let mut sp = 0usize;
    for s in &side {
        let dst = safe_out_path(&out_root, &s.name);
        if let Some(par) = dst.parent() {
            fs::create_dir_all(par).unwrap();
        }
        let blob = side_blob.get(sp..sp + s.len as usize).expect("truncated side blob");
        fs::write(&dst, blob).unwrap();
        sp += s.len as usize;
    }
    println!("meta decoded ({} daily, {} side), {:.1}s", daily.len(), side.len(), t0.elapsed().as_secs_f64());

    let mut op = RDec::new(arith);
    let mut md = crate::model::Models::new();
    let mut total_rows: u64 = 0;
    for (fi, d) in daily.iter().enumerate() {
        let mut cf = Cols::new(0);
        let mut segs: Vec<crate::segment::Seg> = Vec::new();
        let code_s = code_from_name(&d.name);
        let cut_idx = calendar.iter().position(|&k| k >= CUT_INDEX_KEY).map(|x| x as i32).unwrap_or(i32::MAX);
        code_file(&mut op, &mut md, &mut cf, &mut segs, &d.excs, &code_s, cut_idx, &calendar);
        total_rows += cf.n as u64;
        // build output
        let mut out: Vec<u8> = Vec::with_capacity(cf.n * 100 + header.len() + 2);
        out.extend_from_slice(&header);
        out.extend_from_slice(b"\r\n");
        // exceptions map
        let mut exc_map: HashMap<u32, &Vec<u8>> = HashMap::new();
        for (r, line) in &d.excs {
            exc_map.insert(*r, line);
        }
        let code = code_from_name(&d.name);
        let code = code.as_bytes();
        let mut dstr = [0u8; 10];
        for i in 0..cf.n {
            if cf.exc[i] != 0 {
                out.extend_from_slice(exc_map.get(&(i as u32)).unwrap());
                out.extend_from_slice(b"\r\n");
                continue;
            }
            // 解析期已校验日期合法性；格式化必须无条件执行以填充 dstr。
            assert!((cf.date[i] as usize) < calendar.len(), "date index {} out of calendar range", cf.date[i]);
            let date_ok = fmt_date(&mut dstr, calendar[cf.date[i] as usize]);
            debug_assert!(date_ok, "date key must be valid after parsing");
            out.extend_from_slice(&dstr);
            out.push(b',');
            out.extend_from_slice(code);
            out.push(b',');
            fmt_price(&mut out, cf.o[i]);
            out.push(b',');
            fmt_price(&mut out, cf.h[i]);
            out.push(b',');
            fmt_price(&mut out, cf.l[i]);
            out.push(b',');
            fmt_price(&mut out, cf.c[i]);
            out.push(b',');
            fmt_price(&mut out, cf.pc[i]);
            out.push(b',');
            if cf.mvol[i] == 0 {
                push_u64(&mut out, cf.vol[i] as u64);
            }
            out.push(b',');
            if cf.mamt[i] == 0 {
                fmt_price(&mut out, cf.amt[i]);
            }
            out.push(b',');
            out.push(b'3');
            out.push(b',');
            if cf.mturn[i] == 0 {
                fmt_micro(&mut out, cf.turn[i]);
            }
            out.push(b',');
            out.push(b'0' + cf.ts[i]);
            out.push(b',');
            if cf.mpct[i] == 0 {
                fmt_micro(&mut out, cf.pct[i]);
            }
            out.push(b',');
            out.push(b'0' + cf.st[i]);
            out.extend_from_slice(b"\r\n");
        }
        fs::write(safe_out_path(&out_root, &d.name), &out).unwrap();
        if (fi + 1) % 500 == 0 {
            println!("  decoded {}/{} ({:.1}s)", fi + 1, daily.len(), t0.elapsed().as_secs_f64());
        }
    }
    println!("decoded rows {}, done {:.1}s", total_rows, t0.elapsed().as_secs_f64());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_out_path_accepts_nested_relative_names() {
        let p = safe_out_path(Path::new("/out"), "股市/adjust/adj_sh600000.csv");
        assert!(p.ends_with("adj_sh600000.csv"));
    }

    #[test]
    #[should_panic(expected = "unsafe archive entry name")]
    fn safe_out_path_rejects_parent_component() {
        safe_out_path(Path::new("/out"), "股市/../../evil.txt");
    }

    #[test]
    #[should_panic(expected = "unsafe archive entry name")]
    fn safe_out_path_rejects_drive_letter() {
        safe_out_path(Path::new("/out"), "C:/evil.txt");
    }

    #[test]
    fn code_from_name_handles_short_and_non_ascii() {
        assert_eq!(code_from_name("daily/d_sh600000.csv"), "sh.600000");
        assert_eq!(code_from_name("x"), "");
        assert_eq!(code_from_name("d_"), "");
        assert_eq!(code_from_name("daily/测试.csv"), "");
    }

    #[test]
    #[should_panic(expected = "exceeds limit")]
    fn decode_rejects_oversized_meta_raw_before_allocating() {
        let mut path = std::env::temp_dir();
        path.push(format!("qpk_bad_rawlen_{}.qpk", std::process::id()));
        let mut data = Vec::new();
        data.extend_from_slice(MAGIC);
        data.extend_from_slice(&u32::MAX.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u64.to_le_bytes());
        data.extend_from_slice(&0u64.to_le_bytes());
        fs::write(&path, &data).unwrap();
        let out_dir = std::env::temp_dir().join(format!("qpk_bad_out_{}", std::process::id()));
        decode(path.to_str().unwrap(), out_dir.to_str().unwrap());
    }
}

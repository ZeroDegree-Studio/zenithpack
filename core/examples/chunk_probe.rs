//! 分块并行熵编码的可行性探针：测量“每块重置模型”带来的码流体积代价。
//!
//! 用法：`cargo run --release --example chunk_probe -- <plain_daily_dir>`。
//! 以同一份全市场日历和相同的文件顺序，分别用 1 个编码器（现状）与 K 个
//! 独立编码器（每块新建 Models + REnc，块内按顺序编码连续文件子集）编码，
//! 打印各 K 的码流字节数与耗时。该探针不产出归档，不改动现格式。

use std::collections::{BTreeSet, HashMap};
use std::env;
use std::fs;
use std::path::Path;
use std::time::Instant;

use qpk::code_file::code_file;
use qpk::codec::REnc;
use qpk::config::CUT_INDEX_KEY;
use qpk::model::Models;
use qpk::parse::{date_key, parse_daily};
use qpk::segment::build_segments;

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

struct FileData {
    name: String,
    content: Vec<u8>,
}

fn encode_slice(files: &[FileData], dmap: &HashMap<u32, i32>, calendar: &[u32]) -> (usize, u64) {
    let cut_idx = calendar.iter().position(|&k| k >= CUT_INDEX_KEY).map(|x| x as i32).unwrap_or(i32::MAX);
    let mut op = REnc::new();
    let mut md = Models::new();
    let mut rows = 0u64;
    for f in files {
        let code = code_from_name(&f.name);
        let (mut cf, excs) = parse_daily(&f.content, code.as_bytes(), dmap);
        let mut segs = build_segments(&cf);
        code_file(&mut op, &mut md, &mut cf, &mut segs, &excs, &code, cut_idx, calendar);
        rows += cf.n as u64;
    }
    op.flush();
    (op.out.len(), rows)
}

fn main() {
    let dir = env::args().nth(1).expect("usage: chunk_probe <plain_daily_dir>");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
        .filter(|n| n.ends_with(".csv"))
        .collect();
    names.sort();
    let mut cal_set: BTreeSet<u32> = BTreeSet::new();
    let mut files: Vec<FileData> = Vec::with_capacity(names.len());
    for nm in &names {
        let content = fs::read(Path::new(&dir).join(nm)).unwrap();
        let mut it = content.split(|&b| b == b'\n');
        it.next();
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
        files.push(FileData { name: nm.clone(), content });
    }
    let calendar: Vec<u32> = cal_set.into_iter().collect();
    let mut dmap: HashMap<u32, i32> = HashMap::new();
    for (i, k) in calendar.iter().enumerate() {
        dmap.insert(*k, i as i32);
    }
    println!("files {} calendar {}", files.len(), calendar.len());

    let t = Instant::now();
    let (base, rows) = encode_slice(&files, &dmap, &calendar);
    println!("K=1  bytes {} ({:.3} MB) rows {} {:.1}s bits/row {:.4}", base, base as f64 / 1e6, rows, t.elapsed().as_secs_f64(), base as f64 * 8.0 / rows as f64);

    for &k in &[2usize, 4, 8, 16] {
        let mut parts: Vec<&[FileData]> = Vec::new();
        let n = files.len();
        let mut start = 0usize;
        for i in 0..k {
            let end = (i + 1) * n / k;
            parts.push(&files[start..end]);
            start = end;
        }
        let t = Instant::now();
        let sizes: Vec<(usize, u64)> = std::thread::scope(|s| {
            let hs: Vec<_> = parts.iter().map(|p| {
                let dmap = &dmap;
                let calendar = &calendar;
                s.spawn(move || encode_slice(p, dmap, calendar))
            }).collect();
            hs.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let total: usize = sizes.iter().map(|x| x.0).sum();
        let elapsed = t.elapsed().as_secs_f64();
        let delta = total as i64 - base as i64;
        println!(
            "K={:<3} bytes {} ({:.3} MB) delta {:+.3} MB ({:+.3}%) {:.1}s",
            k, total, total as f64 / 1e6, delta as f64 / 1e6, delta as f64 / base as f64 * 100.0, elapsed
        );
    }
}

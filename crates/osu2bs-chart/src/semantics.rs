//! 阶段A：语义还原。从展平事件流里尽可能还原谱师意图，输出纯分析结果——
//! 本层无 RNG、无放置决策，只回答「这是什么」：
//!   - burst 簇（滚奏手势 → 后端转点键墙）
//!   - 乐句分段 + 内容哈希 + 模体标记（谱师的刻意重复）
//!   - 空间宏手势：旋转（画圆）→ 每事件的切线刀向建议
//! 编排/落地层（style 掷骰、place_notes）只消费本层输出。

use crate::convert::{DL, DOWN, DR, LEFT, RIGHT, UL, UP, UR};
use crate::osu::Ev;
use crate::params::Params;
use std::collections::HashMap;
use std::f64::consts::PI;

/// 乐句级空间宏手势
pub(crate) enum Gesture {
    /// 位置绕质心单调旋转（如「画圆」slider 环）；cw = 屏幕上顺时针
    Rotation { cw: bool },
}

pub(crate) struct PhraseSem {
    pub s: usize,
    pub e: usize,
    pub hash: u64,   // 全哈希：节奏+类型+相对形状（放置种子用）
    pub coarse: u64, // 粗哈希：仅节奏+滑条位（风格继承用）
    pub motif: bool, // 全哈希全曲出现 ≥2 次 = 谱师的刻意重复
    pub gesture: Option<Gesture>,
}

pub(crate) struct Semantics {
    pub bursts: Vec<i64>,          // 事件 → burst id（-1 = 非 burst）
    pub phrases: Vec<PhraseSem>,
    pub phrase_of: Vec<usize>,     // 事件 → 乐句下标
    pub gdir: Vec<Option<u8>>,     // 事件 → 手势刀向建议（旋转乐句的切线八方向）
}

pub(crate) fn analyze(ev: &[Ev], p: &Params) -> Semantics {
    let n = ev.len();
    let bursts = detect_bursts(ev, p);

    // 乐句分段（osu new-combo = 乐句边界）
    let mut bounds: Vec<usize> = vec![0];
    bounds.extend((1..n).filter(|&i| ev[i].nc));
    bounds.push(n);
    bounds.sort_unstable();
    bounds.dedup();

    let mut phrases: Vec<PhraseSem> = Vec::new();
    let mut phrase_of = vec![0usize; n];
    let mut hash_count: HashMap<u64, usize> = HashMap::new();
    for k in 0..bounds.len() - 1 {
        let (s, e) = (bounds[k], bounds[k + 1]);
        if e <= s {
            continue;
        }
        let (hash, coarse) = phrase_hashes(&ev[s..e]);
        *hash_count.entry(hash).or_insert(0) += 1;
        let gesture = detect_rotation(&ev[s..e], p);
        let pk = phrases.len();
        for i in s..e {
            phrase_of[i] = pk;
        }
        phrases.push(PhraseSem { s, e, hash, coarse, motif: false, gesture });
    }
    for ph in phrases.iter_mut() {
        ph.motif = hash_count[&ph.hash] >= 2;
    }

    // 旋转乐句：给每个非 burst 事件算切线刀向
    let mut gdir = vec![None; n];
    for ph in &phrases {
        if let Some(Gesture::Rotation { cw }) = ph.gesture {
            let evs = &ev[ph.s..ph.e];
            let cx = evs.iter().map(|e| e.x).sum::<f64>() / evs.len() as f64;
            let cy = evs.iter().map(|e| e.y).sum::<f64>() / evs.len() as f64;
            for i in ph.s..ph.e {
                if bursts[i] >= 0 {
                    continue; // 滚奏归墙管
                }
                // 标准坐标（y 翻转）下该点的角度；切线 = 角度 ±90°
                let ang = (-(ev[i].y - cy)).atan2(ev[i].x - cx);
                let tan = if cw { ang - PI / 2.0 } else { ang + PI / 2.0 };
                gdir[i] = Some(octant(tan));
            }
        }
    }

    Semantics { bursts, phrases, phrase_of, gdir }
}

/// 乐句内容哈希（FNV-1a）：全哈希含重音与形状；粗哈希只含节奏+滑条位。
/// 均不含绝对坐标——移调重复命中相同哈希，「同手势换位置」正是原谱设计。
fn phrase_hashes(ev: &[Ev]) -> (u64, u64) {
    let (mut h, mut g) = (0xcbf2_9ce4_8422_2325u64, 0xcbf2_9ce4_8422_2325u64);
    let fnv = |acc: &mut u64, v: u64| {
        *acc ^= v;
        *acc = acc.wrapping_mul(0x0000_0100_0000_01b3);
    };
    let t0 = ev[0].ms;
    let (mut px, mut py) = (ev[0].x, ev[0].y);
    for e in ev {
        let beat = ((e.ms - t0 + 2) / 5) as u64;
        let sld = (e.sid >= 0) as u64;
        fnv(&mut g, beat);
        fnv(&mut g, sld);
        fnv(&mut h, beat);
        fnv(&mut h, (e.accent as u64) | (sld << 1) | ((e.edge.clamp(0, 3) as u64) << 2));
        fnv(&mut h, (((e.x - px) / 64.0).round() as i64 + 32) as u64);
        fnv(&mut h, (((e.y - py) / 64.0).round() as i64 + 32) as u64);
        (px, py) = (e.x, e.y);
    }
    (h, g)
}

/// 两档并簇：间隔 ≤BURST_HARD 无条件并入；≤BURST_GAP 还需空间紧凑
/// （离簇质心 ≤BURST_RADIUS 像素）或簇已成形（≥BURST_MIN）。
/// 链一断就结算，不足 BURST_MIN 的簇不算 burst（bid 保持 -1）。
fn detect_bursts(ev: &[Ev], p: &Params) -> Vec<i64> {
    let n = ev.len();
    let mut bid = vec![-1i64; n];
    let mut cur: Vec<usize> = Vec::new();
    let mut next_id = 0i64;
    let flush = |cur: &mut Vec<usize>, bid: &mut Vec<i64>, next_id: &mut i64| {
        if cur.len() >= p.burst_min {
            for &k in cur.iter() {
                bid[k] = *next_id;
            }
            *next_id += 1;
        }
        cur.clear();
    };
    for i in 0..n {
        if cur.is_empty() {
            cur.push(i);
            continue;
        }
        let gap = (ev[i].ms - ev[i - 1].ms) as f64 / 1000.0;
        let cx = cur.iter().map(|&k| ev[k].x).sum::<f64>() / cur.len() as f64;
        let cy = cur.iter().map(|&k| ev[k].y).sum::<f64>() / cur.len() as f64;
        let dist = (ev[i].x - cx).hypot(ev[i].y - cy);
        if gap <= p.burst_hard
            || (gap <= p.burst_gap && (dist <= p.burst_radius || cur.len() >= p.burst_min))
        {
            cur.push(i);
        } else {
            flush(&mut cur, &mut bid, &mut next_id);
            cur.push(i);
        }
    }
    flush(&mut cur, &mut bid, &mut next_id);
    bid
}

/// 旋转检测：去重后的位置点绕质心角度单调同向、总转角 ≥200°、
/// 半径不塌（≥40px）、至少 4 个点。命中即「画圆」类手势。
/// 密度门槛：事件中位间隔 ≤ ROT_MAX_GAP——画圆只在连续快速挥动时
/// 才有观感，稀疏乐句（如低难度）跟随切线只会产出连续同向刀。
fn detect_rotation(ev: &[Ev], p: &Params) -> Option<Gesture> {
    if ev.len() >= 2 {
        let mut gaps: Vec<i64> = ev.windows(2).map(|w| w[1].ms - w[0].ms).collect();
        gaps.sort_unstable();
        let med = gaps[gaps.len() / 2] as f64 / 1000.0;
        if med > p.rot_max_gap + 1e-6 {
            return None;
        }
    }
    let mut pts: Vec<(f64, f64)> = Vec::new();
    for e in ev {
        if pts.last().map_or(true, |&(x, y)| (x - e.x).abs() + (y - e.y).abs() > 8.0) {
            pts.push((e.x, e.y));
        }
    }
    if pts.len() < 4 {
        return None;
    }
    let cx = pts.iter().map(|p| p.0).sum::<f64>() / pts.len() as f64;
    let cy = pts.iter().map(|p| p.1).sum::<f64>() / pts.len() as f64;
    if pts.iter().any(|&(x, y)| (x - cx).hypot(y - cy) < 40.0) {
        return None; // 有点贴着质心，形状不是环
    }
    let angs: Vec<f64> = pts.iter().map(|&(x, y)| (-(y - cy)).atan2(x - cx)).collect();
    let mut total = 0.0;
    let mut deltas = Vec::new();
    for w in angs.windows(2) {
        let mut d = w[1] - w[0];
        while d > PI {
            d -= 2.0 * PI;
        }
        while d <= -PI {
            d += 2.0 * PI;
        }
        deltas.push(d);
        total += d;
    }
    let s = total.signum();
    // 允许 <15° 的反向抖动，更大反折 = 不是单调旋转
    if deltas.iter().any(|&d| d * s < -0.26) {
        return None;
    }
    if total.abs() < 3.5 {
        return None; // 总转角不足 ~200°
    }
    Some(Gesture::Rotation { cw: s < 0.0 })
}

/// 标准坐标角度 → 八方向刀向
fn octant(ang: f64) -> u8 {
    const TABLE: [u8; 8] = [RIGHT, UR, UP, UL, LEFT, DL, DOWN, DR];
    let k = ((ang / (PI / 4.0)).round() as i64).rem_euclid(8);
    TABLE[k as usize]
}

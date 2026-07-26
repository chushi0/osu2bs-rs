//! 后处理兜底：手臂预算与遮挡。两者会互相破坏对方的成果，
//! 所以 convert() 把它们迭代到不动点。

use super::*;
use std::collections::HashMap;

impl<'a> Converter<'a> {
    // ----- 甩臂后处理：同手移动必须塞进时间预算 -----
    /// 预算 = 1 + ⌊dt/REACH_STEP⌋ 格（切比雪夫距离），dt ≥0.6s 不限；
    /// 超预算就在上一颗 note 的预算半径内找空格，评分 =
    /// 离原目标的曼哈顿距离 + 舒适度惩罚 + 微量随机打散（0.2s 边界的
    /// 浮点误差靠 +1e-6 epsilon 兜住，这坑踩过两次了）
    pub(crate) fn fix_reach(&mut self) -> usize {
        let beat_s = 60.0 / self.bpm;
        let mut recent: Vec<(f64, usize)> = Vec::new();
        let mut dot_hot: HashMap<(i32, i32), f64> = HashMap::new();
        let mut prev: [Option<usize>; 2] = [None, None];
        let mut moved = 0;
        for i in 0..self.notes.len() {
            let t = self.notes[i].b * beat_s;
            recent.retain(|&(rt, _)| t - rt < self.p.occlude_t);
            if self.notes[i].dot {
                dot_hot.insert((self.notes[i].x, self.notes[i].y), t);
            }
            if let Some(pi) = prev[self.notes[i].c] {
                if !self.notes[i].dot {
                    let dt = (self.notes[i].b - self.notes[pi].b) * beat_s;
                    if dt < 0.6 {
                        let md = 1 + (dt / self.p.reach_step + 1e-6).floor() as i32;
                        let (px, py) = (self.notes[pi].x, self.notes[pi].y);
                        if (self.notes[i].x - px).abs().max((self.notes[i].y - py).abs()) > md {
                            let mut occupied: Vec<(i32, i32)> =
                                recent.iter().map(|&(_, ri)| (self.notes[ri].x, self.notes[ri].y)).collect();
                            // 别把 note 挪进点键墙阴影格：遮挡修正回头还得再挪一次
                            for (&cell, &ct) in dot_hot.iter() {
                                if t - ct < self.p.burst_shadow + 1e-6 {
                                    occupied.push(cell);
                                }
                            }
                            let mut best: Option<(f64, i32, i32)> = None;
                            for cx in (px - md).max(0)..=(px + md).min(3) {
                                for cy in (py - md).max(0)..=(py + md).min(2) {
                                    if occupied.contains(&(cx, cy)) {
                                        continue;
                                    }
                                    let mut score = ((cx - self.notes[i].x).abs() + (cy - self.notes[i].y).abs()) as f64;
                                    score += self.comfort_penalty(cx, cy, self.notes[i].stream);
                                    if cy == 2 && dt < self.p.top_gap {
                                        score += 8.0; // 急促 note 别往顶层挪（TOP_GAP 时间门的兜底面）
                                    }
                                    score += self.rng.f64() * 0.5;
                                    if best.is_none() || score < best.unwrap().0 {
                                        best = Some((score, cx, cy));
                                    }
                                }
                            }
                            if let Some((_, bx, by)) = best {
                                self.notes[i].x = bx;
                                self.notes[i].y = by;
                                moved += 1;
                            }
                        }
                    }
                }
            }
            recent.push((t, i));
            prev[self.notes[i].c] = Some(i);
        }
        moved
    }

    // ----- Z字守卫：同手三连的横向急冲反转 -----
    /// 同手连续三颗（相邻间隔均 <0.6s）横向行程一去一回、总量 ≥4 列：
    /// 两段各自都过甩臂预算，连起来却是突刺（四轮实机反馈：点键收尾
    /// 跳 (3,0) 再横跨 3 列回接双押）。把中间那颗往回拉。候选格须过
    /// 遮挡窗(前后双向)、点键阴影、异色同列、两侧手臂预算；评分 =
    /// 残余行程 + 0.5×离原位曼哈顿(保空间意图) + 舒适度 + 微量随机。
    /// 中间颗是点键/双押成员/手势乐句(gdir)则不动——墙位置、平行配对
    /// 不拆；画圆等空间手势的大幅扫动是谱师意图，实测不豁免会把
    /// FIRE BIRD 圆的最左点拽到 (3,2) 压扁整个圆。
    pub(crate) fn fix_zigzag(&mut self) -> usize {
        let beat_s = 60.0 / self.bpm;
        let n = self.notes.len();
        let mut moved = 0;
        let budget = |dt: f64| -> i32 {
            if dt < 0.6 { 1 + (dt / self.p.reach_step + 1e-6).floor() as i32 } else { 9 }
        };
        for i in 0..n {
            if self.notes[i].dot || self.notes[i].dbl || self.notes[i].gdir.is_some() {
                continue;
            }
            let hand = self.notes[i].c;
            let Some(pi) = (0..i).rev().find(|&j| self.notes[j].c == hand) else { continue };
            let Some(ni) = (i + 1..n).find(|&j| self.notes[j].c == hand) else { continue };
            let t = self.notes[i].b * beat_s;
            let dt_a = (self.notes[i].b - self.notes[pi].b) * beat_s;
            let dt_c = (self.notes[ni].b - self.notes[i].b) * beat_s;
            if dt_a >= 0.6 || dt_c >= 0.6 {
                continue;
            }
            let (ax, cx_) = (self.notes[pi].x, self.notes[ni].x);
            let zig = self.notes[i].x - ax;
            let zag = cx_ - self.notes[i].x;
            if zig * zag >= 0 || zig.abs() + zag.abs() < 4 {
                continue;
            }
            // 禁区：t 前后 occlude_t 内所有 note 的格子 + 点键阴影格 + 异色同列
            let mut occupied: Vec<(i32, i32)> = Vec::new();
            let mut lanes: Vec<i32> = Vec::new();
            for j in 0..n {
                if j == i {
                    continue;
                }
                let tj = self.notes[j].b * beat_s;
                if (tj - t).abs() < self.p.occlude_t {
                    occupied.push((self.notes[j].x, self.notes[j].y));
                }
                if self.notes[j].dot && tj <= t && t - tj < self.p.burst_shadow + 1e-6 {
                    occupied.push((self.notes[j].x, self.notes[j].y));
                }
                if self.notes[j].c != hand && (tj - t).abs() < self.p.lane_share {
                    lanes.push(self.notes[j].x);
                }
            }
            let (ay, cy_) = (self.notes[pi].y, self.notes[ni].y);
            let (bud_a, bud_c) = (budget(dt_a), budget(dt_c));
            let total0 = zig.abs() + zag.abs();
            let mut best: Option<(f64, i32, i32)> = None;
            for cx in 0..4 {
                for cy in 0..3 {
                    let total = (cx - ax).abs() + (cx_ - cx).abs();
                    if total > total0 - 2 {
                        continue; // 至少省 2 列，否则不值得挪
                    }
                    if occupied.contains(&(cx, cy)) || lanes.contains(&cx) {
                        continue;
                    }
                    if (cx - ax).abs().max((cy - ay).abs()) > bud_a
                        || (cx_ - cx).abs().max((cy_ - cy).abs()) > bud_c
                    {
                        continue;
                    }
                    let mut score = total as f64
                        + 0.5 * ((cx - self.notes[i].x).abs() + (cy - self.notes[i].y).abs()) as f64
                        + self.comfort_penalty(cx, cy, self.notes[i].stream);
                    if cy == 2 && dt_a < self.p.top_gap {
                        score += 8.0; // 急促 note 别往顶层挪
                    }
                    score += self.rng.f64() * 0.5;
                    if best.is_none() || score < best.unwrap().0 {
                        best = Some((score, cx, cy));
                    }
                }
            }
            if let Some((_, bx, by)) = best {
                self.notes[i].x = bx;
                self.notes[i].y = by;
                moved += 1;
            }
        }
        moved
    }

    // ----- 遮挡后处理：无论生成期如何都保证可见性 -----
    /// 禁区 = OCCLUDE_T 窗口内所有 note 的格子 ∪ 点键墙阴影格（BURST_SHADOW 内）。
    /// note 落进禁区就在曼哈顿距离 ≤2 的空格里挑：距离×2 + 舒适度惩罚 +
    /// 超臂预算 +20（软约束，收敛循环会再兜）+ 微量随机打散。
    /// 点键本身豁免检查（墙允许自遮挡是刻意设计），但要登记 dot_hot 时间戳。
    pub(crate) fn fix_occlusion(&mut self) -> usize {
        let beat_s = 60.0 / self.bpm;
        let mut recent: Vec<(f64, usize)> = Vec::new();
        let mut dot_hot: HashMap<(i32, i32), f64> = HashMap::new(); // 墙的视觉列车让格子的失明期远超 OCCLUDE_T
        let mut prev: [Option<usize>; 2] = [None, None];
        let mut moved = 0;
        for i in 0..self.notes.len() {
            let t = self.notes[i].b * beat_s;
            recent.retain(|&(rt, _)| t - rt < self.p.occlude_t);
            if self.notes[i].dot {
                dot_hot.insert((self.notes[i].x, self.notes[i].y), t);
                recent.push((t, i));
                prev[self.notes[i].c] = Some(i);
                continue;
            }
            let mut occupied: Vec<(i32, i32)> =
                recent.iter().map(|&(_, ri)| (self.notes[ri].x, self.notes[ri].y)).collect();
            for (&cell, &ct) in dot_hot.iter() {
                if t - ct < self.p.burst_shadow + 1e-6 {
                    occupied.push(cell);
                }
            }
            if occupied.contains(&(self.notes[i].x, self.notes[i].y)) {
                let (pdt, ppos) = match prev[self.notes[i].c] {
                    Some(pi) => ((self.notes[i].b - self.notes[pi].b) * beat_s, Some((self.notes[pi].x, self.notes[pi].y))),
                    None => (99.0, None),
                };
                let budget = if pdt < 0.6 { 1 + (pdt / self.p.reach_step + 1e-6).floor() as i32 } else { 9 };
                let mut best: Option<(f64, i32, i32)> = None;
                for cx in 0..4 {
                    for cy in 0..3 {
                        if occupied.contains(&(cx, cy)) {
                            continue;
                        }
                        let d = (cx - self.notes[i].x).abs() + (cy - self.notes[i].y).abs();
                        if d == 0 || d > 2 {
                            continue;
                        }
                        let mut score = 2.0 * d as f64 + self.comfort_penalty(cx, cy, self.notes[i].stream);
                        if cy == 2 && pdt < self.p.top_gap {
                            score += 8.0; // 急促 note 别往顶层挪（TOP_GAP 时间门的兜底面）
                        }
                        if let Some((px, py)) = ppos {
                            if (cx - px).abs().max((cy - py).abs()) > budget {
                                score += 20.0; // 超出手臂预算
                            }
                        }
                        score += self.rng.f64() * 0.5;
                        if best.is_none() || score < best.unwrap().0 {
                            best = Some((score, cx, cy));
                        }
                    }
                }
                if let Some((_, bx, by)) = best {
                    self.notes[i].x = bx;
                    self.notes[i].y = by;
                    moved += 1;
                }
            }
            recent.push((t, i));
            prev[self.notes[i].c] = Some(i);
        }
        moved
    }
}

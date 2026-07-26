//! 切割方向分配：双押配对、流交替、流向评分

use super::*;
use std::collections::HashMap;

/// 同一挥劈半球（上劈 {↑↖↗} / 下劈 {↓↙↘} / 横劈按方向单独算）：
/// 相邻同手连吃同半球 = 不交替，须先复位再同向重劈
pub(crate) fn same_swing(a: u8, b: u8) -> bool {
    let grp = |d: u8| match d {
        UP | UL | UR => 0u8,
        DOWN | DL | DR => 1,
        LEFT => 2,
        RIGHT => 3,
        _ => 4, // ANY：点键随便切，不构成半球
    };
    let (ga, gb) = (grp(a), grp(b));
    ga == gb && ga != 4
}

impl<'a> Converter<'a> {
    /// 相邻双押必须平行挥砍：绝不从共享线向两侧分开
    /// （那样起手点会落在搭档的格子里）
    fn pair_double_dirs(&mut self) {
        let mut grp: HashMap<u64, Vec<usize>> = HashMap::new();
        for (i, nt) in self.notes.iter().enumerate() {
            if nt.dbl {
                grp.entry(nt.b.to_bits()).or_default().push(i);
            }
        }
        for pair in grp.values() {
            if pair.len() != 2 {
                continue;
            }
            let (a, b) = (pair[0], pair[1]);
            let (ax, ay) = (self.notes[a].x, self.notes[a].y);
            let (bx, by) = (self.notes[b].x, self.notes[b].y);
            if (ax - bx).abs().max((ay - by).abs()) > 1 {
                continue;
            }
            let d = if ax == bx {
                // 同列上下叠：平行横切
                if ax <= 1 { LEFT } else { RIGHT }
            } else {
                // 并排 / 对角：平行竖切
                if ay.min(by) == 0 { DOWN } else { UP }
            };
            self.notes[a].pd = Some(d);
            self.notes[b].pd = Some(d);
        }
    }

    /// 时序全局遍历（每手各自维护 prev）。方向按与同手上一颗的间隔分三档：
    ///   ≤1.4×STREAM_GAP → stream_dir 流交替（垂直翻转 + 跟随横向位移）
    ///   >1.2s 或上一颗无方向 → best_single 查表（孤立 note 的标准刀向）
    ///   两者之间 → flow_dir 八方向评分
    /// 双押的平行轴由 pair_double_dirs 预定，朝向在遍历时定——时序遍历保证
    /// 处理双押那一刻两手的上一刀都已知，可在平行轴上选更交替的一头。
    /// 点键不参与但会占住 prev。
    pub(crate) fn set_directions(&mut self) {
        self.pair_double_dirs();
        let beat_s = 60.0 / self.bpm;
        let dbg = std::env::var("OSU2BS_DIR_DEBUG").is_ok();
        // 双押配对表：同拍两颗互为搭档
        let mut mate: HashMap<u64, Vec<usize>> = HashMap::new();
        for (i, nt) in self.notes.iter().enumerate() {
            if nt.dbl {
                mate.entry(nt.b.to_bits()).or_default().push(i);
            }
        }
        let mut prev: [Option<usize>; 2] = [None, None];
        let mut paired_done: std::collections::HashSet<u64> = std::collections::HashSet::new();
        for i in 0..self.notes.len() {
            let hand = self.notes[i].c;
            if self.notes[i].dot {
                prev[hand] = Some(i);
                continue;
            }
            let branch;
            if self.notes[i].dbl {
                if self.notes[i].pd.is_none() {
                    // 非相邻双押：逐颗 fallback（底层↓否则↑），按本手上一刀择优翻转
                    let d0 = if self.notes[i].y == 0 { DOWN } else { UP };
                    self.notes[i].pd =
                        Some(self.pick_parallel(d0, &[i], &prev, beat_s));
                } else if paired_done.insert(self.notes[i].b.to_bits()) {
                    // 每对只在先到的成员处决策一次（搭档处理时 prev 已被
                    // 本对污染，重评会破坏平行）
                    if let Some(pair) = mate.get(&self.notes[i].b.to_bits()) {
                        if pair.len() == 2 && self.notes[pair[0]].pd == self.notes[pair[1]].pd {
                            // 平行双押：在 ↑↔↓ / ←↔→ 里选对两手都更交替的，
                            // 平局保持 pair_double_dirs 的原选择（确定性兜底）
                            let d = self.pick_parallel(self.notes[i].pd.unwrap(), pair, &prev, beat_s);
                            let (a, b) = (pair[0], pair[1]);
                            self.notes[a].pd = Some(d);
                            self.notes[b].pd = Some(d);
                        }
                    }
                }
                self.notes[i].d = self.notes[i].pd.unwrap();
                branch = "dbl";
            } else if let Some(g) = self.notes[i].gdir {
                // 手势刀路（如旋转乐句的切线）：优先于流交替/流向评分，
                // 但仍过逆位移惩罚——贴合手势且不强迫先移手再反打。
                // 慢速消费门：同手间隔超 ROT_MAX_GAP 时切线跟随感知不到，
                // 若还与上一刀同半球（连劈）则退回流评分
                self.notes[i].d = match prev[hand] {
                    Some(pi) => {
                        let d = self.gesture_dir(pi, i, g);
                        let gap = (self.notes[i].b - self.notes[pi].b) * beat_s;
                        if gap > self.p.rot_max_gap + 1e-6 && same_swing(d, self.notes[pi].d) {
                            self.flow_dir(pi, i)
                        } else {
                            d
                        }
                    }
                    None => g,
                };
                branch = "gesture";
            } else if prev[hand].is_none() {
                self.notes[i].d = self.best_single(i);
                branch = "first";
            } else {
                let pi = prev[hand].unwrap();
                let gap = (self.notes[i].b - self.notes[pi].b) * beat_s;
                if gap <= self.p.stream_gap * 1.4 && self.notes[pi].d != ANY {
                    self.notes[i].d = self.stream_dir(pi, i);
                    branch = "stream";
                } else if gap > 1.2 || self.notes[pi].d == ANY {
                    self.notes[i].d = self.best_single(i);
                    branch = "single";
                } else if self.notes[i].phrase != self.notes[pi].phrase
                    && self.phrase_motif[self.notes[i].phrase]
                {
                    // 跨界进入模体乐句且非连流：方向链重置为「上一刀=DOWN」的
                    // 规范流评分——切断上一乐句的方向污染（重复乐句方向逐实例
                    // 一致），同时保留逆位移惩罚（不破「方向跟随位移」门）。
                    // 但一致性让位于交替：稀疏难度乐句短，相邻乐句挨个重置会
                    // 连续掷出同一规范方向；与上一刀同半球时退回普通流评分
                    let d = self.flow_dir_from(pi, i, DOWN);
                    self.notes[i].d = if same_swing(d, self.notes[pi].d) {
                        self.flow_dir(pi, i)
                    } else {
                        d
                    };
                    branch = "motif-reset";
                } else {
                    self.notes[i].d = self.flow_dir(pi, i);
                    branch = "flow";
                }
            }
            if dbg {
                eprintln!(
                    "DIRDBG hand={} b={:.2} x={} y={} d={} branch={}",
                    hand, self.notes[i].b, self.notes[i].x, self.notes[i].y, self.notes[i].d, branch
                );
            }
            prev[hand] = Some(i);
        }
    }

    /// 平行轴择向：在 d0 与其反向（↑↔↓ / ←↔→）里给 members 打分——
    /// 连劈 10 分主导（同旧行为），再叠手位连续性(0.5×|收势−起手|)与
    /// **翻越罚**：横劈后 <0.5s、手在物块高度以下、起手点却在物块上方
    /// 且要横跨 ≥1.5 格 —— 手得先爬到物块头顶再压下来（五轮实机反馈
    /// →↑←↓ 画圈的双押形态，双押分支此前是唯一无手位逻辑的方向路径）。
    /// 平局取 d0（确定性兜底）。下游 note 的流评分会从新朝向重新交替
    fn pick_parallel(&self, d0: u8, members: &[usize], prev: &[Option<usize>; 2], beat_s: f64) -> u8 {
        let flip = match d0 {
            UP => DOWN,
            DOWN => UP,
            LEFT => RIGHT,
            RIGHT => LEFT,
            _ => return d0,
        };
        let score = |cand: u8| -> f64 {
            let (cx, cy) = (LDIF[cand as usize], YDIF[cand as usize]);
            let mut s = 0.0;
            for &m in members {
                let Some(pi) = prev[self.notes[m].c] else { continue };
                let gap = (self.notes[m].b - self.notes[pi].b) * beat_s;
                if gap > 1.2 + 1e-6 {
                    continue; // 手已复位，无约束
                }
                if same_swing(cand, self.notes[pi].d) {
                    s += 10.0;
                }
                if self.notes[pi].d == ANY {
                    continue; // 点键收势无方向，只算连劈
                }
                let (lv, yv) = (LDIF[self.notes[pi].d as usize], YDIF[self.notes[pi].d as usize]);
                let dx = (self.notes[m].x - self.notes[pi].x) as f64;
                let dy = (self.notes[m].y - self.notes[pi].y) as f64;
                let (ex, ey) = (lv + cx - dx, yv + cy - dy);
                s += 0.5 * ex.hypot(ey);
                let (hx, hy) = (lv - dx, yv - dy); // 手位（相对本物块）
                if gap < 0.5 && lv.abs() >= 0.5 && -cy > 0.5 && hy <= 0.2 && (hx + cx).abs() >= 1.5 {
                    s += 2.0; // 翻越：起手点(-cx,-cy)在物块上方，手在下方远处
                }
            }
            s
        };
        if score(flip) + 1e-9 < score(d0) {
            flip
        } else {
            d0
        }
    }

    fn best_single(&self, i: usize) -> u8 {
        let b = BEST[(4 * self.notes[i].y + self.notes[i].x) as usize];
        if b == ANY { DOWN } else { b }
    }

    fn stream_dir(&self, pi: usize, i: usize) -> u8 {
        let pd = self.notes[pi].d;
        let vert = if pd == DOWN || pd == DL || pd == DR { UP } else { DOWN };
        let dx = self.notes[i].x - self.notes[pi].x;
        if dx < 0 {
            return if vert == UP { UL } else { DL };
        }
        if dx > 0 {
            return if vert == UP { UR } else { DR };
        }
        vert
    }

    /// 给 8 个方向打分：与上一刀交替，但绝不逆着 note 间的
    /// 实际位移挥砍（那会强迫先移手再反打）
    fn flow_dir(&self, pi: usize, i: usize) -> u8 {
        let lastcut = if self.notes[pi].d != ANY { self.notes[pi].d } else { DOWN };
        self.flow_dir_from(pi, i, lastcut)
    }

    /// 手势刀向评分：目标 = 语义层给的切线方向，约束 = 逆位移惩罚。
    /// 让剑贴着谱师画的形状走，同时不违反「方向跟随位移」门
    fn gesture_dir(&self, pi: usize, i: usize, target: u8) -> u8 {
        let beat_s = 60.0 / self.bpm;
        let gap = (self.notes[i].b - self.notes[pi].b) * beat_s;
        let (tx, ty) = (LDIF[target as usize], YDIF[target as usize]);
        let dx = (self.notes[i].x - self.notes[pi].x) as f64;
        let dy = (self.notes[i].y - self.notes[pi].y) as f64;
        let travel = gap < 1.2; // 间隔够长时手已自由，位移约束不再必要
        // 手位连续性（同 flow_dir_from）：上一刀收势点相对本物块的方位
        let (lv, yv) = if self.notes[pi].d != ANY {
            (LDIF[self.notes[pi].d as usize], YDIF[self.notes[pi].d as usize])
        } else {
            (0.0, 0.0) // 点键收势视为原地
        };
        let (hx, hy) = (lv - dx, yv - dy);
        let mut best: Option<(f64, u8)> = None;
        for d in [UP, DOWN, LEFT, RIGHT, UL, UR, DL, DR] {
            let (cx, cy) = (LDIF[d as usize], YDIF[d as usize]);
            let mut pen = 1.0 - (cx * tx + cy * ty); // 0 = 正中切线
            if travel {
                if dx != 0.0 && cx != 0.0 && (cx > 0.0) != (dx > 0.0) {
                    pen += 3.0 * dx.abs();
                }
                if dy != 0.0 && cy != 0.0 && (cy > 0.0) != (dy > 0.0) {
                    pen += 1.5 * dy.abs();
                }
                let ex = hx + cx;
                let ey = hy + cy;
                pen += 0.5 * ex.hypot(ey);
                if hx * (-cx) + hy * (-cy) < -0.01 && ex.hypot(ey) >= 1.5 {
                    pen += 1.5; // 画圈门：起手点在物块背面
                }
            }
            if best.is_none() || pen < best.unwrap().0 {
                best = Some((pen, d));
            }
        }
        best.unwrap().1
    }

    /// 同 flow_dir，但「上一刀」可指定（模体乐句入口用规范值切断方向链污染）
    ///
    /// 评分 = 刀向交替(手腕反转节律) + 手位连续性(0.5×收势点到起手点距离)。
    /// 收势点=上一颗位置+刀向，起手点=下一颗位置−候选刀向；距离大 = 手要
    /// 先绕到物块另一侧再劈（三轮实机反馈：横劈把手带到侧面后接纵向刀，
    /// 手被迫 →↑←↓ 画圈）。纯手位距离不能替代交替项——实测会放纵
    /// 顺位移的同向连劈(staircase)，连劈DD 涨 4~5 倍且破横相悖门
    fn flow_dir_from(&self, pi: usize, i: usize, lastcut: u8) -> u8 {
        let (lv, yv) = (LDIF[lastcut as usize], YDIF[lastcut as usize]);
        let dx = (self.notes[i].x - self.notes[pi].x) as f64;
        let dy = (self.notes[i].y - self.notes[pi].y) as f64;
        let mut best: Option<(f64, u8)> = None;
        // 手位(上一刀收势点)相对下一颗物块的方位
        let (hx, hy) = (lv - dx, yv - dy);
        for d in [UP, DOWN, LEFT, RIGHT, UL, UR, DL, DR] {
            let (cx, cy) = (LDIF[d as usize], YDIF[d as usize]);
            let ex = lv + cx - dx;
            let ey = yv + cy - dy;
            let mut pen = 1.0 + cx * lv + cy * yv + 0.5 * ex.hypot(ey);
            // 画圈门：起手点(−候选刀向)落在物块背面(与手位点积<0)且离手
            // ≥1.5 格 —— 手必须绕过物块才能起手，正是实机反馈的 →↑←↓ 圈
            if hx * (-cx) + hy * (-cy) < -0.01 && ex.hypot(ey) >= 1.5 {
                pen += 1.5;
            }
            if dx != 0.0 && cx != 0.0 && (cx > 0.0) != (dx > 0.0) {
                pen += 3.0 * dx.abs(); // 逆横向位移挥砍
            }
            if dy != 0.0 && cy != 0.0 && (cy > 0.0) != (dy > 0.0) {
                pen += 1.5 * dy.abs(); // 逆纵向位移挥砍
            }
            pen -= 0.3 * (cx * dx + cy * dy); // 顺位移小奖励
            if cy > 0.0 {
                pen += 0.25; // 轻微下切偏好
            }
            if cy > 0.0 && self.notes[i].y == 2 {
                pen += 0.5; // 顶排上挑收尾在头顶
            }
            if best.is_none() || pen < best.unwrap().0 {
                best = Some((pen, d));
            }
        }
        best.unwrap().1
    }
}

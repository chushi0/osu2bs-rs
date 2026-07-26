//! 乐句风格、burst 检测、手分配与格子定位

use super::*;
use crate::semantics::Semantics;
use crate::styles::{CROSS, STYLES, STYLE_NAMES, STYLE_W};
use std::collections::HashMap;

impl<'a> Converter<'a> {
    // ----- 编排：乐句风格掷骰（消费语义层的分段/哈希/模体） -----
    pub(crate) fn assign_styles(&mut self, sem: &Semantics) {
        let ev = self.events;
        let n = ev.len();
        self.style_of = vec![0; n]; // 默认 neutral
        self.phrase_of = sem.phrase_of.clone();
        self.phrase_seeds.clear();
        let mut usage: HashMap<usize, usize> = HashMap::new();
        let mut prev: Option<usize> = None;
        let mut prev_coarse: Option<u64> = None;
        for ph in &sem.phrases {
            let (s, e, hash, coarse) = (ph.s, ph.e, ph.hash, ph.coarse);
            // 内容寻址随机：乐句种子 = 文件种子 ⊕ 全哈希。相同内容（含移调）
            // 的乐句拿到相同种子 → 相同的风格掷骰与放置决策，重复自然涌现
            let pseed = self.seed ^ hash;
            // <4 个物件的微型乐句不掷骰；节奏同型的乐句（精确重复或变奏）
            // 风格跟随——谱师的刻意重复优先于多样性；其余按密度 <2.5 事件/秒
            // 判「稀疏」，只有稀疏乐句才允许掷出 cross（交叉排列在密集段会打架）
            let name = if e - s < 4 && prev.is_some() {
                prev.unwrap() // 微型乐句：沿用当前风格
            } else if prev_coarse == Some(coarse) && prev.is_some() {
                prev.unwrap() // 原谱节奏重复（含旋转/重音变奏）→ 风格跟随
            } else {
                let dur = (ev[e - 1].ms - ev[s].ms) as f64 / 1000.0;
                let dens = if dur > 0.001 { (e - s) as f64 / dur } else { 99.0 };
                self.roll_style(pseed, prev, dens < 2.5)
            };
            self.phrase_seeds.push(pseed);
            self.phrase_motif.push(ph.motif);
            for i in s..e {
                self.style_of[i] = name;
            }
            *usage.entry(name).or_insert(0) += 1;
            prev = Some(name);
            prev_coarse = Some(coarse);
        }
        let mut pairs: Vec<(usize, usize)> = usage.into_iter().collect();
        pairs.sort_unstable();
        self.style_usage = pairs.into_iter().map(|(i, c)| (STYLE_NAMES[i].to_string(), c)).collect();
    }

    fn roll_style(&mut self, pseed: u64, prev: Option<usize>, sparse: bool) -> usize {
        // 掷骰用乐句自己的种子（⊕ 常数使风格流独立于放置流），
        // 相同内容的乐句永远掷出相同结果
        let mut rng = Rng::new(pseed ^ 0x5354_594c);
        let mut name = prev.unwrap_or(0);
        for _ in 0..2 {
            // 重掷一次以避免紧邻重复（仅对内容不同的乐句；原谱重复不走这里）
            let names: Vec<usize> = (0..STYLES.len()).filter(|&i| i != CROSS || sparse).collect();
            let w: Vec<f64> = names.iter().map(|&i| STYLE_W[i]).collect();
            name = names[rng.weighted(&w)];
            if Some(name) != prev {
                return name;
            }
        }
        name
    }

    // ----- 手分配与定位 -----
    /// 逐事件决定用哪只手、落在哪个格子。分支优先级从高到低：
    ///   burst 簇 → 无方向点键墙（跟随 osu 轨迹）
    ///   finish 重音且两手都空 → 双押
    ///   长滑条尾 → 跟滑条头同手（之后连 arc）
    ///   流内（与前一事件间隔 ≤STREAM_GAP）→ 左右强制交替
    ///   其余 → 按 osu x 半场空间分手
    pub(crate) fn place_notes(&mut self, sem: &Semantics) {
        let ev = self.events;
        let n = ev.len();
        let burst = &sem.bursts;
        let mut last_t = [-10.0f64; 2];
        let mut last_hand = BLUE;
        let mut last_double = -10.0f64;
        let mut slider_head_note: HashMap<i64, usize> = HashMap::new();
        let mut slider_dur: HashMap<i64, f64> = HashMap::new();
        let mut wall: HashMap<i64, (i32, i32)> = HashMap::new(); // burst id -> (墙对左列, 层)
        let mut cur_phrase = usize::MAX;
        for i in 0..n {
            let e = &ev[i];
            let style = &STYLES[self.style_of[i]];
            if self.phrase_of[i] != cur_phrase {
                cur_phrase = self.phrase_of[i];
                self.cur_phrase = cur_phrase;
                // 乐句边界重置随机流：相同内容的乐句 → 相同的放置决策序列
                self.rng = Rng::new(self.phrase_seeds[cur_phrase]);
                // 起手奇偶归一（仅模体乐句）：起手手由乐句种子决定——重复乐句
                // 不再因上一乐句收尾手不同而红蓝互换。间隔 ≥MIN_HAND_GAP 才动
                // （更近的真连续流切手会毁交替）；接缝处偶发同手两连是可接受代价
                let gp = if i > 0 { (e.ms - ev[i - 1].ms) as f64 / 1000.0 } else { 10.0 };
                if self.phrase_motif[cur_phrase] && gp >= self.p.min_hand_gap {
                    last_hand = if (self.phrase_seeds[cur_phrase] >> 9) & 1 == 0 { BLUE } else { RED };
                }
            }
            if e.sid >= 0 && e.edge == 0 {
                if let Some(j) = (i + 1..n).find(|&k| ev[k].sid == e.sid) {
                    slider_dur.insert(e.sid, (ev[j].ms - e.ms) as f64 / 1000.0);
                }
            }
            let t = e.ms as f64 / 1000.0;
            let gap_prev = if i > 0 { t - ev[i - 1].ms as f64 / 1000.0 } else { 10.0 };
            let gap_next = if i < n - 1 { ev[i + 1].ms as f64 / 1000.0 - t } else { 10.0 };
            let in_stream = gap_prev <= self.p.stream_gap || gap_next <= self.p.stream_gap;

            if burst[i] >= 0 {
                // 快速簇 → 点键流，跟随 osu 轨迹
                let b = burst[i];
                let tp = ((e.x / 512.0 * 2.0).round_ties_even() as i32).clamp(0, 2);
                let tl = if e.y > 192.0 { 0 } else { 1 };
                match wall.get_mut(&b) {
                    None => {
                        wall.insert(b, (tp, tl));
                    }
                    Some(w) => {
                        // 每击最多平移 1 格
                        w.0 += (tp > w.0) as i32 - (tp < w.0) as i32;
                        w.1 += (tl > w.1) as i32 - (tl < w.1) as i32;
                    }
                }
                let hand = if last_hand == BLUE { RED } else { BLUE };
                if t - last_t[hand] < 0.06 {
                    self.dropped += 1;
                    continue;
                }
                let wp = *wall.get(&b).unwrap();
                let line = wp.0 + if hand == RED { 0 } else { 1 };
                let wl = if wp.0 == 1 { 0 } else { wp.1 }; // 居中墙保持底层
                let idx = self.emit(t, hand, line, wl, false, true);
                self.notes[idx].d = ANY;
                self.notes[idx].dot = true;
                last_t[hand] = t;
                last_hand = hand;
                continue;
            }

            let dur = *slider_dur.get(&e.sid).unwrap_or(&0.0);
            let hold_tail =
                slider_head_note.contains_key(&e.sid) && e.edge >= 1 && dur >= self.p.arc_min_dur;

            // 双押判定五条件：finish 重音 + 不是长押尾 + 前面有 0.2s 余量 +
            // 距上次双押 ≥DOUBLE_MIN_SPACING + 两手都空到 MIN_HAND_GAP 以上
            if e.accent
                && !hold_tail
                && gap_prev >= 0.2
                && t - last_double >= self.p.double_min_spacing
                && t - last_t[RED] >= self.p.min_hand_gap
                && t - last_t[BLUE] >= self.p.min_hand_gap
            {
                let &(rl, bl) = self.rng.choice(style.dbl);
                let layer = if e.y <= 192.0 && !(rl == 1 || rl == 2) { 1 } else { 0 };
                self.emit(t, RED, rl, layer, true, false);
                let nb = self.emit(t, BLUE, bl, layer, true, false);
                last_t[RED] = t;
                last_t[BLUE] = t;
                last_double = t;
                last_hand = BLUE;
                if e.sid >= 0 && e.edge == 0 && dur >= self.p.arc_min_dur {
                    slider_head_note.insert(e.sid, nb);
                }
                continue;
            }

            let mut spatial = false;
            let mut hand;
            if hold_tail {
                hand = self.notes[slider_head_note[&e.sid]].c;
            } else if in_stream && gap_prev <= self.p.stream_gap {
                hand = if last_hand == BLUE { RED } else { BLUE };
            } else {
                hand = if e.x < 256.0 { RED } else { BLUE };
                spatial = true;
            }

            // 选中的手太忙时先试换手；两手都 <60ms 才丢弃——
            // 这是全流程唯一吞 note 的地方（「不吞 note」规则的物理下限），计入 dropped
            if t - last_t[hand] < self.p.min_hand_gap {
                let other = if hand == BLUE { RED } else { BLUE };
                if !hold_tail && t - last_t[other] >= self.p.min_hand_gap {
                    hand = other;
                } else if t - last_t[hand] < 0.06 {
                    self.dropped += 1;
                    continue;
                }
            }

            let (line, layer) = self.position(hand, e.x, e.y, in_stream, self.style_of[i], t, !spatial);
            let idx = self.emit(t, hand, line, layer, false, in_stream);
            self.notes[idx].gdir = sem.gdir[i]; // 语义层的手势刀向建议（定向阶段消费）
            last_t[hand] = t;
            last_hand = hand;
            if e.sid >= 0 && dur >= self.p.arc_min_dur {
                if e.edge == 0 {
                    slider_head_note.insert(e.sid, idx);
                } else if let Some(&h) = slider_head_note.get(&e.sid) {
                    self.arcs.push((h, idx));
                    slider_head_note.insert(e.sid, idx);
                }
            }
        }
    }

    /// 把 osu 坐标映射到 4×3 网格。守卫按固定顺序执行，后面的可以推翻前面的结果：
    /// 列选择(含抖动) → 轨道共享守卫 → 层映射(+high 抬升) → 自叠破除 →
    /// 流顶层封顶 → 视线守卫 → 同格兜底。顺序即优先级，动这里必须重跑质量门。
    fn position(&mut self, hand: usize, x: f64, y: f64, stream: bool, style_idx: usize, t: f64, full: bool) -> (i32, i32) {
        let style = &STYLES[style_idx];
        let cols: &[i32] = if hand == RED { style.red } else { style.blue };
        let frac = if full {
            // 交替选出的手：x 可能在屏幕任意位置
            x.clamp(0.0, 511.0) / 512.0
        } else {
            // 空间选出的手：x 在本手半场内
            let f = if hand == RED { x / 256.0 } else { (x - 256.0) / 256.0 };
            f.clamp(0.0, 0.999)
        };
        let idx = ((frac * cols.len() as f64) as usize).min(cols.len() - 1);
        let mut line = cols[idx];
        if !stream && cols.len() > 1 && self.rng.f64() < self.p.jitter_p {
            line = cols[(idx + 1) % cols.len()]; // 列抖动
        }
        // 轨道共享守卫：不落入对手刚用过的列
        let other = self.last_emit[1 - hand];
        let clash = matches!(other, Some((ot, _, _)) if t - ot < self.p.lane_share);
        let oline = other.map(|(_, l, _)| l).unwrap_or(-9);
        let olayer = other.map(|(_, _, l)| l).unwrap_or(-9);
        if clash && line == oline {
            let alts: Vec<i32> = cols.iter().copied().filter(|&c| c != oline).collect();
            if !alts.is_empty() {
                line = alts[idx.min(alts.len() - 1)];
            }
        }
        let yy = y.clamp(0.0, 383.0);
        let mut layer = if yy < 96.0 { 2 } else if yy < 240.0 { 1 } else { 0 }; // osu y 向下增长；上顶层需要明确意图
        if style.bias != 0 {
            layer = layer.max(1); // high 乐句离开底层，但绝不强制头顶
        }
        // 自叠破除：同手短时间内不得骑在一条列上
        if let Some((st, sline, slayer)) = self.last_emit[hand] {
            if t - st < 0.45 && line == sline {
                let banned = if clash { oline } else { -1 };
                let alts: Vec<i32> = cols.iter().copied().filter(|&c| c != sline && c != banned).collect();
                if !alts.is_empty() {
                    line = if alts.len() == 1 { alts[0] } else { *self.rng.choice(&alts) };
                } else if layer == slayer {
                    layer = if slayer < 2 { slayer + 1 } else { slayer - 1 };
                }
            }
        }
        // 顶层时间门：抬手需要时间，同手前置间隔不足 TOP_GAP 的一律压到中层。
        // 旧「流不上顶层」是其特例（STREAM_GAP < TOP_GAP）；曾有 high 乐句豁免，
        // 后经视觉复核确认「顶层持续交替流」疲劳且超纲，豁免废除（2026-07-15）
        if layer == 2 {
            if let Some((st, _, _)) = self.last_emit[hand] {
                if t - st < self.p.top_gap {
                    layer = 1;
                }
            }
        }
        if layer == 1 && (line == 1 || line == 2) {
            layer = 0; // 视线守卫：中层中央列一律落底
        }
        if clash && line == oline && layer == olayer {
            layer = if olayer > 0 { olayer - 1 } else { olayer + 1 }; // 同格兜底：按层劈开
        }
        (line, layer)
    }
}

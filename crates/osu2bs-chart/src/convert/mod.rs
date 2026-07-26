//! 转换器本体。按流水线阶段拆分：
//!   place.rs      乐句风格 / burst 检测 / 手分配与定位
//!   fixes.rs      甩臂 + 遮挡两个后处理兜底
//!   directions.rs 双押配对 / 方向分配 / 流向评分
//!   lights.rs     arc 生成 / 灯光

mod directions;
mod fixes;
mod lights;
mod place;

use crate::osu::{Ev, TP};
use crate::params::Params;
use crate::rng::Rng;
use crate::round3;
use serde_json::Value;

pub const UP: u8 = 0;
pub const DOWN: u8 = 1;
pub const LEFT: u8 = 2;
pub const RIGHT: u8 = 3;
pub const UL: u8 = 4;
pub const UR: u8 = 5;
pub const DL: u8 = 6;
pub const DR: u8 = 7;
pub const ANY: u8 = 8;
pub const RED: usize = 0;
pub const BLUE: usize = 1;

pub(crate) const SQ2: f64 = std::f64::consts::FRAC_1_SQRT_2;
pub(crate) const LDIF: [f64; 8] = [0.0, 0.0, -1.0, 1.0, -SQ2, SQ2, -SQ2, SQ2];
pub(crate) const YDIF: [f64; 8] = [1.0, -1.0, 0.0, 0.0, SQ2, SQ2, -SQ2, -SQ2];
pub(crate) const BEST: [u8; 12] = [6, 1, 1, 7, 2, 8, 8, 3, 4, 0, 0, 5];

#[derive(Clone, Debug)]
pub struct Note {
    pub b: f64,
    pub x: i32,
    pub y: i32,
    pub c: usize,
    pub d: u8,
    pub(crate) stream: bool,
    pub(crate) dbl: bool,
    pub(crate) dot: bool,
    pub(crate) pd: Option<u8>,
    pub(crate) phrase: usize,     // 所属乐句（跨乐句方向链重置用）
    pub(crate) gdir: Option<u8>,  // 语义层手势刀向建议（旋转乐句切线）
}

pub struct Converter<'a> {
    pub(crate) p: Params,
    pub(crate) tps: &'a [TP],
    pub(crate) events: &'a [Ev],
    pub(crate) breaks: &'a [(i64, i64)],
    pub bpm: f64,
    pub(crate) seed: u64,
    pub(crate) rng: Rng,
    pub notes: Vec<Note>,
    pub(crate) arcs: Vec<(usize, usize)>,
    pub arc_objs: Vec<Value>,
    pub lights: Vec<Value>,
    pub dropped: usize,
    pub style_usage: Vec<(String, usize)>,
    pub(crate) last_emit: [Option<(f64, i32, i32)>; 2],
    pub(crate) style_of: Vec<usize>,
    pub(crate) phrase_of: Vec<usize>,   // 每个事件属于第几个乐句
    pub(crate) phrase_seeds: Vec<u64>,  // 乐句种子 = 文件种子 ⊕ 内容哈希（内容寻址随机）
    pub(crate) phrase_motif: Vec<bool>, // 该乐句的全哈希在全曲出现 ≥2 次（=谱师的刻意重复）
    pub(crate) cur_phrase: usize,       // place_notes 当前乐句（emit 打标用）
    pub reach_moved: usize,
    pub zigzag_moved: usize,
    pub occlusion_moved: usize,
}

impl<'a> Converter<'a> {
    pub fn new(tps: &'a [TP], events: &'a [Ev], breaks: &'a [(i64, i64)], seed: u64, bpm_override: Option<f64>, params: &Params) -> Self {
        let times: Vec<i64> = events.iter().map(|e| e.ms).collect();
        let bpm = bpm_override.unwrap_or_else(|| round3(crate::osu::dominant_bpm(tps, &times)));
        Converter {
            p: params.clone(),
            tps, events, breaks, bpm,
            seed,
            rng: Rng::new(seed),
            notes: Vec::new(), arcs: Vec::new(), arc_objs: Vec::new(), lights: Vec::new(),
            dropped: 0, style_usage: Vec::new(),
            last_emit: [None, None],
            style_of: Vec::new(),
            phrase_of: Vec::new(), phrase_seeds: Vec::new(), phrase_motif: Vec::new(), cur_phrase: 0,
            reach_moved: 0, zigzag_moved: 0, occlusion_moved: 0,
        }
    }

    pub(crate) fn ms2beat(&self, ms: f64) -> f64 {
        round3(ms / 60000.0 * self.bpm)
    }

    /// 越高越不舒适：贴脸格与头顶位置
    pub(crate) fn comfort_penalty(&self, x: i32, y: i32, stream: bool) -> f64 {
        let mut p = 0.0;
        if y == 2 {
            p += 1.5 + if x == 1 || x == 2 { 0.5 } else { 0.0 }; // 头顶
        }
        if y == 1 && (x == 1 || x == 2) {
            p += 4.0; // 正糊脸上
        }
        if stream && y == 2 {
            p += 2.0; // 高速顶层最糟
        }
        p
    }

    pub fn convert(&mut self) {
        // 阶段A 语义还原（纯分析，无 RNG）→ 编排（风格/种子）→ 落地 → 后处理
        let sem = crate::semantics::analyze(self.events, &self.p);
        self.assign_styles(&sem);
        self.place_notes(&sem);
        // 甩臂/遮挡/Z字三个修正会互相破坏对方的成果；迭代到不动点
        // （全部报零移动）为止，而不是指望跑一遍就够
        self.occlusion_moved = self.fix_occlusion();
        for _ in 0..4 {
            let z = self.fix_zigzag();
            let r = self.fix_reach();
            let o = self.fix_occlusion();
            self.zigzag_moved += z;
            self.reach_moved += r;
            self.occlusion_moved += o;
            if z == 0 && r == 0 && o == 0 {
                break;
            }
        }
        self.set_directions();
        self.build_arcs();
        self.make_lights();
    }

    pub(crate) fn emit(&mut self, t: f64, hand: usize, line: i32, layer: i32, dbl: bool, stream: bool) -> usize {
        let nt = Note {
            b: self.ms2beat(t * 1000.0),
            x: line, y: layer, c: hand, d: ANY,
            stream, dbl, dot: false, pd: None,
            phrase: self.cur_phrase,
            gdir: None,
        };
        self.notes.push(nt);
        self.last_emit[hand] = Some((t, line, layer));
        self.notes.len() - 1
    }
}

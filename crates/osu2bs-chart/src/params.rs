//! 转换器可调参数（默认值即当前调优值）

use osu2bs_chart_derive::ParamsDescription;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, ParamsDescription)]
pub struct Params {
    /// 间隔 ≤ 此值的 note 串成左右交替流（秒）
    pub stream_gap: f64,
    /// 单手物理下限，仅防振刀（秒）
    pub min_hand_gap: f64,
    /// 相邻两次双押的最小间隔（秒）
    pub double_min_spacing: f64,
    /// 不短于此的滑条转为单手长押 arc（秒）
    pub arc_min_dur: f64,
    /// 更短的滑条按单击处理，不出尾 note（秒）
    pub tail_min_dur: f64,
    /// 快速且空间紧凑 → 滚奏簇（秒）
    pub burst_gap: f64,
    /// 比这更快的连打无条件转点键流，不限形状（秒）
    pub burst_hard: f64,
    /// 连打成簇的最少击数（个）
    pub burst_min: usize,
    /// 0.09~0.12s 档连打需空间紧凑，原地叠放型（像素）
    pub burst_radius: f64,
    /// 同手每多移动 1 格所需的时间预算（秒）
    pub reach_step: f64,
    /// 列抖动概率，非流 note
    pub jitter_p: f64,
    /// 此窗口内禁止异色 note 共用一列（秒）
    pub lane_share: f64,
    /// 后处理：窗口内同格 = 遮挡，微调后来者（秒）
    pub occlude_t: f64,
    /// 点键墙格的阴影时长，期间禁落有方向 note（秒）
    pub burst_shadow: f64,
    /// 同手前置间隔不足此值的 note 不上顶层，抬手需要时间（秒）
    pub top_gap: f64,
    /// 旋转手势要求乐句事件中位间隔不超此值，慢速下切线跟随感知不到（秒）
    pub rot_max_gap: f64,
    /// Note Jump Speed（方块/秒）
    pub njs: f64,
}

impl Default for Params {
    fn default() -> Self {
        Params {
            stream_gap: 0.26,
            min_hand_gap: 0.14,
            double_min_spacing: 0.35,
            arc_min_dur: 0.30,
            tail_min_dur: 0.20,
            burst_gap: 0.12,
            burst_hard: 0.09,
            burst_min: 4,
            burst_radius: 60.0,
            reach_step: 0.20,
            jitter_p: 0.15,
            lane_share: 0.30,
            occlude_t: 0.45,
            burst_shadow: 1.00,
            top_gap: 0.50,
            rot_max_gap: 0.40,
            njs: 18.0,
        }
    }
}
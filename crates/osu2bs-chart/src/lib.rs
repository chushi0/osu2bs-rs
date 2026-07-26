//! osu → Beat Saber 转换核心。
//!
//! 模块地图：
//!   params.rs   可调参数（--set）
//!   rng.rs      内嵌 xoshiro256**
//!   osu.rs      .osu 解析、事件展平、主导 BPM
//!   styles.rs   乐句排列风格表
//!   convert/    转换器本体，按流水线阶段拆分
//!
//! 确定性：种子 = .osu 文件 MD5 的前 8 字节（大端），同输入永远同输出。

mod convert;
mod error;
mod osu;
mod params;
mod rng;
mod semantics;
mod styles;

pub use convert::{ANY, BLUE, Converter, DL, DOWN, DR, LEFT, Note, RED, RIGHT, UL, UP, UR};
pub use error::Error;
pub use osu::{Ev, Meta, OsuFile, SliderMode, TP, dominant_bpm, extract_events, parse_osu};
pub use params::Params;
pub use rng::Rng;
pub use styles::STYLE_NAMES;

use serde_json::{Value, json};

pub(crate) fn round3(v: f64) -> f64 {
    (v * 1000.0).round_ties_even() / 1000.0
}

pub struct Conversion {
    pub level: Value,
    pub meta: Meta,
    pub bpm: f64,
    pub seed: u64,
    pub note_count: usize,
    pub dropped: usize,
    pub reach_moved: usize,
    pub occlusion_moved: usize,
    pub arc_count: usize,
    pub style_usage: Vec<(String, usize)>,
    /// 乐句表：(起始秒, 结束秒, 风格名)，供调试/视觉复核定位段落
    pub phrases: Vec<(f64, f64, String)>,
}

/// 转换单个 .osu 为 v3.3.0 谱面
pub fn convert_map(
    bytes: &[u8],
    bpm_override: Option<f64>,
    slider_mode: SliderMode,
    params: &Params,
) -> Result<Conversion, Error> {
    let mut osu = parse_osu(&bytes)?;
    let events = extract_events(&mut osu, slider_mode, params);
    if events.is_empty() {
        return Err(Error::EmptyMap);
    }
    use md5::{Digest, Md5};
    let digest = Md5::digest(&bytes);
    let seed = u64::from_be_bytes(digest[..8].try_into().unwrap());
    let mut cv = Converter::new(&osu.tps, &events, &osu.breaks, seed, bpm_override, params);
    cv.convert();
    let mut phrases: Vec<(f64, f64, String)> = Vec::new();
    for (i, &s) in cv.style_of.iter().enumerate() {
        let t = events[i].ms as f64 / 1000.0;
        match phrases.last_mut() {
            Some(last) if last.2 == STYLE_NAMES[s] => last.1 = t,
            _ => phrases.push((t, t, STYLE_NAMES[s].to_string())),
        }
    }
    let notes_json: Vec<Value> = cv
        .notes
        .iter()
        .map(|n| json!({"b": n.b, "x": n.x, "y": n.y, "a": 0, "c": n.c, "d": n.d}))
        .collect();
    let level = json!({
        "version": "3.3.0", "bpmEvents": [], "rotationEvents": [],
        "colorNotes": notes_json, "bombNotes": [], "obstacles": [],
        "sliders": cv.arc_objs, "burstSliders": [], "waypoints": [],
        "basicBeatmapEvents": cv.lights, "colorBoostBeatmapEvents": [],
        "lightColorEventBoxGroups": [], "lightRotationEventBoxGroups": [],
        "lightTranslationEventBoxGroups": [], "vfxEventBoxGroups": [],
        "_fxEventsCollection": {"_il": [], "_fl": []},
        "basicEventTypesWithKeywords": {"d": []},
        "useNormalEventsAsCompatibleEvents": true
    });
    Ok(Conversion {
        level,
        meta: osu.meta,
        bpm: cv.bpm,
        seed,
        note_count: cv.notes.len(),
        dropped: cv.dropped,
        reach_moved: cv.reach_moved,
        occlusion_moved: cv.occlusion_moved,
        arc_count: cv.arc_objs.len(),
        style_usage: cv.style_usage.clone(),
        phrases,
    })
}

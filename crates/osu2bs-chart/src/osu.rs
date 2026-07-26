//! .osu 解析与事件展平。
//!
//! 解析交给 rosu-map（osu!lazer 官方解码器的社区逐行移植，含 lazer 的测试用例），
//! 本文件只做适配层：lazer 对象模型 → 转换器的扁平事件流（Ev）。

use crate::params::Params;
use rosu_map::section::hit_objects::hit_samples::{
    HitSampleDefaultName, HitSampleInfo, HitSampleInfoName,
};
use rosu_map::section::hit_objects::{CurveBuffers, HitObjectKind};
use rosu_map::Beatmap;

/// 控制点的逐行时间线视图（灯光与主导 BPM 用）。
/// rosu-map 把 .osu 的每行 timing point 拆成了 timing/effect/sample 三类控制点，
/// 这里再合并回「每个变化时刻一行、字段带完整状态」的行视图，与旧解析器语义对齐。
#[derive(Clone, Debug)]
pub struct TP {
    pub offset: f64,
    pub ms_per_beat: f64,
    pub volume: f64,
    pub kiai: bool,
    pub uninherited: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Meta {
    pub title: String,
    pub artist: String,
    pub version: String,
    pub source: String,
    pub audio: Option<String>,
    pub image: Option<String>,
    pub mode: i64,
    pub preview: f64,
    pub slider_mult: f64,
    pub set_id: i32,
}

pub struct OsuFile {
    pub meta: Meta,
    pub tps: Vec<TP>,
    pub breaks: Vec<(i64, i64)>,
    pub nobj: usize,
    pub(crate) map: Beatmap,
}

pub fn parse_osu(bytes: &[u8]) -> Result<OsuFile, crate::Error> {
    let map: Beatmap =
        rosu_map::from_bytes(bytes).map_err(|e| crate::Error::Parse(e.to_string()))?;
    let low = map.background_file.to_lowercase();
    let meta = Meta {
        title: map.title.clone(),
        artist: map.artist.clone(),
        version: map.version.clone(),
        source: map.source.clone(),
        audio: (!map.audio_file.is_empty()).then(|| map.audio_file.clone()),
        image: (low.ends_with(".jpg") || low.ends_with(".jpeg") || low.ends_with(".png"))
            .then(|| map.background_file.clone()),
        mode: map.mode as i64,
        preview: map.preview_time as f64,
        slider_mult: map.slider_multiplier,
        set_id: map.beatmap_set_id,
    };
    let tps = merge_control_points(&map);
    let breaks = map
        .breaks
        .iter()
        .map(|b| (b.start_time as i64, b.end_time as i64))
        .collect();
    Ok(OsuFile {
        meta,
        tps,
        breaks,
        nobj: map.hit_objects.len(),
        map,
    })
}

/// 三类控制点按时间并回一条行时间线；未在该时刻显式改变的字段沿用当前值
/// （*_point_at 取的是「该时刻生效的点」，天然就是 carry-forward 语义）
fn merge_control_points(map: &Beatmap) -> Vec<TP> {
    let cp = &map.control_points;
    let mut times: Vec<f64> = cp
        .timing_points
        .iter()
        .map(|p| p.time)
        .chain(cp.effect_points.iter().map(|p| p.time))
        .chain(cp.sample_points.iter().map(|p| p.time))
        .collect();
    times.sort_by(|a, b| a.partial_cmp(b).unwrap());
    times.dedup();
    times
        .into_iter()
        .map(|t| TP {
            offset: t,
            ms_per_beat: cp.timing_point_at(t).map(|p| p.beat_len).unwrap_or(500.0),
            volume: cp
                .sample_point_at(t)
                .map(|p| p.sample_volume)
                .unwrap_or(map.default_sample_volume) as f64,
            kiai: cp.effect_point_at(t).map(|p| p.kiai).unwrap_or(false),
            uninherited: cp.timing_points.iter().any(|p| p.time == t),
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SliderMode {
    Full, // 头 + 每折返 + 尾
    Ends, // 头 + 尾
    Head, // 只有头
}

impl SliderMode {
    pub fn from_str(s: &str) -> SliderMode {
        match s {
            "full" => SliderMode::Full,
            "head" => SliderMode::Head,
            _ => SliderMode::Ends,
        }
    }
}

/// 展平后的击打事件
#[derive(Clone, Debug)]
pub struct Ev {
    pub ms: i64,
    pub x: f64,
    pub y: f64,
    pub accent: bool,
    pub sid: i64,
    pub edge: i64,
    pub nc: bool,
}

fn has_finish(samples: &[HitSampleInfo]) -> bool {
    samples.iter().any(|s| {
        matches!(
            s.name,
            HitSampleInfoName::Default(HitSampleDefaultName::Finish)
        )
    })
}

pub fn extract_events(osu: &mut OsuFile, slider_mode: SliderMode, p: &Params) -> Vec<Ev> {
    let mut ev: Vec<Ev> = Vec::new();
    let mut sid = 0i64;
    let mut bufs = CurveBuffers::default(); // 滑条曲线计算的共享缓冲
    for h in &mut osu.map.hit_objects {
        let t = h.start_time.round_ties_even() as i64;
        let accent_obj = has_finish(&h.samples);
        match &mut h.kind {
            HitObjectKind::Circle(c) => {
                ev.push(Ev {
                    ms: t,
                    x: c.pos.x as f64,
                    y: c.pos.y as f64,
                    accent: accent_obj,
                    sid: -1,
                    edge: 0,
                    nc: c.new_combo,
                });
            }
            HitObjectKind::Spinner(s) => {
                ev.push(Ev {
                    ms: t,
                    x: s.pos.x as f64,
                    y: s.pos.y as f64,
                    accent: true,
                    sid: -1,
                    edge: 0,
                    nc: s.new_combo,
                });
            }
            HitObjectKind::Hold(_) => {} // mania 专用，std 图不会出现
            HitObjectKind::Slider(s) => {
                // 滑条按时长分四档（对应存档「短滑条/滚奏/长押」规则）：
                //   <TAIL_MIN_DUR 且 span≥3 → buzz 滑条，展平成原地连打
                //   <TAIL_MIN_DUR           → 迷你滑条，只出一击（重音取各边缘的并集）
                //   Head 模式（--lite）     → 只转滑条头
                //   其余                    → Ends=头+尾 / Full=头+每次折返+尾；
                //                             同一滑条的事件共享 sid，edge 是第几个边缘
                let spans = s.span_count() as i64;
                let dur = s.duration_with_bufs(&mut bufs) / spans as f64; // 每 span 毫秒
                let head = s.pos;
                let tail = s.pos + s.path.curve_with_bufs(&mut bufs).position_at(1.0);
                let nc = s.new_combo;
                // 第 i 个边缘的重音：优先该边缘自己的 hitsound，缺省回退整条滑条的
                let edge_acc = |s: &rosu_map::section::hit_objects::HitObjectSlider, i: usize| {
                    s.node_samples
                        .get(i)
                        .map(|ns| has_finish(ns))
                        .unwrap_or(accent_obj)
                };
                if dur / 1000.0 < p.tail_min_dur && spans >= 3 {
                    // buzz 滑条 = 原地滚奏
                    for i in 0..=spans {
                        ev.push(Ev {
                            ms: (h.start_time + dur * i as f64).round_ties_even() as i64,
                            x: head.x as f64,
                            y: head.y as f64,
                            accent: false,
                            sid: -1,
                            edge: 0,
                            nc: nc && i == 0,
                        });
                    }
                } else if dur / 1000.0 < p.tail_min_dur {
                    // 迷你滑条 → 单击
                    let acc = accent_obj || (0..=spans as usize).any(|i| edge_acc(s, i));
                    ev.push(Ev {
                        ms: t,
                        x: head.x as f64,
                        y: head.y as f64,
                        accent: acc,
                        sid: -1,
                        edge: 0,
                        nc,
                    });
                } else if slider_mode == SliderMode::Head {
                    ev.push(Ev {
                        ms: t,
                        x: head.x as f64,
                        y: head.y as f64,
                        accent: accent_obj,
                        sid: -1,
                        edge: 0,
                        nc,
                    });
                } else {
                    let edges: Vec<i64> = if slider_mode == SliderMode::Full {
                        (0..=spans).collect()
                    } else {
                        vec![0, spans]
                    };
                    for (k, &i) in edges.iter().enumerate() {
                        let pos = if i % 2 == 0 { head } else { tail };
                        ev.push(Ev {
                            ms: (h.start_time + dur * i as f64).round_ties_even() as i64,
                            x: pos.x as f64,
                            y: pos.y as f64,
                            accent: edge_acc(s, i as usize),
                            sid,
                            edge: k as i64,
                            nc: nc && i == 0,
                        });
                    }
                    sid += 1;
                }
            }
        }
    }
    ev.sort_by_key(|e| e.ms);
    // 合并相距 <30ms 的事件（保留重音/new-combo 标记）
    let mut out: Vec<Ev> = Vec::new();
    for e in ev {
        if let Some(last) = out.last_mut() {
            if e.ms - last.ms < 30 {
                last.accent = last.accent || e.accent;
                last.nc = last.nc || e.nc;
                continue;
            }
        }
        out.push(e);
    }
    out
}

/// 物件数最多的 uninherited timing 段的 BPM
/// （不是 TimingPoints[0]——多 BPM 图取首个会让整曲网格错位）
pub fn dominant_bpm(tps: &[TP], times: &[i64]) -> f64 {
    let un: Vec<&TP> = tps.iter().filter(|t| t.uninherited).collect();
    if un.is_empty() {
        return 120.0;
    }
    let bounds: Vec<f64> = un.iter().map(|t| t.offset).collect();
    // 按 bpm 值计数，平局先出现者胜
    let mut keys: Vec<f64> = Vec::new();
    let mut counts: Vec<usize> = Vec::new();
    for &ms in times {
        let i = bounds
            .partition_point(|&b| b <= ms as f64)
            .saturating_sub(1);
        let bpm = 60000.0 / un[i].ms_per_beat;
        match keys.iter().position(|&k| k == bpm) {
            Some(j) => counts[j] += 1,
            None => {
                keys.push(bpm);
                counts.push(1);
            }
        }
    }
    let best = counts
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(&a.0)))
        .map(|(i, _)| i)
        .unwrap_or(0);
    keys[best]
}

//! 滑条链生成 v3 arc + 由 timing point / break / kiai 生成基础灯光

use super::*;
use serde_json::json;

impl<'a> Converter<'a> {
    // ----- arc -----
    pub(crate) fn build_arcs(&mut self) {
        self.arc_objs = self
            .arcs
            .iter()
            .map(|&(h, t)| {
                let (hn, tn) = (&self.notes[h], &self.notes[t]);
                json!({"b": hn.b, "c": hn.c, "x": hn.x, "y": hn.y, "d": hn.d, "mu": 1.0,
                       "tb": tn.b, "tx": tn.x, "ty": tn.y, "tc": tn.d, "tmu": 1.0, "m": 0})
            })
            .collect();
    }

    // ----- 灯光 -----
    pub(crate) fn make_lights(&mut self) {
        let mut e_list: Vec<Value> = Vec::new();
        const OFF: i64 = 0;
        const BLUE_ON: i64 = 1;
        const RED_ON: i64 = 5;
        let last_obj = self.events.last().map(|e| e.ms).unwrap_or(0) as f64;
        let push = |b: f64, et: i64, i: i64, e_list: &mut Vec<Value>| {
            e_list.push(json!({"b": b, "et": et, "i": i, "f": 1.0}));
        };
        for &(b0, b1) in self.breaks {
            let t0 = self.ms2beat(b0 as f64);
            let t1 = self.ms2beat(b1 as f64);
            let color = if (b0.div_euclid(100)).rem_euclid(2) == 0 { BLUE_ON } else { RED_ON };
            for typ in [1, 4, 3, 2] {
                push(t0, typ, OFF, &mut e_list);
            }
            push(t0, 8, 1, &mut e_list);
            push(t1, 8, 0, &mut e_list);
            push(t1, 1, color + 1, &mut e_list);
            push(t1, 4, color + 1, &mut e_list);
        }
        if !self.tps.is_empty() {
            let mut last_vol = self.tps[0].volume;
            let mut last_tp = -1e9f64;
            for tp in self.tps {
                let k = (tp.offset.trunc() as i64).div_euclid(100).rem_euclid(2);
                let color = if k == 0 { BLUE_ON } else { RED_ON };
                let t = self.ms2beat(tp.offset);
                push(t, 4, color, &mut e_list);
                if tp.offset > last_obj + 1000.0 {
                    continue;
                }
                if tp.kiai {
                    let inv = if color >= 4 { color - 4 } else { color + 4 };
                    for (typ, val) in [(1, inv + 2), (0, color + 2), (3, color), (2, inv), (12, 5), (13, 5)] {
                        push(t, typ, val, &mut e_list);
                    }
                } else if tp.offset - last_tp < 500.0 {
                    last_vol = tp.volume;
                    continue;
                } else if tp.volume > last_vol {
                    push(t, 0, color, &mut e_list);
                } else {
                    push(t, 3, OFF, &mut e_list);
                    push(t, 2, OFF, &mut e_list);
                }
                last_vol = tp.volume;
                last_tp = tp.offset;
            }
        }
        e_list.sort_by(|a, b| {
            a["b"].as_f64().unwrap_or(0.0).partial_cmp(&b["b"].as_f64().unwrap_or(0.0)).unwrap()
        });
        self.lights = e_list;
    }
}

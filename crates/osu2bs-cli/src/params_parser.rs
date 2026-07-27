use anyhow::{bail, Context};
use osu2bs_chart::Params;
use serde_json::Value;

/// 解析 `--set K=V` 参数列表，合并到 `Params` 默认值上。
///
/// 流程：
/// 1. `Params::default()` → `serde_json::Value::Object`
/// 2. 逐一覆盖 map 中的字段（根据默认值的类型推断输入类型）
/// 3. 反序列化回 `Params`
pub fn parse(kvs: &[String]) -> anyhow::Result<Params> {
    let default_val = serde_json::to_value(Params::default())?;
    let Value::Object(mut map) = default_val else {
        bail!("Params::default() 不是 JSON 对象");
    };

    for kv in kvs {
        let eq = kv.find('=').context("--set 格式应为 K=V")?;
        let k = &kv[..eq];
        let v_raw = &kv[eq + 1..];

        let entry = map
            .get(k)
            .with_context(|| format!("--set 配置的值不存在: {k}"))?;

        let v = match entry {
            Value::Number(_) => {
                // 浮点数或整数
                if v_raw.contains('.') {
                    let f: f64 = v_raw
                        .parse()
                        .context("--set 的值无法解析为浮点数")?;
                    Value::Number(
                        serde_json::Number::from_f64(f)
                            .context("--set 的值无法表示为 JSON 数字")?,
                    )
                } else {
                    Value::Number(
                        v_raw
                            .parse::<i64>()
                            .context("--set 的值无法解析为整数")?
                            .into(),
                    )
                }
            }
            Value::String(_) => Value::String(v_raw.to_string()),
            Value::Bool(_) => Value::Bool(
                v_raw
                    .parse::<bool>()
                    .context("--set 的值无法解析为布尔值")?,
            ),
            other => bail!(
                "不支持覆盖 {k}（类型 {other:?}），仅支持数字/字符串/布尔"
            ),
        };
        map.insert(k.to_string(), v);
    }

    Ok(serde_json::from_value(Value::Object(map))
        .context("--set 参数反序列化失败")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_set_gives_default() {
        let p = parse(&[]).unwrap();
        let def = Params::default();
        // spot-check a few fields
        assert!((p.stream_gap - def.stream_gap).abs() < 1e-12);
        assert!((p.njs - def.njs).abs() < 1e-12);
        assert_eq!(p.burst_min, def.burst_min);
    }

    #[test]
    fn override_single_f64() {
        let p = parse(&["stream_gap=0.5".into()]).unwrap();
        assert!((p.stream_gap - 0.5).abs() < 1e-12);
        // other fields unchanged
        assert!((p.min_hand_gap - Params::default().min_hand_gap).abs() < 1e-12);
    }

    #[test]
    fn override_burst_min_as_integer() {
        let p = parse(&["burst_min=10".into()]).unwrap();
        assert_eq!(p.burst_min, 10);
    }

    #[test]
    fn override_double_set_keeps_other_defaults() {
        let p = parse(&["njs=20".into(), "stream_gap=0.3".into()]).unwrap();
        assert!((p.njs - 20.0).abs() < 1e-12);
        assert!((p.stream_gap - 0.3).abs() < 1e-12);
        assert!((p.min_hand_gap - Params::default().min_hand_gap).abs() < 1e-12);
    }

    #[test]
    fn reject_unknown_key() {
        let result = parse(&["foo=1".into()]);
        assert!(result.is_err());
    }

    #[test]
    fn reject_missing_equals() {
        let result = parse(&["njs".into()]);
        assert!(result.is_err());
    }

    #[test]
    fn reject_unparseable_number() {
        let result = parse(&["stream_gap=abc".into()]);
        assert!(result.is_err());
    }

    #[test]
    fn integer_without_dot_parsed_as_i64() {
        // burst_min is usize, value 6 fits
        let p = parse(&["burst_min=6".into()]).unwrap();
        assert_eq!(p.burst_min, 6);
    }

    #[test]
    fn float_with_dot_parsed_as_f64() {
        let p = parse(&["jitter_p=0.5".into()]).unwrap();
        assert!((p.jitter_p - 0.5).abs() < 1e-12);
    }

    #[test]
    fn override_all_fields_roundtrip() {
        let overrides = [
            "stream_gap=0.20",
            "min_hand_gap=0.10",
            "double_min_spacing=0.30",
            "arc_min_dur=0.25",
            "tail_min_dur=0.15",
            "burst_gap=0.10",
            "burst_hard=0.08",
            "burst_min=5",
            "burst_radius=50.0",
            "reach_step=0.18",
            "jitter_p=0.10",
            "lane_share=0.25",
            "occlude_t=0.40",
            "burst_shadow=0.80",
            "top_gap=0.45",
            "rot_max_gap=0.35",
            "njs=16.0",
        ]
        .map(String::from);

        let p = parse(&overrides).unwrap();

        assert!((p.stream_gap - 0.20).abs() < 1e-12);
        assert!((p.min_hand_gap - 0.10).abs() < 1e-12);
        assert!((p.double_min_spacing - 0.30).abs() < 1e-12);
        assert!((p.arc_min_dur - 0.25).abs() < 1e-12);
        assert!((p.tail_min_dur - 0.15).abs() < 1e-12);
        assert!((p.burst_gap - 0.10).abs() < 1e-12);
        assert!((p.burst_hard - 0.08).abs() < 1e-12);
        assert_eq!(p.burst_min, 5);
        assert!((p.burst_radius - 50.0).abs() < 1e-12);
        assert!((p.reach_step - 0.18).abs() < 1e-12);
        assert!((p.jitter_p - 0.10).abs() < 1e-12);
        assert!((p.lane_share - 0.25).abs() < 1e-12);
        assert!((p.occlude_t - 0.40).abs() < 1e-12);
        assert!((p.burst_shadow - 0.80).abs() < 1e-12);
        assert!((p.top_gap - 0.45).abs() < 1e-12);
        assert!((p.rot_max_gap - 0.35).abs() < 1e-12);
        assert!((p.njs - 16.0).abs() < 1e-12);
    }
}
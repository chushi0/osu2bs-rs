//! 难度挑选：物件最多的 std 模式 .osu，至多 5 个，密度升序

use osu2bs_chart::parse_osu;
use std::fs;
use std::path::{Path, PathBuf};
use thiserror::Error;

pub struct Cand {
    pub nobj: usize,
    pub ver: String,
    pub path: PathBuf,
}

#[derive(Debug, Error)]
pub enum PickOsuError {
    #[error("io error: {0}")]
    IoError(
        #[from]
        #[source]
        std::io::Error,
    ),
    #[error("this beatmap set is not contains std beatmap (mania/taiko/catch are not supported)")]
    NoStdBeatmap,
}

pub fn pick_osu(folder: &Path) -> Result<Vec<Cand>, PickOsuError> {
    let mut cands: Vec<Cand> = Vec::new();
    for entry in fs::read_dir(folder)? {
        let path = entry?.path();
        if path.extension().and_then(|e| e.to_str()) != Some("osu") {
            continue;
        }
        let Ok(bytes) = fs::read(&path) else { continue };
        let Ok(osu) = parse_osu(&bytes) else { continue }; // 解析失败的文件跳过
        if osu.meta.mode != 0 {
            continue; // std 模式才可转
        }
        cands.push(Cand {
            nobj: osu.nobj,
            ver: osu.meta.version,
            path,
        });
    }
    if cands.is_empty() {
        return Err(PickOsuError::NoStdBeatmap);
    }
    cands.sort_by(|a, b| b.nobj.cmp(&a.nobj).then(b.ver.cmp(&a.ver)));
    cands.truncate(5);
    cands.reverse(); // 至多 5 个最难的，按密度升序
    Ok(cands)
}

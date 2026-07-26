use std::{fs, path::Path};

use osu2bs_chart::{Params, SliderMode, convert_map};
use serde_json::json;
use thiserror::Error;

use crate::{
    media::{CropCoverError, EncodeAudioError},
    pick::PickOsuError,
};

mod media;
mod pick;

#[derive(Debug, Error)]
pub enum Error {
    #[error("failed to create output dir: {0}")]
    CreateOutputDir(#[source] std::io::Error),

    #[error("pick osu: {0}")]
    PickOsu(
        #[from]
        #[source]
        PickOsuError,
    ),

    #[error("failed to read beatmap: {0}")]
    ReadBeatmap(#[source] std::io::Error),

    #[error("failed to save beatmap: {0}")]
    SaveBeatmap(#[source] std::io::Error),

    #[error("convert: {0}")]
    Convert(
        #[from]
        #[source]
        osu2bs_chart::Error,
    ),

    #[error("audio file not found")]
    NoAudio,

    #[error("encode audio: {0}")]
    EncodeAudio(
        #[from]
        #[source]
        EncodeAudioError,
    ),

    #[error("crop cover: {0}")]
    CropCover(
        #[from]
        #[source]
        CropCoverError,
    ),
}

// src: 解压后的osz路径
// dst: 输出路径
// params: 内部转换器参数
// ffmpeg: ffmpeg可执行文件路径
pub fn convert_osu(src: &Path, dst: &Path, params: Params, ffmpeg_path: &str) -> Result<(), Error> {
    // 确保输出路径存在
    fs::create_dir_all(dst).map_err(Error::CreateOutputDir)?;

    // 挑选谱面
    let picked = pick::pick_osu(src)?;

    const SLOTS: [&str; 5] = ["Easy", "Normal", "Hard", "Expert", "ExpertPlus"];
    const RANK: [i64; 5] = [1, 3, 5, 7, 9];
    const NJS: [f64; 5] = [10.0, 11.0, 13.0, 15.0, 18.0];

    // 所有难度必须共用 Info 的 BPM：取最难难度的
    let ref_conv = convert_map(
        &fs::read(&picked[picked.len() - 1].path).map_err(Error::ReadBeatmap)?,
        None,
        SliderMode::Full,
        &params,
    )?;
    let ref_bpm = ref_conv.bpm;
    let mut diff_entries: Vec<serde_json::Value> = Vec::new();
    let mut meta = ref_conv.meta.clone();
    for (k, cand) in picked.iter().enumerate() {
        let si = k + 5 - picked.len();
        let slot = SLOTS[si];
        let beatmap_content = fs::read(&cand.path).map_err(Error::ReadBeatmap)?;
        let conv = convert_map(&beatmap_content, Some(ref_bpm), SliderMode::Full, &params)?;
        meta = conv.meta.clone();
        let fname = format!("{slot}Standard.dat");
        fs::write(
            dst.join(&fname),
            serde_json::to_string(&conv.level)
                .map_err(std::io::Error::other)
                .map_err(Error::SaveBeatmap)?,
        )
        .map_err(Error::SaveBeatmap)?;
        let label: String = cand.ver.chars().take(30).collect();
        diff_entries.push(json!({
            "_difficulty": slot, "_difficultyRank": RANK[si],
            "_beatmapFilename": fname, "_noteJumpMovementSpeed": NJS[si],
            "_noteJumpStartBeatOffset": 0,
            "_customData": {"_difficultyLabel": label}
        }));
    }
    let info = json!({
        "_version": "2.0.0", "_songName": meta.title, "_songSubName": meta.source,
        "_songAuthorName": meta.artist, "_levelAuthorName": "osu mappers / osu2bs",
        "_beatsPerMinute": ref_bpm, "_shuffle": 0, "_shufflePeriod": 0.5,
        "_previewStartTime": meta.preview / 1000.0, "_previewDuration": 10,
        "_songFilename": "song.egg", "_coverImageFilename": "cover.jpg",
        "_environmentName": "NiceEnvironment", "_songTimeOffset": 0,
        "_difficultyBeatmapSets": [{"_beatmapCharacteristicName": "Standard",
            "_difficultyBeatmaps": diff_entries}]
    });
    fs::write(
        dst.join("Info.dat"),
        serde_json::to_string_pretty(&info)
            .map_err(std::io::Error::other)
            .map_err(Error::SaveBeatmap)?,
    )
    .map_err(Error::SaveBeatmap)?;

    let Some(audio_name) = &meta.audio else {
        return Err(Error::NoAudio);
    };
    media::encode_audio(ffmpeg_path, &src.join(audio_name), &dst.join("song.egg"))?;
    if let Some(img) = media::find_cover(&src, meta.image.as_deref()) {
        media::crop_cover(&img, &dst.join("cover.jpg"))?;
    }
    Ok(())
}

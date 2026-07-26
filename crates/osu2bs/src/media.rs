//! 媒体处理：音频走 ffmpeg 子进程（纯 Rust 没有成熟的 vorbis 编码器，
//! 封面用纯 Rust 的 image crate，居中裁方 + 缩到 512×512

use image::ImageError;
use std::path::{Path, PathBuf};
use std::process::Command;
use thiserror::Error;

#[derive(Debug, Error)]
#[error("fail to encode audio:\n{0}")]
pub struct EncodeAudioError(pub String);

/// ogg vorbis；优先 libvorbis，回退 ffmpeg 内置编码器
pub fn encode_audio(ffmpeg_path: &str, src: &Path, dst: &Path) -> Result<(), EncodeAudioError> {
    let mut last_err = String::new();
    for codec in [
        vec!["-c:a", "libvorbis", "-q:a", "6"],
        vec!["-c:a", "vorbis", "-strict", "experimental", "-b:a", "192k"],
    ] {
        let mut cmd = Command::new(ffmpeg_path);
        cmd.args(["-y", "-loglevel", "error", "-i"])
            .arg(src)
            .args(&codec)
            .args(["-ac", "2", "-f", "ogg"])
            .arg(dst);
        match cmd.output() {
            Ok(out) if out.status.success() => return Ok(()),
            Ok(out) => last_err = String::from_utf8_lossy(&out.stderr).to_string(),
            Err(e) => last_err = e.to_string(),
        }
    }
    let tail = last_err
        .chars()
        .rev()
        .take(400)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    Err(EncodeAudioError(tail))
}

#[derive(Debug, Error)]
pub enum CropCoverError {
    #[error("open: {0}")]
    Read(#[source] ImageError),

    #[error("write: {0}")]
    Write(#[source] ImageError),
}

/// 封面居中裁方并缩放到 512×512（BS 要求方形封面，否则游戏内弹警告）
pub fn crop_cover(img_path: &Path, dst: &Path) -> Result<(), CropCoverError> {
    let img = image::open(img_path).map_err(CropCoverError::Read)?;
    let (w, h) = (img.width(), img.height());
    let side = w.min(h);
    let cropped = img.crop_imm((w - side) / 2, (h - side) / 2, side, side);
    let cover = cropped.resize_exact(512, 512, image::imageops::FilterType::Lanczos3);
    cover
        .into_rgb8() // jpeg 不支持 alpha，png 封面需要先落到 RGB
        .save_with_format(dst, image::ImageFormat::Jpeg)
        .map_err(CropCoverError::Write)
}

/// 封面来源：优先谱面元数据指定的图，否则取目录里最大的图片
pub fn find_cover(mapdir: &Path, meta_image: Option<&str>) -> Option<PathBuf> {
    if let Some(img) = meta_image.map(|i| mapdir.join(i)).filter(|p| p.exists()) {
        return Some(img);
    }
    let mut best: Option<(u64, PathBuf)> = None;
    for entry in std::fs::read_dir(mapdir).ok()? {
        let p = entry.ok()?.path();
        let ext = p
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        if ["jpg", "jpeg", "png"].contains(&ext.as_str()) {
            let size = std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            if best.as_ref().map_or(true, |(s, _)| size > *s) {
                best = Some((size, p));
            }
        }
    }
    best.map(|(_, p)| p)
}

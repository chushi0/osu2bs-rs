use std::{path::PathBuf, process::Command};

use anyhow::bail;
use clap::Parser;
use osu2bs_chart::Params;

mod params_parser;

/// 将 osu! beatmap (解压后的 .osz 文件夹) 转换为 Beat Saber 谱面 (bsmap)
#[derive(Parser)]
#[command(version, about, after_help = build_after_help())]
struct Cli {
    /// 解压后的 osz 路径（包含 .osu 文件的目录）
    src: PathBuf,

    /// 输出路径（默认为 src 同级的 BS_<目录名>）
    #[arg(long = "output", short)]
    dst: Option<PathBuf>,

    /// 覆盖默认转换参数，例如 --set stream_gap=0.3 --set njs=20
    #[arg(long = "set", value_name = "K=V")]
    set: Vec<String>,

    /// ffmpeg 可执行文件路径（默认在 PATH 中查找 "ffmpeg"）
    #[arg(long)]
    ffmpeg: Option<String>,
}

fn build_after_help() -> &'static str {
    use std::sync::LazyLock;
    static HELP: LazyLock<String> = LazyLock::new(|| {
        let mut s = String::from("转换参数说明（--set K=V 可覆盖）：\n");
        for (name, desc) in Params::description() {
            use std::fmt::Write;
            let _ = writeln!(s, "  {name:20}  {desc}");
        }
        s
    });
    HELP.as_str()
}

fn probe_ffmpeg(path: &str) -> bool {
    Command::new(path)
        .arg("-version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();

    // 检测 ffmpeg
    let ffmpeg = match &cli.ffmpeg {
        Some(p) => {
            if !probe_ffmpeg(p) {
                bail!("指定的 ffmpeg 不可用，请检查路径：{p}");
            }
            p.clone()
        }
        None => {
            if probe_ffmpeg("ffmpeg") {
                "ffmpeg".to_string()
            } else {
                bail!(
                    "未找到 ffmpeg，请通过 --ffmpeg <路径> 指定 ffmpeg 可执行文件"
                );
            }
        }
    };

    // 默认输出路径
    let dst = cli.dst.unwrap_or_else(|| {
        let dirname = cli
            .src
            .file_name()
            .map(|s| format!("BS_{}", s.to_string_lossy()))
            .unwrap_or_else(|| "BS_output".to_string());
        cli.src
            .parent()
            .map(|p| p.join(&dirname))
            .unwrap_or_else(|| PathBuf::from(&dirname))
    });

    let params = params_parser::parse(&cli.set)?;

    osu2bs::convert_osu(&cli.src, &dst, params, &ffmpeg)?;

    println!(
        "✅ 转换完成：{} → {}",
        cli.src.display(),
        dst.display()
    );
    Ok(())
}
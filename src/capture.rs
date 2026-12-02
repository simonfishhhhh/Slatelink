use crate::link::{self, Link, Quality};
use anyhow::{Context, Result};
use std::path::Path;

#[derive(Debug, Clone, PartialEq)]
pub struct Mode {
    pub format: &'static str,
    pub w: u32,
    pub h: u32,
    pub fps: f64,
}
fn modes(list: &str) -> Vec<Mode> {
    let mut result = Vec::new();
    let (mut format, mut dims) = (None, None);
    for line in list.lines().map(str::trim) {
        if line.starts_with('[') {
            format = match line.split('\'').nth(1) {
                Some("MJPG" | "JPEG") => Some("mjpeg"),
                Some("YUYV") => Some("yuyv422"),
                Some("H264") => Some("h264"),
                Some("NV12") => Some("nv12"),
                _ => None,
            };
            dims = None;
        } else if line.starts_with("Size:") {
            dims = line
                .strip_prefix("Size: Discrete ")
                .and_then(|s| link::dims(s).ok())
        } else if line.starts_with("Interval: Discrete ") {
            if let (Some(format), Some((w, h)), Some(fps)) = (
                format,
                dims,
                line.split_once('(')
                    .and_then(|(_, s)| s.split_whitespace().next()?.parse::<f64>().ok()),
            ) {
                if fps.is_finite() && fps > 0. {
                    result.push(Mode { format, w, h, fps })
                }
            }
        }
    }
    result
}
fn select(
    list: &str,
    format: &str,
    size: Option<(u32, u32)>,
    fps: Option<u32>,
    link: Link,
    quality: &Quality,
) -> Result<Mode> {
    let profile = quality.profile(link, None)?;
    let speed = if let Link::Wired(n) = link {
        quality.usb_mbps.or(n)
    } else {
        None
    };
    let mut candidates: Vec<_> = modes(list)
        .into_iter()
        .filter(|m| {
            let raw_bytes = match m.format {
                "nv12" => 1.5,
                "yuyv422" => 2.,
                _ => 0.,
            };
            let raw_mbps = m.w as f64 * m.h as f64 * m.fps * 8. * raw_bytes / 1e6;
            (format == "auto" || m.format == format)
                && size.is_none_or(|s| s == (m.w, m.h))
                && fps.is_none_or(|f| (f as f64 - m.fps).abs() < 0.1)
                && speed.is_none_or(|s| raw_mbps < 0.78 * s as f64)
        })
        .collect();
    candidates.sort_by(|a, b| {
        let rank = |m: &Mode| {
            let limit = size.unwrap_or((profile.w, profile.h));
            let excess = m.w.saturating_sub(limit.0) + m.h.saturating_sub(limit.1);
            let fps_excess = (m.fps - fps.unwrap_or(profile.fps) as f64 - 0.1).max(0.);
            let prefer = match (speed.unwrap_or(480) >= 5000, m.format) {
                (true, "nv12" | "yuyv422") => 3,
                (_, "mjpeg") => 2,
                (_, "h264") => 1,
                _ => 0,
            };
            (
                std::cmp::Reverse(excess),
                std::cmp::Reverse((fps_excess * 100.) as u32),
                (m.w as f64 * m.h as f64 * m.fps) as u64,
                prefer,
            )
        };
        rank(a).cmp(&rank(b))
    });
    candidates.pop().context(
        "未找到符合分辨率、帧率和带宽条件的离散采集模式，请用 v4l2-ctl --list-formats-ext 检查",
    )
}
pub fn choose(path: &Path, format: &str, quality: &Quality) -> Result<Mode> {
    let device = path.canonicalize()?;
    let name = device.file_name().context("缺少采集卡名称")?;
    let speed = link::read_speed(
        &Path::new("/sys/class/video4linux")
            .join(name)
            .join("device"),
    )
    .map(|s| s as u32);
    let list = link::read_cmd(
        "v4l2-ctl",
        &[
            "--device",
            device.to_str().context("设备路径不是 UTF-8")?,
            "--list-formats-ext",
        ],
    )?;
    select(
        &list,
        format,
        quality.size.as_deref().map(link::dims).transpose()?,
        quality.fps,
        Link::Wired(speed),
        quality,
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    const LIST:&str="[0]: 'YUYV'\n Size: Discrete 1920x1080\n Interval: Discrete 0.017s (60.000 fps)\n[1]: 'MJPG'\n Size: Discrete 1920x1080\n Interval: Discrete 0.017s (59.940 fps)\n[2]: 'HEVC'\n Size: Discrete 3840x2160\n Interval: Discrete 0.03s (30.000 fps)";
    #[test]
    fn usb2_selects_compressed() {
        assert_eq!(
            select(
                LIST,
                "auto",
                None,
                None,
                Link::Wired(Some(480)),
                &Quality::default()
            )
            .unwrap()
            .format,
            "mjpeg"
        )
    }
    #[test]
    fn usb3_can_use_raw() {
        assert_eq!(
            select(
                LIST,
                "auto",
                None,
                None,
                Link::Wired(Some(5000)),
                &Quality::default()
            )
            .unwrap()
            .format,
            "yuyv422"
        )
    }
    #[test]
    fn explicit_mode() {
        assert!(select(
            LIST,
            "mjpeg",
            None,
            Some(30),
            Link::Wired(Some(5000)),
            &Quality::default()
        )
        .is_err());
    }
}

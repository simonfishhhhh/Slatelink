use anyhow::{anyhow, bail, ensure, Context, Result};
use clap::Args;
use serde_json::Value;
use std::{
    fs,
    net::Ipv4Addr,
    path::{Path, PathBuf},
    process::Command,
};

pub fn read_cmd(name: &str, args: &[&str]) -> Result<String> {
    let o = Command::new(name)
        .args(args)
        .output()
        .with_context(|| format!("运行 {name}，请确认已安装"))?;
    ensure!(
        o.status.success(),
        "{name}: {} {}",
        String::from_utf8_lossy(&o.stderr).trim(),
        String::from_utf8_lossy(&o.stdout).trim()
    );
    Ok(String::from_utf8(o.stdout)?.trim().to_owned())
}
pub fn net_json(args: &[&str]) -> Result<Value> {
    Ok(serde_json::from_str(&read_cmd("ip", args)?)?)
}
pub fn tail_status() -> Result<Value> {
    let status: Value = serde_json::from_str(&read_cmd("tailscale", &["status", "--json"])?)?;
    ensure!(status["BackendState"] == "Running", "Tailscale 尚未连接");
    Ok(status)
}
pub fn peer_ip(status: &Value, name: &str) -> Result<Ipv4Addr> {
    let mut matches = Vec::new();
    for peer in status["Peer"]
        .as_object()
        .context("没有 tailnet 节点")?
        .values()
    {
        let ips = peer["TailscaleIPs"].as_array().context("节点缺少 IP")?;
        if [peer["HostName"].as_str(), peer["DNSName"].as_str()]
            .into_iter()
            .flatten()
            .any(|n| {
                n.trim_end_matches('.')
                    .eq_ignore_ascii_case(name.trim_end_matches('.'))
            })
            || ips.iter().any(|ip| ip.as_str() == Some(name))
        {
            ensure!(peer["Online"] == true, "节点 {name} 离线");
            matches.push(
                ips.iter()
                    .filter_map(|i| i.as_str()?.parse::<Ipv4Addr>().ok())
                    .next()
                    .context("节点缺少 IPv4")?,
            );
        }
    }
    ensure!(
        matches.len() == 1,
        "未找到唯一的在线节点 {name}，请使用 slatelink peers 中的 IPv4"
    );
    Ok(matches[0])
}
#[derive(Args, Debug)]
pub struct Net {
    /// USB/Ethernet network interface. Host address must route over it.
    #[arg(long, conflicts_with = "tailnet", required_unless_present = "tailnet")]
    pub iface: Option<String>,
    /// Resolve an online peer in the current Tailscale account.
    #[arg(long)]
    pub tailnet: bool,
}
pub fn iface_path(name: &str) -> Result<PathBuf> {
    ensure!(
        !name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-.:".contains(&b)),
        "无效网卡名"
    );
    let p = Path::new("/sys/class/net").join(name);
    ensure!(p.exists(), "未发现网卡 {name}");
    Ok(p)
}
pub fn route(ip: Ipv4Addr, iface: &str) -> Result<()> {
    iface_path(iface)?;
    let r = net_json(&["-j", "-4", "route", "get", &ip.to_string()])?;
    ensure!(
        r[0]["dev"].as_str() == Some(iface),
        "发往 {ip} 的路由走 {}，需要 {iface}",
        r[0]["dev"]
    );
    Ok(())
}
pub fn iface_ip(iface: &str) -> Result<Ipv4Addr> {
    iface_path(iface)?;
    let data = net_json(&["-j", "-4", "addr", "show", "dev", iface])?;
    data[0]["addr_info"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|v| v["local"].as_str()?.parse().ok())
        .with_context(|| format!("{iface} 缺少 IPv4"))
}
pub fn read_speed(path: &Path) -> Option<f64> {
    fs::canonicalize(path).ok()?.ancestors().find_map(|p| {
        if !p.join("idVendor").exists() {
            return None;
        }
        fs::read_to_string(p.join("speed"))
            .ok()?
            .trim()
            .parse()
            .ok()
    })
}
pub fn udc_speed(udc: &str) -> Option<f64> {
    let speed =
        fs::read_to_string(Path::new("/sys/class/udc").join(udc).join("current_speed")).ok()?;
    match speed.trim() {
        "full-speed" => Some(12.),
        "high-speed" => Some(480.),
        "super-speed" => Some(5000.),
        // SuperSpeedPlus does not identify lane count; use the lower tier.
        "super-speed-plus" => Some(10000.),
        _ => None,
    }
}
pub fn iface_speed(iface: &str) -> Option<f64> {
    let p = iface_path(iface).ok()?;
    read_speed(&p.join("device"))
        .or_else(|| {
            let state: Value =
                serde_json::from_str(&fs::read_to_string("/run/slatelink-usb.json").ok()?).ok()?;
            if state["iface"].as_str()? != iface {
                return None;
            }
            udc_speed(state["udc"].as_str()?)
        })
        .or_else(|| {
            let root = Path::new("/sys/kernel/config/usb_gadget/slatelink");
            let owns = ["ncm.usb0", "ecm.usb0", "rndis.usb0"].iter().any(|f| {
                fs::read_to_string(root.join("functions").join(f).join("ifname"))
                    .is_ok_and(|s| s.trim() == iface)
            });
            if owns {
                udc_speed(fs::read_to_string(root.join("UDC")).ok()?.trim())
            } else {
                None
            }
        })
}
#[derive(Debug, Copy, Clone, PartialEq)]
pub enum Link {
    Wired(Option<u32>),
    Direct,
    Relay,
}
impl Net {
    pub fn resolve(&self, name: &str) -> Result<(Ipv4Addr, Link)> {
        if self.tailnet {
            let ip = peer_ip(&tail_status()?, name)?;
            route(ip, "tailscale0")?;
            let pong = read_cmd(
                "tailscale",
                &[
                    "ping",
                    "--c=1",
                    "--timeout=2s",
                    "--until-direct=false",
                    &ip.to_string(),
                ],
            )
            .unwrap_or_default();
            let direct = pong.lines().any(|l| {
                l.split_once(" via ")
                    .and_then(|(_, a)| a.split_whitespace().next())
                    .is_some_and(|addr| addr.parse::<std::net::SocketAddr>().is_ok())
            });
            return Ok((ip, if direct { Link::Direct } else { Link::Relay }));
        }
        let iface = self.iface.as_deref().context("缺少 --iface")?;
        let ip = name.parse().context("有线主机请填写 IPv4 地址")?;
        route(ip, iface)?;
        Ok((ip, Link::Wired(iface_speed(iface).map(|s| s as u32))))
    }
}
pub fn android_usb(serial: Option<&str>) -> Result<(String, Link)> {
    let list = read_cmd("adb", &["devices", "-l"])?;
    let mut devs = list.lines().filter_map(|line| {
        let mut cols = line.split_whitespace();
        let id = cols.next()?;
        if cols.next() != Some("device") || serial.is_some_and(|s| s != id) {
            return None;
        }
        let usb = cols.find_map(|c| c.strip_prefix("usb:"))?;
        Some((id.to_string(), usb.to_owned()))
    });
    let (serial, usb) = match devs.next() {
        Some(found) => found,
        None => {
            // Some ADB USB backends omit the physical path from devices -l.
            // -d selects only a unique physical USB transport.
            let id = read_cmd("adb", &["-d", "get-serialno"])
                .context("未发现唯一的 USB ADB 设备，请检查 adb devices -l 和 USB 主机模式")?;
            ensure!(
                !id.is_empty()
                    && id != "unknown"
                    && serial.is_none_or(|s| s == id)
                    && read_cmd("adb", &["-d", "get-state"])? == "device",
                "未发现已授权的所选 USB 设备"
            );
            return Ok((id, Link::Wired(None)));
        }
    };
    if devs.next().is_some() {
        bail!("多个 USB 设备，请指定 --serial")
    }
    let speed = read_speed(&Path::new("/sys/bus/usb/devices").join(usb));
    Ok((serial, Link::Wired(speed.map(|n| n as u32))))
}

#[derive(Args, Debug, Default)]
pub struct Quality {
    /// Override the negotiated USB speed, in Mb/s (e.g. 480, 5000, 10000, 20000).
    #[arg(long,value_parser=clap::value_parser!(u32).range(1..=40000))]
    pub usb_mbps: Option<u32>,
    /// Request an explicit even resolution, e.g. 1920x1200.
    #[arg(long)]
    pub size: Option<String>,
    #[arg(long,value_parser=clap::value_parser!(u32).range(10..=120))]
    pub fps: Option<u32>,
    #[arg(long,value_parser=clap::value_parser!(u32).range(1..=150))]
    pub mbps: Option<u32>,
}
#[derive(Debug)]
pub struct Profile {
    pub w: u32,
    pub h: u32,
    pub fps: u32,
    pub mbps: u32,
}
pub fn dims(s: &str) -> Result<(u32, u32)> {
    let (w, h) = s
        .split_once('x')
        .ok_or_else(|| anyhow!("分辨率格式为 WIDTHxHEIGHT"))?;
    let (w, h) = (w.parse::<u32>()?, h.parse::<u32>()?);
    ensure!(
        [w, h]
            .into_iter()
            .all(|n| (160..=8192).contains(&n) && n % 2 == 0),
        "边长须为 160–8192 的偶数"
    );
    Ok((w, h))
}
impl Quality {
    pub fn profile(&self, link: Link, panel: Option<(u32, u32)>) -> Result<Profile> {
        ensure!(
            self.usb_mbps.is_none() || matches!(link, Link::Wired(_)),
            "--usb-mbps 仅适用于有线模式"
        );
        let (long, short, fps, rate) = match link {
            Link::Wired(speed) => match self.usb_mbps.or(speed) {
                Some(1..=12) => (960, 540, 30, 3),
                Some(13..=480) => (1920, 1080, 60, 22),
                Some(5000..=9999) => (2560, 1440, 60, 42),
                Some(10000..=19999) => (3840, 2160, 60, 65),
                Some(20000..) => (3840, 2160, 60, 80),
                _ => (1280, 720, 30, 8),
            },
            Link::Direct => (1920, 1080, 60, 15),
            Link::Relay => (1280, 720, 30, 3),
        };
        let (w, h) = if let Some(size) = &self.size {
            dims(size)?
        } else {
            let (w, h) = panel.unwrap_or((long, short));
            let scale = (long as f64 / w.max(h) as f64)
                .min(short as f64 / w.min(h) as f64)
                .min(1.);
            (
                ((w as f64 * scale) as u32 / 2 * 2).max(2),
                ((h as f64 * scale) as u32 / 2 * 2).max(2),
            )
        };
        let rate = (rate as f64 * ((w as f64 * h as f64) / (long * short) as f64).min(1.))
            .round()
            .max(2.) as u32;
        Ok(Profile {
            w,
            h,
            fps: self.fps.unwrap_or(fps),
            mbps: self.mbps.unwrap_or(rate),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bandwidth() {
        let q = Quality::default();
        for (speed, w, rate) in [
            (12, 960, 3),
            (480, 1920, 22),
            (5000, 2560, 42),
            (10000, 3840, 65),
            (20000, 3840, 80),
        ] {
            let p = q.profile(Link::Wired(Some(speed)), None).unwrap();
            assert_eq!((p.w, p.mbps), (w, rate));
        }
    }
    #[test]
    fn panel_limit() {
        let p = Quality::default()
            .profile(Link::Wired(Some(20000)), Some((1200, 1920)))
            .unwrap();
        assert_eq!((p.w, p.h), (1200, 1920));
    }
    #[test]
    fn fallback() {
        assert_eq!(
            Quality::default()
                .profile(Link::Wired(None), None)
                .unwrap()
                .fps,
            30
        );
        assert_eq!(
            Quality::default().profile(Link::Relay, None).unwrap().mbps,
            3
        );
    }
    #[test]
    fn malformed_size() {
        for s in ["1x2", "800x599", "9x", "x", "8194x720"] {
            assert!(dims(s).is_err())
        }
    }
    #[test]
    fn peer_selection() {
        let st = serde_json::json!({"Peer":{"k":{"HostName":"Mac","DNSName":"mac.some.ts.net.","TailscaleIPs":["100.64.0.2"],"Online":true}}});
        assert_eq!(
            peer_ip(&st, "mac.some.ts.net").unwrap().to_string(),
            "100.64.0.2"
        );
        assert!(peer_ip(&st, "100.64.0.9").is_err());
    }
}

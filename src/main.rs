mod agent;
mod capture;
mod link;
use anyhow::{bail, ensure, Context, Result};
use clap::{Parser, Subcommand};
use link::{Link, Net, Quality};
use std::{
    fs,
    net::Ipv4Addr,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Parser)]
#[command(version, about = "Ubuntu 平板有线 / Tailnet 副屏接收器")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}
#[derive(Subcommand)]
enum Cmd {
    /// Open the tablet session launcher.
    Ui,
    /// Inspect installed backends, graphical session and USB controllers.
    Doctor,
    /// List tailnet device names, IPv4 and online status.
    Peers,
    /// Pair this receiver with a Sunshine host using Moonlight's PIN.
    Pair {
        host: String,
        #[command(flatten)]
        net: Net,
    },
    /// Display a desktop exported by Sunshine.
    Desktop {
        host: String,
        #[command(flatten)]
        net: Net,
        #[command(flatten)]
        quality: Quality,
        #[arg(long, default_value = "Desktop")]
        app: String,
        #[arg(long,default_value="auto",value_parser=["auto","H.264","HEVC","AV1"])]
        codec: String,
    },
    /// Mirror Android or create a secondary display using scrcpy 3+.
    Android {
        #[arg(long, conflicts_with = "tail_peer")]
        serial: Option<String>,
        #[arg(long, requires = "port")]
        tail_peer: Option<String>,
        #[arg(long,requires="tail_peer",value_parser=clap::value_parser!(u16).range(1..))]
        port: Option<u16>,
        #[arg(long)]
        extend: bool,
        #[arg(long, requires = "extend")]
        app: Option<String>,
        #[command(flatten)]
        quality: Quality,
    },
    /// Receive an iOS ReplayKit broadcaster's encrypted MPEG-TS/SRT stream.
    Ios {
        #[command(flatten)]
        net: Net,
        #[arg(long)]
        key_file: PathBuf,
        #[arg(long,default_value_t=9710,value_parser=clap::value_parser!(u16).range(1..))]
        port: u16,
        #[arg(long,value_parser=clap::value_parser!(u32).range(20..=2000))]
        latency_ms: Option<u32>,
    },
    /// Show an HDMI/USB-C capture card (v4l2). This path is video only.
    Capture {
        #[arg(long, default_value = "/dev/video0")]
        device: PathBuf,
        #[arg(long)]
        size: Option<String>,
        #[arg(long,value_parser=clap::value_parser!(u32).range(1..=120))]
        fps: Option<u32>,
        #[arg(long,default_value="auto",value_parser=["auto","mjpeg","h264","yuyv422","nv12"])]
        format: String,
        #[arg(long,value_parser=clap::value_parser!(u32).range(1..=40000))]
        usb_mbps: Option<u32>,
    },
    /// Read the tablet screen or inject a pointer click (Xorg or Wayland portal).
    Agent {
        #[command(subcommand)]
        op: AgentCmd,
    },
    /// Send a relative mouse report to the host attached to a SlateLink HID gadget.
    Hid {
        #[arg(long, default_value = "/dev/hidg0")]
        device: PathBuf,
        #[arg(long, allow_hyphen_values = true, default_value_t = 0)]
        dx: i8,
        #[arg(long, allow_hyphen_values = true, default_value_t = 0)]
        dy: i8,
        #[arg(long)]
        click: bool,
        /// Keep one local or SSH connection for JSONL move/click operations.
        #[arg(long, conflicts_with_all=["dx","dy","click"])]
        serve: bool,
        #[arg(long, requires = "ssh_user")]
        tail_peer: Option<String>,
        #[arg(long, requires = "tail_peer")]
        ssh_user: Option<String>,
    },
}
#[derive(Subcommand)]
enum AgentCmd {
    Info,
    Frame { path: PathBuf },
    Click { x: u32, y: u32 },
    Serve,
}
fn exists(name: &str) -> bool {
    std::env::var_os("PATH")
        .is_some_and(|path| std::env::split_paths(&path).any(|p| p.join(name).is_file()))
}
fn moonlight() -> Result<Command> {
    if exists("moonlight") {
        return Ok(Command::new("moonlight"));
    }
    if exists("flatpak")
        && link::read_cmd("flatpak", &["info", "com.moonlight_stream.Moonlight"]).is_ok()
    {
        let mut c = Command::new("flatpak");
        c.args(["run", "com.moonlight_stream.Moonlight"]);
        return Ok(c);
    }
    bail!("请安装 Moonlight Qt（moonlight 或 com.moonlight_stream.Moonlight Flatpak）")
}
fn run(c: &mut Command) -> Result<()> {
    // Replace the supervisor so SIGINT, window close and child exit status propagate naturally.
    let name = c.get_program().to_owned();
    Err(c.exec()).with_context(|| format!("启动 {name:?} 失败"))
}
fn profile(q: &Quality, link: Link) -> Result<link::Profile> {
    let p = q.profile(link, agent::Screen::open().ok().and_then(|s| s.size().ok()))?;
    eprintln!(
        "链路 {link:?}，请求 {}×{}，{} fps，{} Mb/s",
        p.w, p.h, p.fps, p.mbps
    );
    Ok(p)
}
fn receiver_env(c: &mut Command) -> &mut Command {
    if std::env::var_os("DISPLAY").is_some()
        && std::env::var("XDG_SESSION_TYPE").as_deref() != Ok("wayland")
    {
        c.env("QT_QPA_PLATFORM", "xcb")
            .env("SDL_VIDEODRIVER", "x11");
    }
    c
}
fn doctor() {
    for name in [
        "ip",
        "moonlight",
        "flatpak",
        "adb",
        "scrcpy",
        "ffplay",
        "tailscale",
        "v4l2-ctl",
    ] {
        println!("{name:12} {}", if exists(name) { "可用" } else { "未找到" })
    }
    println!(
        "Moonlight Qt    {}",
        if moonlight().is_ok() {
            "可用"
        } else {
            "未发现"
        }
    );
    println!(
        "X11 agent       {}",
        agent::Screen::open()
            .and_then(|s| s.info())
            .map(|v| v.to_string())
            .unwrap_or_else(|e| format!("{e:#}"))
    );
    if let Ok(entries) = fs::read_dir("/sys/class/udc") {
        for e in entries.flatten() {
            let n = e.file_name();
            println!(
                "UDC             {} {:?}",
                n.to_string_lossy(),
                link::udc_speed(&n.to_string_lossy())
            );
        }
    }
    if let Ok(entries) = fs::read_dir("/sys/class/net") {
        for e in entries.flatten() {
            let n = e.file_name();
            println!(
                "网卡            {}  USB {:?} Mb/s",
                n.to_string_lossy(),
                link::iface_speed(&n.to_string_lossy())
            );
        }
    }
}
fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::Ui => {
            let mut c = Command::new("/usr/bin/python3");
            c.args(["-c", include_str!("../scripts/launcher")])
                .arg(std::env::current_exe()?);
            run(&mut c)?
        }
        Cmd::Doctor => doctor(),
        Cmd::Peers => {
            let st = link::tail_status()?;
            for p in st["Peer"].as_object().into_iter().flat_map(|m| m.values()) {
                println!(
                    "{}\t{}\t{}",
                    p["DNSName"].as_str().unwrap_or("?"),
                    p["TailscaleIPs"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|v| v.as_str())
                        .collect::<Vec<_>>()
                        .join(", "),
                    if p["Online"] == true {
                        "online"
                    } else {
                        "offline"
                    }
                )
            }
        }
        Cmd::Pair { host, net } => {
            let (ip, _) = net.resolve(&host)?;
            run(moonlight()?.arg("pair").arg(ip.to_string()))?
        }
        Cmd::Desktop {
            host,
            net,
            quality,
            app,
            codec,
        } => {
            let (ip, link) = net.resolve(&host)?;
            let p = profile(&quality, link)?;
            let mut c = moonlight()?;
            receiver_env(&mut c).args([
                "stream",
                &ip.to_string(),
                &app,
                "--resolution",
                &format!("{}x{}", p.w, p.h),
                "--fps",
                &p.fps.to_string(),
                "--bitrate",
                &(p.mbps * 1000).to_string(),
                "--display-mode",
                "borderless",
                "--absolute-mouse",
                "--video-codec",
                &codec,
                "--video-decoder",
                "auto",
            ]);
            run(&mut c)?
        }
        Cmd::Android {
            serial,
            tail_peer,
            port,
            extend,
            app,
            quality,
        } => {
            let (serial, link) = if let (Some(peer), Some(port)) = (tail_peer, port) {
                let (ip, link) = Net {
                    tailnet: true,
                    iface: None,
                }
                .resolve(&peer)?;
                let addr = format!("{ip}:{port}");
                link::read_cmd("adb", &["connect", &addr])?;
                ensure!(
                    link::read_cmd("adb", &["-s", &addr, "get-state"])? == "device",
                    "ADB 尚未授权"
                );
                (addr, link)
            } else {
                link::android_usb(serial.as_deref())?
            };
            let p = profile(&quality, link)?;
            let mut c = Command::new("scrcpy");
            receiver_env(&mut c).args([
                "--serial",
                &serial,
                "--fullscreen",
                "--window-title=SlateLink Android",
                "--video-codec=h264",
                &format!("--max-size={}", p.w.max(p.h)),
                &format!("--max-fps={}", p.fps),
                &format!("--video-bit-rate={}M", p.mbps),
            ]);
            if extend {
                c.arg(format!("--new-display={}x{}", p.w, p.h)).arg(format!(
                    "--start-app={}",
                    app.as_deref().unwrap_or("com.android.settings")
                ));
            }
            run(&mut c)?
        }
        Cmd::Ios {
            net,
            key_file,
            port,
            latency_ms,
        } => {
            let ip = if net.tailnet {
                let st = link::tail_status()?;
                let src = link::iface_ip("tailscale0")?;
                ensure!(
                    st["Self"]["TailscaleIPs"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .any(|s| s.as_str().and_then(|v| v.parse::<Ipv4Addr>().ok()) == Some(src)),
                    "tailscale0 地址不匹配"
                );
                src
            } else {
                link::iface_ip(net.iface.as_deref().context("缺少 --iface")?)?
            };
            let pass = fs::read_to_string(key_file)?;
            let pass = pass.trim_end();
            ensure!(
                (10..=79).contains(&pass.len())
                    && pass
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b)),
                "SRT 密钥应为 10–79 个 ASCII 字母、数字、连字符或下划线"
            );
            let latency = latency_ms.unwrap_or(if net.tailnet { 160 } else { 60 });
            eprintln!("发送端选择 SRT caller → {ip}:{port}，MPEG-TS/H.264，AES-128，延迟 {latency} ms。等待一个广播。");
            // Hand FFmpeg its per-input options on an anonymous pipe. The
            // passphrase stays out of argv, logs and temporary playlist files.
            use std::{
                io::Write,
                os::{fd::OwnedFd, unix::net::UnixStream},
                process::Stdio,
            };
            let url=format!("srt://{ip}:{port}?mode=listener&transtype=live&pbkeylen=16&enforced_encryption=1&latency={}",latency*1000);
            let (reader, mut writer) = UnixStream::pair()?;
            write!(writer,"ffconcat version 1.0\nfile '{url}'\noption passphrase {pass}\noption probesize 262144\noption analyzeduration 500000\n")?;
            drop(writer);
            let mut c = Command::new("ffplay");
            c.stdin(Stdio::from(OwnedFd::from(reader)));
            receiver_env(&mut c).args([
                "-hide_banner",
                "-loglevel",
                "warning",
                "-window_title",
                "SlateLink iOS",
                "-fs",
                "-autoexit",
                "-framedrop",
                "-flags",
                "low_delay",
                "-probesize",
                "262144",
                "-analyzeduration",
                "500000",
                "-f",
                "concat",
                "-safe",
                "0",
                "-protocol_whitelist",
                "pipe,srt,udp",
                "pipe:0",
            ]);
            run(&mut c)?
        }
        Cmd::Capture {
            device,
            size,
            fps,
            format,
            usb_mbps,
        } => {
            ensure!(device.exists(), "未发现采集卡 {}", device.display());
            let q = Quality {
                size,
                fps,
                usb_mbps,
                mbps: None,
            };
            let mode = capture::choose(&device, &format, &q)?;
            eprintln!(
                "UVC {} {}x{} @ {} fps",
                mode.format, mode.w, mode.h, mode.fps
            );
            let mut c = Command::new("ffplay");
            receiver_env(&mut c).args([
                "-fs",
                "-framedrop",
                "-window_title",
                "SlateLink HDMI",
                "-f",
                "v4l2",
                "-input_format",
                mode.format,
                "-video_size",
                &format!("{}x{}", mode.w, mode.h),
                "-framerate",
                &mode.fps.to_string(),
            ]);
            run(c.arg("-i").arg(&device))?
        }
        Cmd::Agent { op } => {
            if std::env::var("XDG_SESSION_TYPE").as_deref() == Ok("wayland") {
                let mut c = Command::new("/usr/bin/python3");
                c.args(["-c", include_str!("../scripts/wayland-agent")]);
                match op {
                    AgentCmd::Info => c.arg("info"),
                    AgentCmd::Frame { path } => c.arg("frame").arg(path),
                    AgentCmd::Click { x, y } => {
                        c.arg("click").arg(x.to_string()).arg(y.to_string())
                    }
                    AgentCmd::Serve => c.arg("serve"),
                };
                return run(&mut c);
            }
            let s = agent::Screen::open()?;
            match op {
                AgentCmd::Info => println!("{}", s.info()?),
                AgentCmd::Frame { path } => {
                    let (_, _, png) = s.png()?;
                    fs::write(path, png)?;
                }
                AgentCmd::Click { x, y } => s.click(x, y)?,
                AgentCmd::Serve => s.serve()?,
            }
        }
        Cmd::Hid {
            device,
            dx,
            dy,
            click,
            serve,
            tail_peer,
            ssh_user,
        } => {
            if let (Some(peer), Some(user)) = (tail_peer, ssh_user) {
                ensure!(
                    !user.is_empty()
                        && user
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"_.".contains(&b)),
                    "无效的 SSH 用户名"
                );
                let file = device.to_str().context("设备路径错误")?;
                ensure!(
                    file.strip_prefix("/dev/hidg")
                        .is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())),
                    "远端设备须为 /dev/hidgN"
                );
                let (ip, _) = Net {
                    tailnet: true,
                    iface: None,
                }
                .resolve(&peer)?;
                let mut c = Command::new("ssh");
                c.args([
                    "-T",
                    "-o",
                    "BatchMode=yes",
                    "-o",
                    "StrictHostKeyChecking=yes",
                    "-o",
                    "ConnectTimeout=5",
                    &format!("{user}@{ip}"),
                    "slatelink",
                    "hid",
                    "--device",
                    file,
                ]);
                if serve {
                    c.arg("--serve");
                } else {
                    c.args(["--dx", &dx.to_string(), "--dy", &dy.to_string()]);
                }
                if click {
                    c.arg("--click");
                }
                run(&mut c)?
            } else {
                agent::hid(Path::new(&device), dx, dy, click, serve)?
            }
        }
    }
    Ok(())
}

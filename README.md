# SlateLink 0.1

把运行 Ubuntu 的平板用作副屏。有线桌面串流走 USB 网卡，Android 可以直接走 ADB。连接窗口负责配对和启动播放，Rust agent 为本机程序提供截图和点击。本文中的分辨率、帧率和码率均为请求值。手机 SoC、Ubuntu 显卡驱动、线材及主机编码器共同决定实测表现。

## 安装与首次运行

ARM64 平板先运行 `dpkg --print-architecture`，应显示 `arm64`。在下载目录执行下面的命令。安装只在本机增加程序、USB 配置工具和应用菜单入口。USB 配置按需生效。

```sh
sudo apt install ./slatelink_0.1.0_arm64.deb
slatelink doctor
slatelink ui
```

也可以直接解压完整包。目录内有两种 CPU 架构的静态二进制、源码、脚本和测试。在 ARM64 平板上运行 `./bin/linux-arm64/slatelink doctor`。各串流后端单独安装，可按实际设备选择。

| 来源 | 平板端后端 | 主机端准备 | 画面与输入 |
| --- | --- | --- | --- |
| Windows | Moonlight Qt | Sunshine；虚拟显示器或 HDMI 显示器模拟器 | 主机选择“扩展这些显示器”，平板接收第二桌面；输入随串流回传 |
| macOS | Moonlight Qt | Sunshine；BetterDisplay 虚拟屏或 HDMI 显示器模拟器 | 扩展桌面；授权屏幕录制和辅助功能后回传输入 |
| Android | adb + scrcpy 3.0 或以上 | 允许 USB 调试或配对无线调试 | 支持镜像；兼容机型可在独立虚拟屏启动应用，两种模式均有输入 |
| iPhone / iPad | FFplay（带 libsrt） | 支持 ReplayKit 的 SRT 广播应用，如 Larix Screencaster | 系统广播镜像；点击另走辅助触控 + 实体 HID |
| 有视频输出的设备 | FFplay + v4l2-ctl | 视频适配器和 UVC 采集卡 | 电脑可识别为实际外接屏；手机按其外接显示能力输出。UVC 只传视频 |

`sudo apt install ffmpeg v4l-utils adb` 可安装基础工具。Moonlight 可装官方 Flatpak。scrcpy 须确认 `scrcpy --version`，部分 Ubuntu 发行版仓库的版本较旧。ARM64 可按上游 Linux 文档原生构建。请在图形桌面的普通用户会话运行 SlateLink，只有配置 USB gadget 或调整设备权限需要管理员权限。

上游项目和安装说明见 [Sunshine](https://docs.lizardbyte.dev/projects/sunshine/latest/) · [Moonlight Qt](https://github.com/moonlight-stream/moonlight-qt) · [scrcpy Linux 安装](https://github.com/Genymobile/scrcpy/blob/master/doc/linux.md) · [Larix Screencaster](https://softvelum.com/larix/screencaster/)。

## Windows 或 Mac 通过一根 USB 线连接

**接线前确认 USB 角色。** 这条路径需要平板的端口、USB 控制器和 Ubuntu 内核支持 peripheral/gadget 模式。运行 `ls /sys/class/udc` 应能看到控制器。仅支持 Host 的平板可用两端以太网适配器加网线，或使用下文的 UVC 采集路线。普通 USB 数据线无法把输出型 USB-C 口直接变成 DisplayPort 输入。单线网络方案需要先配置主机软件。

1. 主机安装 Sunshine，在主机本地网页完成首次设置。Windows 创建可用于当前系统的签名虚拟显示器，或插入 HDMI 显示器模拟器，在系统显示设置中选“扩展”。Mac 可用 BetterDisplay 创建虚拟屏并选择用作扩展显示器，允许 Sunshine 录屏和辅助功能控制。
2. 在 Sunshine 启动日志找到扩展屏。将“Output Name”设置为该屏标识并应用配置。当前版 Windows 使用日志中的 `device_id`，macOS 使用显示器数字 ID。把一个颜色明显的窗口拖到第二屏，方便核对。主机上的虚拟显示器决定是否得到独立桌面。
3. 平板创建 USB 网卡并接上数据线。Windows 11 优先 NCM，Windows 10 可试 RNDIS，macOS 优先 ECM。命令返回实际网卡名称。若平板已有厂商 gadget 占用控制器，工具会报告冲突，请按该机型的 USB 设置切换功能。不要解绑正在使用的系统 gadget。

```sh
sudo slatelink-usb up --driver ncm
# macOS 使用下面一条代替上面的 ncm 命令
# sudo slatelink-usb up --driver ecm
```

4. 默认平板地址为 `192.168.77.1/30`。在主机新出现的 USB 以太网网卡手动设置 `192.168.77.2`，子网掩码 `255.255.255.252`，网关和 DNS 留空。若地址冲突，可在创建时加 `--address` 并同步更换主机地址。平板用 `ip route get 192.168.77.2` 核对实际网卡。允许 Sunshine 的串流防火墙规则用于该连接。
5. 在平板配对，按 Moonlight 提示将 PIN 输入主机 Sunshine 的 PIN 页面，然后启动桌面。下例的 `usb0` 替换为脚本返回值。也可打开 `slatelink ui`，选择主机配对，再连接。

```sh
slatelink pair 192.168.77.2 --iface usb0
slatelink desktop 192.168.77.2 --iface usb0
# 为性能较弱的平板指定码流
slatelink desktop 192.168.77.2 --iface usb0 --size 1280x720 --fps 30 --mbps 8 --codec H.264
```

退出 Moonlight 可用 Ctrl+Alt+Shift+Q。结束使用后运行 `sudo slatelink-usb down` 撤销本工具的 gadget。更换 gadget 驱动前也先执行 down。使用完整压缩包时，以 `sudo ./scripts/usb-gadget` 代替 `sudo slatelink-usb`。

主机配置参考 [Sunshine 显示器选择](https://docs.lizardbyte.dev/projects/sunshine/latest/md_docs_2configuration.html#output_name) · [BetterDisplay](https://github.com/waydabber/BetterDisplay) · [Windows Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver)。

## Android 有线

此时平板要当 **USB Host**。若刚用过上述 gadget，先停止它，并按平板的端口设置切到 Host/OTG。开启手机开发者选项和 USB 调试，解锁后确认此平板的 ADB 密钥。

```sh
adb devices -l
slatelink android --extend --app com.android.settings
slatelink android
```

第一条串流命令创建独立显示器并启动设置应用；第二条串流命令镜像主屏。多台设备加 `--serial`。scrcpy 捕获平板的鼠标点击并传回对应 Android 显示器。部分系统需要额外打开“USB 调试（安全设置）”。Android 厂商窗口策略和应用自身的多显示器支持会影响哪些应用能放到副屏。受保护内容可能呈黑色。

参考 [scrcpy 虚拟显示器](https://github.com/Genymobile/scrcpy/blob/master/doc/virtual-display.md)。

## Tailnet 串流

平板和来源设备登录同一个 tailnet，并按访问控制规则允许选定的串流连接。Ubuntu 端使用有 `tailscale0` 的常规 TUN 模式。支持按在线节点的 Tailscale IPv4、主机名或完整 MagicDNS 名称选择来源。连接前检查目标路由。在 USB 和 tailnet 上，Sunshine/Moonlight、scrcpy 的输入方式相同。

```sh
slatelink peers
slatelink pair studio-mac --tailnet
slatelink desktop studio-mac --tailnet
```

Android 使用已授权的 ADB 连接。Android 11 及以上可先在“无线调试 → 使用配对码配对设备”读取配对端口，再从无线调试主页读取**连接端口**。两者通常不同，而且可能变化。将示例中的地址、端口替换为实际值。

```sh
adb pair 100.80.0.20:37123
slatelink android --tail-peer 100.80.0.20 --port 41865 --extend
```

部分 Android 系统只在物理 WLAN 地址监听无线调试。如果通过 Tailscale IP 无法访问该端口，这台设备的直接 tailnet ADB 路径就无法建立；有线路径仍可使用。检查 tailnet ACL、手机监听地址和端口，不需要对公网开放调试端口。

## iPhone / iPad 广播与点击

**显示模式。** ReplayKit 广播手机当前允许共享的画面。iPhone 上不能用这条接口创建任意系统级扩展桌面，普通 App 也没有系统范围触摸注入接口。支持原生外接扩展显示的 iPad 可走下一节的硬件视频输出。iOS 广播需要用户从系统界面启动。

**有线拓扑。** iPhone/iPad 当 USB Host，Ubuntu 平板当 USB 网卡和 HID 鼠标。USB-C 机型需要支持数据的接线和正确的角色协商；Lightning 机型通常需要支持 USB Host 的供电相机转接器。在手机设置中确认能看到以太网接口，配置 `192.168.77.2/30`，平板为 `192.168.77.1/30`。网卡兼容性、供电和辅助触控识别需按机型验证；也可用两个兼容以太网适配器互联传视频。

```sh
sudo slatelink-usb up --driver ecm --mouse
# 在用户目录创建广播密码，将其中的值填入手机广播应用
umask 077
openssl rand -hex 16 > slatelink-srt.key
slatelink ios --iface usb0 --key-file slatelink-srt.key
```

在 Larix Screencaster 等应用中选择 SRT caller，目标 `srt://192.168.77.1:9710`，MPEG-TS、H.264、AES-128，相同密码，低延迟编码。从 iOS 控制中心长按“屏幕录制”，选该广播应用并开始。可先试 720p30、4 Mb/s。无线时运行下条命令，手机改发平板的 Tailscale IPv4，tailnet ACL 允许到平板的 UDP 9710。SRT 有线接收延迟默认 60 ms，无线为 160 ms，可用 `--latency-ms` 覆盖。这是传输缓冲参数，端到端延迟另含采集、编码、解码与扫描显示时间。编码档位由广播应用设置。广播结束后重新启动接收命令可接下一次。

```sh
slatelink ios --tailnet --key-file slatelink-srt.key
```

**有线鼠标。** 在 iOS 开启“设置 → 辅助功能 → 触控 → 辅助触控”，确认鼠标已识别。以 gadget 配置脚本输出的 HID 设备为准。以下命令向右移动相对指针，然后在指针当前位置单击。

```sh
sudo setfacl -m "u:$(id -un):rw" /dev/hidg0
slatelink hid --device /dev/hidg0 --dx 20 --dy 0
slatelink hid --device /dev/hidg0 --click
```

HID 提供真实的相对鼠标输入，受 iOS 指针加速度影响。自动化程序可以截图观察指针、移动再点击。点击 FFplay 的视频窗口只会作用在播放器上。跨地点无线操作 iOS 时，需要一个留在手机旁并通过 USB 连接手机的 Linux HID 桥；桥可以是有 UDC 的 Linux 单板机。桥上安装 SlateLink，创建带 `--mouse` 的 gadget，将 HID 访问权限授予 SSH 用户。配置 OpenSSH 密钥并核对主机指纹，先用 Tailscale IPv4 完成一次正常 SSH 登录。平板可通过下面的命令向桥发送鼠标报告。没有桥或其他受支持的输入设备时，无线 iOS 只有画面。

```sh
slatelink hid --tail-peer ios-bridge --ssh-user tablet --dx 12 --dy -4 --click
```

连续操作可以在本机或远程 HID 桥复用一条打开的连接。运行 `slatelink hid --serve`，或运行 `slatelink hid --tail-peer ios-bridge --ssh-user tablet --serve`，逐行发送 `{"id":1,"op":"move","dx":12,"dy":-4}`、`{"id":2,"op":"click"}`。每轴位移范围为 −127 至 127。

## HDMI / USB-C 实体副屏

来源设备的视频输出 → HDMI（或 USB-C 转 HDMI）→ UVC 采集卡 → Ubuntu 平板的 Host 口。此时主机能读到采集卡的 EDID。Windows 或 Mac 在系统里选择扩展屏后，平板就能显示独立桌面。iPhone 通常镜像，支持扩展外接显示的 iPad 或桌面模式的 Android 按系统能力工作。

```sh
v4l2-ctl --list-devices
slatelink capture --device /dev/video0
slatelink capture --device /dev/video0 --format mjpeg --size 1920x1080 --fps 30
```

程序枚举设备实际公布的离散模式，并按该 USB 设备协商速度选择格式。USB 2.0 下会排除超过带宽预算的原始格式；高速口可选 NV12/YUYV，采集卡提供时也支持 MJPEG 或 H.264。此路径未接入采集卡的独立音频接口。若同时使用 USB HID 输入，需要第二个能独立进入 peripheral 模式的控制器或单独的 HID 桥。

## 本机 agent

在平板的桌面用户会话运行。Xorg 使用纯 Rust 的 X11 协议客户端从根窗口读取图像，经 XTEST 注入点击。坐标使用截图像素，原点在左上。Moonlight 启用了绝对鼠标，scrcpy 接管流窗口内的输入。请保持对应播放窗口可见、置前，按截图中的实际画面选点，避开黑边。若平台启用了绕过桌面合成的直接扫描输出而截图黑屏，应在该平板上切换为桌面窗口渲染并复测。

```sh
slatelink agent info
slatelink agent frame /tmp/tablet.png
slatelink agent click 320 240
slatelink agent serve
```

`serve` 每行接收一个 JSON 请求，在 stdout 返回一个带相同 id 的 JSON 对象并刷新。适合已有 agent 作为子进程长连接调用，省去逐次启动和授权。成功返回 `ok:true,result`，失败返回 `ok:false,error`。`frame` 返回宽高、MIME 和 Base64 PNG。`click` 的坐标直接对应同一会话截图，旋转屏幕后重新取帧。采集与编码视频由串流后端负责，PNG 用于按需观察。

```jsonl
{"id":1,"op":"info"}
{"id":2,"op":"frame"}
{"id":3,"op":"click","x":320,"y":240}
```

Wayland 会话使用桌面的 RemoteDesktop / ScreenCast portal 申请屏幕和指针权限，通过 PipeWire 取帧。请安装并使用支持这两个 portal 的桌面（如 GNOME），在弹窗中选择平板屏幕并允许控制。推荐使用持续的 `agent serve`。不同缩放下根据所选屏幕的逻辑尺寸换算坐标。安装所需组件的 Ubuntu 命令如下。部分轻量合成器只提供 ScreenCast，此时需换用支持输入的桌面会话或 Xorg。

```sh
sudo apt install python3-gi python3-pil gir1.2-gstreamer-1.0 gir1.2-gst-plugins-base-1.0 gstreamer1.0-pipewire gstreamer1.0-plugins-base xdg-desktop-portal xdg-desktop-portal-gnome
```

## 链路档位与调优

Sunshine 和 Android 路径在建立连接时选择初始码流。优先使用所选设备或接口的 USB sysfs 协商值，gadget 使用 UDC 的 current_speed。有些内核只报告 SuperSpeedPlus，默认按 10 Gb/s 处理。确认实际链路为双通道 20 Gb/s 时可用 `--usb-mbps 20000` 指定。Xorg 下同时按平板桌面尺寸缩小请求画幅和码率；Wayland 下可用 `--size` 对齐面板。UVC 路径单独选择采集卡所支持的模式。

| 链路 | 默认上限 | 默认码率上限 |
| --- | --- | --- |
| USB 2.0 High-Speed，480 Mb/s | 1080p60 | 22 Mb/s |
| USB 3.x，5 Gb/s | 1440p60 | 42 Mb/s |
| USB 3.x，10 Gb/s | 2160p60 | 65 Mb/s |
| USB 3.2 Gen 2x2，20 Gb/s | 2160p60 | 80 Mb/s |
| 未知 USB 速度 | 720p30 | 8 Mb/s |
| Tailnet 确认直连 | 1080p60 | 15 Mb/s |
| Tailnet 中继或探测不确定 | 720p30 | 3 Mb/s |

这些是起始档位。USB 2.0 也可能顺畅跑 1080p60，强行提高码率通常无法补偿慢解码器。使用 Moonlight 的统计叠层 Ctrl+Alt+Shift+S 区分网络丢帧和客户端解码耗时。先确认实际显示设备、硬件解码路径和帧时间，再调 `--fps`、`--mbps`、`--size`。60 fps 的每帧预算约 16.7 ms。桌面默认允许 Moonlight 选择编解码器；Android 默认 H.264。Tailnet 路径可用 `tailscale ping 主机` 查看直连或中继，网络状况变化后重新连接会重新选档。

## 构建与验证范围

```sh
cargo build --release --locked
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
python3 tests/backends.py target/release/slatelink
python3 tests/screen_session.py target/release/slatelink --srt
/usr/bin/python3 tests/wayland_frame.py
```

X11 测试需要 Xvfb、Tk、Pillow、FFmpeg、FFplay 以及 libsrt，Wayland 数据转换测试需要上面的 GStreamer 依赖。测试都可以在隔离的桌面中运行。有线 gadget 配置仅创建名为 slatelink 的 configfs 实例。发行包不包含第三方驱动和后端程序。

本版已在 Linux 隔离显示会话中验证截图、真实窗口接收点击、H.264 加密 SRT 回环显示；另有链路档位、UVC 模式选择和客户端参数测试。Wayland 已测试 GStreamer 帧的行对齐和带缩放的坐标换算，完整的系统授权弹窗和指针注入尚待真机验证。未连接实际平板、四种主机或真实 tailnet，未测各档吞吐、持续运行温度、端到端延迟或硬件解码。验收时应将独特窗口放在扩展屏、截帧确认、点击该窗口并观察来源设备上的变化，再分别检查 USB 2.0、3.x 和 tailnet 下的帧时间。这样可以分别定位显示器选择、输入坐标和吞吐问题。

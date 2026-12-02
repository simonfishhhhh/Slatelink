use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{
    fs,
    io::{self, BufRead, Write},
    path::Path,
};
use x11rb::{
    connection::Connection,
    protocol::{xproto::*, xtest},
    rust_connection::RustConnection,
    CURRENT_TIME,
};

pub struct Screen {
    conn: RustConnection,
    idx: usize,
}
impl Screen {
    pub fn open() -> Result<Self> {
        ensure!(
            std::env::var("XDG_SESSION_TYPE").as_deref() != Ok("wayland"),
            "当前会话使用 Wayland，agent 将通过 RemoteDesktop portal 请求授权"
        );
        let (conn, idx) =
            x11rb::connect(None).context("连接 X11 DISPLAY 失败，请在桌面用户会话运行")?;
        Ok(Self { conn, idx })
    }
    fn root(&self) -> &x11rb::protocol::xproto::Screen {
        &self.conn.setup().roots[self.idx]
    }
    pub fn size(&self) -> Result<(u32, u32)> {
        let g = self.conn.get_geometry(self.root().root)?.reply()?;
        Ok((g.width.into(), g.height.into()))
    }
    pub fn info(&self) -> Result<Value> {
        let (w, h) = self.size()?;
        let p = self.conn.query_pointer(self.root().root)?.reply()?;
        Ok(
            json!({"width":w,"height":h,"x":p.root_x,"y":p.root_y,"coordinate_space":"x11-root-pixels","backend":"X11"}),
        )
    }
    pub fn click(&self, x: u32, y: u32) -> Result<()> {
        let (w, h) = self.size()?;
        ensure!(
            x < w && y < h && x <= i16::MAX as u32 && y <= i16::MAX as u32,
            "点击坐标在屏幕范围之外 ({w}x{h})"
        );
        xtest::get_version(&self.conn, 2, 2)?
            .reply()
            .context("XTEST 不可用")?;
        let root = self.root().root;
        xtest::fake_input(
            &self.conn,
            MOTION_NOTIFY_EVENT,
            0,
            CURRENT_TIME,
            root,
            x as i16,
            y as i16,
            0,
        )?
        .check()?;
        xtest::fake_input(
            &self.conn,
            BUTTON_PRESS_EVENT,
            1,
            CURRENT_TIME,
            root,
            0,
            0,
            0,
        )?
        .check()?;
        xtest::fake_input(
            &self.conn,
            BUTTON_RELEASE_EVENT,
            1,
            CURRENT_TIME,
            root,
            0,
            0,
            0,
        )?
        .check()?;
        Ok(())
    }
    pub fn png(&self) -> Result<(u32, u32, Vec<u8>)> {
        let (w, h) = self.size()?;
        let root = self.root();
        let setup = self.conn.setup();
        let format = setup
            .pixmap_formats
            .iter()
            .find(|f| f.depth == root.root_depth)
            .context("未知像素格式")?;
        let visual = root
            .allowed_depths
            .iter()
            .flat_map(|d| &d.visuals)
            .find(|v| v.visual_id == root.root_visual)
            .context("缺少 X11 visual")?;
        ensure!(
            visual.class == VisualClass::TRUE_COLOR
                && matches!(format.bits_per_pixel, 16 | 24 | 32),
            "需要 16/24/32 位 TrueColor 桌面"
        );
        let bytes = usize::from(format.bits_per_pixel / 8);
        let pad = usize::from(format.scanline_pad) / 8;
        let stride = (w as usize * bytes).div_ceil(pad) * pad;
        let frame = self
            .conn
            .get_image(
                ImageFormat::Z_PIXMAP,
                root.root,
                0,
                0,
                w as u16,
                h as u16,
                u32::MAX,
            )?
            .reply()?;
        ensure!(frame.data.len() >= stride * h as usize, "X11 帧不完整");
        let mut data = Vec::with_capacity(w as usize * h as usize * 3);
        let masks = [visual.red_mask, visual.green_mask, visual.blue_mask];
        ensure!(masks.iter().all(|m| *m != 0), "不支持的颜色掩码");
        for row in frame.data.chunks_exact(stride).take(h as usize) {
            for pixel in row[..w as usize * bytes].chunks_exact(bytes) {
                let mut val = 0u32;
                if setup.image_byte_order == ImageOrder::LSB_FIRST {
                    for (i, b) in pixel.iter().enumerate() {
                        val |= (*b as u32) << (8 * i)
                    }
                } else {
                    for b in pixel {
                        val = (val << 8) | *b as u32
                    }
                }
                for mask in masks {
                    let shift = mask.trailing_zeros();
                    data.push(
                        (((val & mask) >> shift) as u64 * 255 / (mask >> shift) as u64) as u8,
                    );
                }
            }
        }
        let mut out = Vec::new();
        {
            let mut e = png::Encoder::new(&mut out, w, h);
            e.set_color(png::ColorType::Rgb);
            e.set_depth(png::BitDepth::Eight);
            e.set_compression(png::Compression::Fast);
            e.write_header()?.write_image_data(&data)?;
        }
        Ok((w, h, out))
    }
    fn dispatch(&self, req: &Value) -> Result<Value> {
        match req["op"].as_str() {
            Some("info") => self.info(),
            Some("frame") => {
                let (w, h, bytes) = self.png()?;
                Ok(json!({"width":w,"height":h,"mime":"image/png","data":STANDARD.encode(bytes)}))
            }
            Some("click") => {
                let coord = |k: &str| -> Result<u32> {
                    Ok(u32::try_from(
                        req[k].as_u64().with_context(|| format!("无效坐标 {k}"))?,
                    )?)
                };
                self.click(coord("x")?, coord("y")?)?;
                Ok(json!({}))
            }
            _ => bail!("op 必须为 info、frame 或 click"),
        }
    }
    pub fn serve(&self) -> Result<()> {
        json_lines(|req| self.dispatch(req))
    }
}
fn json_lines(mut dispatch: impl FnMut(&Value) -> Result<Value>) -> Result<()> {
    let mut out = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let line = line?;
        let mut id = Value::Null;
        let result = (|| {
            let req: Value = serde_json::from_str(&line)?;
            id = req["id"].clone();
            dispatch(&req)
        })();
        let reply = match result {
            Ok(v) => json!({"id":id,"ok":true,"result":v}),
            Err(e) => json!({"id":id,"ok":false,"error":format!("{e:#}")}),
        };
        serde_json::to_writer(&mut out, &reply)?;
        out.write_all(b"\n")?;
        out.flush()?;
    }
    Ok(())
}
pub fn hid(device: &Path, dx: i8, dy: i8, click: bool, serve: bool) -> Result<()> {
    use std::os::unix::fs::FileTypeExt;
    ensure!(
        device
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n
                .strip_prefix("hidg")
                .is_some_and(|v| !v.is_empty() && v.bytes().all(|b| b.is_ascii_digit())))
            && fs::metadata(device)?.file_type().is_char_device(),
        "需要 /dev/hidgN 字符设备"
    );
    let mut f = fs::OpenOptions::new().write(true).open(device)?;
    if serve {
        return json_lines(|req| {
            let delta = |k: &str| -> Result<i8> {
                Ok(i8::try_from(
                    req[k].as_i64().with_context(|| format!("无效位移 {k}"))?,
                )?)
            };
            match req["op"].as_str() {
                Some("move") => mouse_report(&mut f, delta("dx")?, delta("dy")?, false)?,
                Some("click") => mouse_report(&mut f, 0, 0, true)?,
                _ => bail!("HID 操作必须为 move 或 click"),
            }
            Ok(json!({}))
        });
    }
    mouse_report(&mut f, dx, dy, click)
}
fn mouse_report(f: &mut impl Write, dx: i8, dy: i8, click: bool) -> Result<()> {
    ensure!(dx != -128 && dy != -128, "HID 位移范围为 -127..127");
    if dx != 0 || dy != 0 {
        f.write_all(&[0, dx as u8, dy as u8])?
    }
    if click {
        f.write_all(&[1, 0, 0])?;
        f.write_all(&[0, 0, 0])?
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hid_reports() {
        let mut bytes = Vec::new();
        mouse_report(&mut bytes, -10, 20, true).unwrap();
        assert_eq!(bytes, vec![0, 246, 20, 1, 0, 0, 0, 0, 0]);
        assert!(mouse_report(&mut bytes, -128, 0, false).is_err());
    }
}

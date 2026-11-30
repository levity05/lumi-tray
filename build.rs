use std::fs::{self, File};
use std::io::Write;
use std::path::Path;

/// Renders a crisp RGBA sun icon at `size x size` for Windows ICO embedding.
fn render_icon_rgba(size: u32) -> Vec<u8> {
    let mut rgba = vec![0u8; (size * size * 4) as usize];
    let s = size as f32;
    let cx = (s - 1.0) * 0.5;
    let cy = (s - 1.0) * 0.5;
    let scale = s / 32.0;

    for y in 0..size {
        for x in 0..size {
            let dx = (x as f32 - cx) / scale;
            let dy = (y as f32 - cy) / scale;
            let dist = (dx * dx + dy * dy).sqrt();
            let angle = dy.atan2(dx);

            // Soft dark-blue circular badge background for high contrast in Explorer & Task Manager
            let idx = ((y * size + x) * 4) as usize;
            let bg_alpha = ((15.4 - dist) / 0.9).clamp(0.0, 1.0);
            if bg_alpha <= 0.01 {
                continue;
            }

            let mut sun_alpha = 0.0f32;
            if dist <= 5.6 {
                sun_alpha = ((6.1 - dist).clamp(0.0, 1.0)).max(sun_alpha);
            }
            if (7.8..=12.4).contains(&dist) {
                let sector = (angle + std::f32::consts::PI) / std::f32::consts::FRAC_PI_4;
                let frac = (sector - sector.round()).abs();
                let ray_half = 0.16 * (10.5 / dist);
                if frac < ray_half {
                    let edge = ((ray_half - frac) / 0.06).clamp(0.0, 1.0);
                    let end_fade = ((12.4 - dist).min(dist - 7.8) / 0.9).clamp(0.0, 1.0);
                    sun_alpha = sun_alpha.max(edge * end_fade);
                }
            }

            // Composite golden sun over Windows accent blue badge
            let bg_r = 0.0f32;
            let bg_g = 103.0f32;
            let bg_b = 192.0f32;
            let fg_r = 255.0f32;
            let fg_g = 224.0f32;
            let fg_b = 96.0f32;

            let r = bg_r * (1.0 - sun_alpha) + fg_r * sun_alpha;
            let g = bg_g * (1.0 - sun_alpha) + fg_g * sun_alpha;
            let b = bg_b * (1.0 - sun_alpha) + fg_b * sun_alpha;

            rgba[idx] = r.round() as u8;
            rgba[idx + 1] = g.round() as u8;
            rgba[idx + 2] = b.round() as u8;
            rgba[idx + 3] = (bg_alpha * 255.0).round() as u8;
        }
    }
    rgba
}

/// Writes a valid Windows `.ico` containing uncompressed 32-bit BGRA BMP entries (16, 32, 48 px).
fn write_ico(path: &Path, sizes: &[u32]) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }

    let mut images: Vec<(u32, Vec<u8>)> = Vec::new();
    for &sz in sizes {
        let rgba = render_icon_rgba(sz);
        let mut bmp = Vec::new();
        // BITMAPINFOHEADER (40 bytes)
        bmp.extend_from_slice(&40u32.to_le_bytes()); // biSize
        bmp.extend_from_slice(&(sz as i32).to_le_bytes()); // biWidth
        bmp.extend_from_slice(&((sz * 2) as i32).to_le_bytes()); // biHeight (XOR + AND)
        bmp.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
        bmp.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
        bmp.extend_from_slice(&0u32.to_le_bytes()); // biCompression = BI_RGB
        bmp.extend_from_slice(&(sz * sz * 4).to_le_bytes()); // biSizeImage
        bmp.extend_from_slice(&0i32.to_le_bytes()); // biXPelsPerMeter
        bmp.extend_from_slice(&0i32.to_le_bytes()); // biYPelsPerMeter
        bmp.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
        bmp.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

        // Pixel data: bottom-up BGRA
        for y in (0..sz).rev() {
            for x in 0..sz {
                let i = ((y * sz + x) * 4) as usize;
                bmp.push(rgba[i + 2]); // B
                bmp.push(rgba[i + 1]); // G
                bmp.push(rgba[i]); // R
                bmp.push(rgba[i + 3]); // A
            }
        }

        // AND mask (1 bit per pixel, rows padded to 4 bytes)
        let row_bytes = ((sz + 31) / 32) * 4;
        bmp.resize(bmp.len() + (row_bytes * sz) as usize, 0);

        images.push((sz, bmp));
    }

    let mut ico = Vec::new();
    // ICONDIR (6 bytes)
    ico.extend_from_slice(&0u16.to_le_bytes()); // reserved
    ico.extend_from_slice(&1u16.to_le_bytes()); // type = 1 (ICO)
    ico.extend_from_slice(&(images.len() as u16).to_le_bytes()); // count

    let mut offset = 6u32 + (images.len() as u32) * 16u32;
    for (sz, data) in &images {
        let dim = if *sz >= 256 { 0u8 } else { *sz as u8 };
        ico.push(dim); // bWidth
        ico.push(dim); // bHeight
        ico.push(0); // bColorCount
        ico.push(0); // bReserved
        ico.extend_from_slice(&1u16.to_le_bytes()); // wPlanes
        ico.extend_from_slice(&32u16.to_le_bytes()); // wBitCount
        ico.extend_from_slice(&(data.len() as u32).to_le_bytes()); // dwBytesInRes
        ico.extend_from_slice(&offset.to_le_bytes()); // dwImageOffset
        offset += data.len() as u32;
    }

    for (_, data) in &images {
        ico.extend_from_slice(data);
    }

    let mut f = File::create(path).expect("failed to create icon.ico");
    f.write_all(&ico).expect("failed to write icon.ico");
}

fn main() {
    let ico_path = Path::new("assets/icon.ico");
    write_ico(ico_path, &[16, 32, 48, 64]);

    let mut res = winresource::WindowsResource::new();
    res.set_icon(ico_path.to_str().unwrap());
    res.set("ProductName", "LumiTray");
    res.set("FileDescription", "LumiTray — Яркость, разрешение и Гц экранов");
    res.compile().expect("failed to compile Windows resources");
}

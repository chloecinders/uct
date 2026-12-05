use std::io::Cursor;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

use gpui::Window;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, DestroyIcon, HICON, ICON_BIG, ICON_SMALL, LR_DEFAULTCOLOR,
    SendMessageW, WM_SETICON,
};

use crate::overlay::Hwnd;
use crate::theme;

const ICO: &[u8] = include_bytes!("../assets/misc/icon.ico");

static SET_FOR: AtomicU32 = AtomicU32::new(0);
static ICONS: Mutex<[isize; 2]> = Mutex::new([0; 2]);

pub fn sync(window: &Window) {
    let version = theme::version().wrapping_add(1);

    if SET_FOR.swap(version, Ordering::Relaxed) == version {
        return;
    }

    let Some(hwnd) = Hwnd::of(window) else { return };
    let hwnd = HWND(hwnd.raw() as isize as *mut _);
    let scale = window.scale_factor();
    let mut icons = ICONS.lock().unwrap();

    for (slot, (kind, base)) in [(ICON_BIG, 32.), (ICON_SMALL, 16.)].into_iter().enumerate() {
        let Some(icon) = make((base * scale).round() as u32) else {
            continue;
        };

        unsafe {
            SendMessageW(
                hwnd,
                WM_SETICON,
                Some(WPARAM(kind as usize)),
                Some(LPARAM(icon.0 as isize)),
            );

            if icons[slot] != 0 {
                let _ = DestroyIcon(HICON(icons[slot] as *mut _));
            }
        }

        icons[slot] = icon.0 as isize;
    }
}

fn make(size: u32) -> Option<HICON> {
    let (src_size, rgba) = source(size)?;
    let palette = theme::palette();

    let rgb = |color: u32| {
        [
            (color >> 16) as u8 as f32,
            (color >> 8) as u8 as f32,
            color as u8 as f32,
        ]
    };

    let (bg, fg) = (rgb(palette.primary), rgb(palette.on_primary));

    let mask_stride = size.div_ceil(32) * 4;
    let mut res = Vec::with_capacity(40 + (size * size * 4 + mask_stride * size) as usize);

    for size_px in [40u32, size, size * 2] {
        res.extend_from_slice(&size_px.to_le_bytes());
    }

    res.extend_from_slice(&1u16.to_le_bytes());
    res.extend_from_slice(&32u16.to_le_bytes());
    res.extend_from_slice(&[0; 24]);

    for y in (0..size).rev() {
        for x in 0..size {
            let [red, _, _, alpha] = sample(&rgba, src_size, size, x, y);
            let mix_amount = ((red - 47.) / (251. - 47.)).clamp(0., 1.);

            let mix = |channel: usize| {
                (bg[channel] + (fg[channel] - bg[channel]) * mix_amount).round() as u8
            };

            res.extend_from_slice(&[mix(2), mix(1), mix(0), alpha.round() as u8]);
        }
    }
    res.resize(res.len() + (mask_stride * size) as usize, 0);

    unsafe {
        CreateIconFromResourceEx(
            &res,
            true,
            0x00030000,
            size as i32,
            size as i32,
            LR_DEFAULTCOLOR,
        )
        .ok()
    }
}

fn source(size: u32) -> Option<(u32, Vec<u8>)> {
    let count = u16::from_le_bytes([ICO[4], ICO[5]]) as usize;
    let entries: Vec<(u32, usize, usize)> = (0..count)
        .map(|index| {
            let entry = &ICO[6 + 16 * index..22 + 16 * index];
            let side = if entry[0] == 0 { 256 } else { entry[0] as u32 };
            let len = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
            let offset = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
            (side, offset, len)
        })
        .collect();

    let (side, offset, len) = entries
        .iter()
        .filter(|&&(side, ..)| side >= size)
        .min_by_key(|&&(side, ..)| side)
        .or_else(|| entries.iter().max_by_key(|&&(side, ..)| side))
        .copied()?;

    let mut reader = png::Decoder::new(Cursor::new(&ICO[offset..offset + len]))
        .read_info()
        .ok()?;

    let mut buf = vec![0; reader.output_buffer_size()?];
    let info = reader.next_frame(&mut buf).ok()?;

    if info.color_type != png::ColorType::Rgba || info.bit_depth != png::BitDepth::Eight {
        return None;
    }

    buf.truncate(info.buffer_size());
    Some((side, buf))
}

fn sample(rgba: &[u8], src: u32, dst: u32, x: u32, y: u32) -> [f32; 4] {
    let scale = src as f32 / dst as f32;
    let (x0, x1) = (
        (x as f32 * scale) as u32,
        (((x + 1) as f32 * scale).ceil() as u32).min(src),
    );

    let (y0, y1) = (
        (y as f32 * scale) as u32,
        (((y + 1) as f32 * scale).ceil() as u32).min(src),
    );

    let (mut sum, mut alpha, mut count) = ([0f32; 3], 0f32, 0f32);

    for sy in y0..y1.max(y0 + 1) {
        for sx in x0..x1.max(x0 + 1) {
            let offset = ((sy * src + sx) * 4) as usize;
            let pixel_alpha = rgba[offset + 3] as f32;

            for channel in 0..3 {
                sum[channel] += rgba[offset + channel] as f32 * pixel_alpha;
            }

            alpha += pixel_alpha;
            count += 1.;
        }
    }

    if alpha == 0. {
        return [47., 0., 0., 0.];
    }

    [
        sum[0] / alpha,
        sum[1] / alpha,
        sum[2] / alpha,
        alpha / count,
    ]
}

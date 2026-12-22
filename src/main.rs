#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::sync::Arc;

use eframe::egui;
use mail_assistant::app::MailAssistantApp;
use mail_assistant::models::{APP_NAME_EN, APP_NAME_ZH};

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("{APP_NAME_ZH} · {APP_NAME_EN}"))
            .with_inner_size([1340.0, 850.0])
            .with_min_inner_size([1060.0, 640.0])
            .with_icon(app_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "MailAssistant",
        options,
        Box::new(|cc| Ok(Box::new(MailAssistantApp::new(cc)))),
    )
}

/// Procedurally drawn 64×64 app icon: blue rounded square with a white envelope.
fn app_icon() -> Arc<egui::IconData> {
    const SIZE: usize = 64;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    let blue = [37.0f32, 99.0, 235.0];
    let white = [255.0f32, 255.0, 255.0];
    let corner = 14.0f32;

    for y in 0..SIZE {
        for x in 0..SIZE {
            let mut cover = 0u32;
            let mut white_cover = 0u32;
            for sy in 0..4 {
                for sx in 0..4 {
                    let px = x as f32 + (sx as f32 + 0.5) / 4.0;
                    let py = y as f32 + (sy as f32 + 0.5) / 4.0;
                    if !inside_rounded_rect(px, py, 0.0, 0.0, SIZE as f32, SIZE as f32, corner) {
                        continue;
                    }
                    cover += 1;
                    let in_env = in_rect_outline(px, py, 14.0, 20.0, 50.0, 44.0, 3.0);
                    let in_flap = dist_to_segment(px, py, 15.5, 21.5, 32.0, 34.0) < 1.7
                        || dist_to_segment(px, py, 48.5, 21.5, 32.0, 34.0) < 1.7;
                    if in_env || in_flap {
                        white_cover += 1;
                    }
                }
            }
            if cover == 0 {
                continue;
            }
            let t = white_cover as f32 / cover as f32;
            let r = (blue[0] * (1.0 - t) + white[0] * t).round() as u8;
            let g = (blue[1] * (1.0 - t) + white[1] * t).round() as u8;
            let b = (blue[2] * (1.0 - t) + white[2] * t).round() as u8;
            let a = (cover as f32 / 16.0 * 255.0).round() as u8;
            let i = (y * SIZE + x) * 4;
            rgba[i] = r;
            rgba[i + 1] = g;
            rgba[i + 2] = b;
            rgba[i + 3] = a;
        }
    }

    Arc::new(egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    })
}

fn inside_rounded_rect(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, r: f32) -> bool {
    if px < x0 || px > x1 || py < y0 || py > y1 {
        return false;
    }
    let cx = px.clamp(x0 + r, x1 - r);
    let cy = py.clamp(y0 + r, y1 - r);
    let dx = px - cx;
    let dy = py - cy;
    dx * dx + dy * dy <= r * r
}

fn in_rect_outline(px: f32, py: f32, x0: f32, y0: f32, x1: f32, y1: f32, t: f32) -> bool {
    let inside_outer = px >= x0 && px <= x1 && py >= y0 && py <= y1;
    let inside_inner = px >= x0 + t && px <= x1 - t && py >= y0 + t && py <= y1 - t;
    inside_outer && !inside_inner
}

fn dist_to_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let vx = bx - ax;
    let vy = by - ay;
    let wx = px - ax;
    let wy = py - ay;
    let len2 = vx * vx + vy * vy;
    let t = if len2 <= f32::EPSILON {
        0.0
    } else {
        ((wx * vx + wy * vy) / len2).clamp(0.0, 1.0)
    };
    let cx = ax + t * vx;
    let cy = ay + t * vy;
    let dx = px - cx;
    let dy = py - cy;
    (dx * dx + dy * dy).sqrt()
}

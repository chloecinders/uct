#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod abc;
mod act;
mod app_icon;
mod bars;
mod control;
mod cooldowns;
mod dots;
mod export;
mod fflogs;
mod held;
mod inject;
mod input;
mod install;
mod logline;
mod meter;
mod mitigation;
mod overlay;
mod positions;
mod replay;
mod scroll;
mod settings;
mod source;
mod split;
mod theme;
mod time_text;
mod update;
mod upload;
mod view;
mod widgets;

use std::cell::Cell;
use std::rc::Rc;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

use gpui::{
    App, AppContext, Application, Bounds, TitlebarOptions, WindowAppearance,
    WindowBackgroundAppearance, WindowBounds, WindowKind, WindowOptions, point, px, size,
};
use uct_shared::Mapping;

use crate::control::ControlView;
use crate::export::Exporter;
use crate::meter::Meter;
use crate::view::MeterView;

fn main() {
    update::startup();

    let mapping = match Mapping::create() {
        Ok(mapping) => Arc::new(mapping),
        Err(error) => {
            eprintln!("creating the shared memory block failed: {error}");
            std::process::exit(1);
        }
    };

    {
        let header = mapping.header();
        header.app_pid.store(std::process::id(), Ordering::Release);
        header
            .unload_request
            .store(uct_shared::UnloadRequest::None as u32, Ordering::Release);

        settings::load_position(header);
    }

    std::thread::spawn(act::aoe::load);
    update::spawn_checks();

    let meter = Arc::new(Mutex::new(Meter::default()));
    source::spawn(meter.clone());

    Application::new().run(move |cx: &mut App| {
        input::bind_keys(cx);
        theme::load_fonts(cx);

        theme::load(matches!(
            cx.window_appearance(),
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        ));

        settings::load();
        let overlay_hwnd = Rc::new(Cell::new(0isize));
        let mut exporter = Exporter::new(mapping.clone());
        let export_hwnd = overlay_hwnd.clone();

        gpui::frame_export::set_frame_hook(Some(Box::new(move |hwnd, device, context, frame| {
            if hwnd == export_hwnd.get() {
                exporter.on_frame(device, context, frame)
            }
        })));

        cx.on_window_closed(|cx| cx.quit()).detach();

        let overlay_options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                point(px(80.), px(200.)),
                size(px(300.), px(250.)),
            ))),
            titlebar: None,
            focus: false,
            show: true,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        };

        let overlay_mapping = mapping.clone();
        let overlay_meter = meter.clone();

        cx.open_window(overlay_options, move |window, cx| {
            let header = overlay_mapping.header();
            header.drag_exclude_right.store(0, Ordering::Release);
            if let Some(hwnd) = overlay::Hwnd::of(window) {
                overlay::prepare(hwnd);
                header.gpui_hwnd.store(hwnd.raw(), Ordering::Release);
                overlay_hwnd.set(hwnd.raw() as isize);
            }
            cx.new(|cx| MeterView::new(overlay_meter, overlay_mapping, window, cx))
        })
        .expect("failed to open the overlay window");

        let main_options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1060.), px(700.)),
                cx,
            ))),
            titlebar: Some(TitlebarOptions {
                title: Some("uct".into()),
                appears_transparent: true,
                ..Default::default()
            }),
            focus: true,
            show: true,
            ..Default::default()
        };

        cx.open_window(main_options, move |_, cx| {
            cx.new(|cx| ControlView::new(mapping, meter, "ffxiv_dx11.exe".to_string(), cx))
        })
        .expect("failed to open the main window");

        cx.activate(true);
    });
}

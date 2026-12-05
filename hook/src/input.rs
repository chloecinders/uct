use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, Ordering};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetClientRect, GetWindowThreadProcessId, HC_ACTION, HHOOK, MSG, PM_REMOVE,
    PostMessageW, SetWindowsHookExW, UnhookWindowsHookEx, WH_GETMESSAGE, WM_LBUTTONDBLCLK,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NULL, WM_RBUTTONDOWN, WM_RBUTTONUP,
};

use crate::{log, mapping};

static HOOK: AtomicIsize = AtomicIsize::new(0);
static INSTALLED: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

static ACTIVE: AtomicBool = AtomicBool::new(false);
static LEFT: AtomicI32 = AtomicI32::new(0);
static TOP: AtomicI32 = AtomicI32::new(0);
static RIGHT: AtomicI32 = AtomicI32::new(0);
static BOTTOM: AtomicI32 = AtomicI32::new(0);
static BB_WIDTH: AtomicI32 = AtomicI32::new(0);
static BB_HEIGHT: AtomicI32 = AtomicI32::new(0);

static DRAGGING: AtomicBool = AtomicBool::new(false);
static DRAG_X: AtomicI32 = AtomicI32::new(0);
static DRAG_Y: AtomicI32 = AtomicI32::new(0);
static HOVERING: AtomicBool = AtomicBool::new(false);

pub fn set_active(active: bool) {
    ACTIVE.store(active, Ordering::Release);
}

pub fn set_overlay(rect: RECT, back_buffer: (i32, i32)) {
    LEFT.store(rect.left, Ordering::Release);
    TOP.store(rect.top, Ordering::Release);
    RIGHT.store(rect.right, Ordering::Release);
    BOTTOM.store(rect.bottom, Ordering::Release);
    BB_WIDTH.store(back_buffer.0, Ordering::Release);
    BB_HEIGHT.store(back_buffer.1, Ordering::Release);
}

pub fn install(window: HWND) {
    if INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }

    WINDOW.store(window.0 as isize, Ordering::Release);
    let thread = unsafe { GetWindowThreadProcessId(window, None) };

    match unsafe { SetWindowsHookExW(WH_GETMESSAGE, Some(get_message_hook), None, thread) } {
        Ok(hook) => {
            HOOK.store(hook.0 as isize, Ordering::Release);

            log::write(&format!(
                "watching mouse messages of the game window {:?} (thread {thread})",
                window.0
            ));
        }

        Err(e) => log::write(&format!("hooking the game window's messages failed: {e}")),
    }
}

pub fn uninstall() -> bool {
    end_drag();

    if let Some(mapping) = crate::mapping() {
        leave(mapping.header().gpui_hwnd.load(Ordering::Acquire));
    }

    WINDOW.store(0, Ordering::Release);
    let hook = HOOK.swap(0, Ordering::AcqRel);

    if hook == 0 {
        return true;
    }

    if let Err(e) = unsafe { UnhookWindowsHookEx(HHOOK(hook as *mut _)) } {
        log::write(&format!("removing the message hook failed: {e}"));
        return false;
    }

    true
}

unsafe extern "system" fn get_message_hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let _call = crate::ActiveCall::enter();

    if code == HC_ACTION as i32 && !crate::unloading() && lparam.0 != 0 {
        let msg = unsafe { &mut *(lparam.0 as *mut MSG) };
        let window = WINDOW.load(Ordering::Acquire);

        if window != 0 && msg.hwnd.0 as isize == window {
            let removing = wparam.0 as u32 & PM_REMOVE.0 != 0;

            if handle(msg.hwnd, msg.message, msg.wParam, msg.lParam, removing) {
                msg.message = WM_NULL;
            }
        }
    }

    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

fn handle(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM, removing: bool) -> bool {
    if !matches!(
        msg,
        WM_MOUSEMOVE
            | WM_LBUTTONDOWN
            | WM_LBUTTONUP
            | WM_LBUTTONDBLCLK
            | WM_RBUTTONDOWN
            | WM_RBUTTONUP
    ) {
        return false;
    }

    let Some(header) = mapping().map(|mapping| mapping.header()) else {
        return false;
    };

    let locked = header.locked.load(Ordering::Acquire) != 0;

    if !ACTIVE.load(Ordering::Acquire) || locked {
        if removing {
            end_drag();
            leave(header.gpui_hwnd.load(Ordering::Acquire));
        }

        return false;
    }

    let mut client = RECT::default();

    if unsafe { GetClientRect(hwnd, &mut client) }.is_err() {
        return false;
    }

    let (cw, ch) = (client.right.max(1), client.bottom.max(1));
    let x = (lparam.0 & 0xFFFF) as i16 as i32 * BB_WIDTH.load(Ordering::Acquire) / cw;
    let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as i32 * BB_HEIGHT.load(Ordering::Acquire) / ch;

    if DRAGGING.load(Ordering::Acquire) {
        if removing {
            match msg {
                WM_MOUSEMOVE => {
                    header
                        .pos_x
                        .store(x - DRAG_X.load(Ordering::Acquire), Ordering::Release);
                    header
                        .pos_y
                        .store(y - DRAG_Y.load(Ordering::Acquire), Ordering::Release);
                }
                WM_LBUTTONUP => end_drag(),
                _ => {}
            }
        }
        return true;
    }

    let (left, top) = (LEFT.load(Ordering::Acquire), TOP.load(Ordering::Acquire));
    let (right, bottom) = (
        RIGHT.load(Ordering::Acquire),
        BOTTOM.load(Ordering::Acquire),
    );

    let gpui = header.gpui_hwnd.load(Ordering::Acquire);

    if x < left || x >= right || y < top || y >= bottom {
        if removing {
            leave(gpui);
        }
        return false;
    }

    if !removing {
        return true;
    }

    HOVERING.store(true, Ordering::Release);
    let (lx, ly) = (x - left, y - top);

    let drag_height = header.drag_height.load(Ordering::Acquire) as i32;
    let drag_right = right - left - header.drag_exclude_right.load(Ordering::Acquire) as i32;

    if msg == WM_LBUTTONDOWN && ly < drag_height && lx < drag_right {
        DRAGGING.store(true, Ordering::Release);
        DRAG_X.store(lx, Ordering::Release);
        DRAG_Y.store(ly, Ordering::Release);
        unsafe { SetCapture(hwnd) };

        return true;
    }

    if gpui != 0 {
        let local = ((ly as u16 as isize) << 16) | (lx as u16 as isize);

        unsafe {
            let _ = PostMessageW(Some(HWND(gpui as *mut _)), msg, wparam, LPARAM(local));
        }
    }
    true
}

fn end_drag() {
    if DRAGGING.swap(false, Ordering::AcqRel) {
        unsafe {
            let _ = ReleaseCapture();
        }
    }
}

fn leave(gpui: u64) {
    if HOVERING.swap(false, Ordering::AcqRel) && gpui != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(gpui as *mut _)), 0x02A3, WPARAM(0), LPARAM(0));
        }
    }
}

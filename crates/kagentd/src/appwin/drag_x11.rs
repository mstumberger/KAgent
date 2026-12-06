//! The X connection of a widget drag (`drag.rs` has the logic and its tests). One connection per drag:
//! XInput 2 raw motion and raw button release on the root window (delivered while the browser holds the
//! pointer), `QueryPointer` for the position, one `ConfigureWindow` per wake-up, and an unmapped window of
//! its own that a stop wakes with a client message. Not tested without a display: the logic it serves is.

use std::sync::Arc;

use x11rb::connection::Connection;
use x11rb::protocol::xinput::{self, ConnectionExt as _, XIEventMask};
use x11rb::protocol::xproto::{ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux, EventMask, KeyButMask, WindowClass};
use x11rb::protocol::Event as XEvent;
use x11rb::rust_connection::RustConnection;

use super::drag::{self, DragIo, Event, Pointer};
use super::{AppWindows, DragKind, Geom};

/// XIAllMasterDevices: the events of every master pointer.
const ALL_MASTER_DEVICES: u16 = 1;

pub struct XDrag {
    conn: Arc<RustConnection>,
    root: u32,
    window: u32,
    wake: u32,
    radius: u16,
}

/// Wakes a running drag from another thread (the page's stop).
pub struct Waker {
    conn: Arc<RustConnection>,
    wake: u32,
}

impl Waker {
    pub fn wake(&self) {
        let ev = ClientMessageEvent::new(32, self.wake, x11rb::protocol::xproto::AtomEnum::CARDINAL, [0u32; 5]);
        // With no event mask the event goes to the client that made the window: the drag's own connection.
        let _ = self.conn.send_event(false, self.wake, EventMask::NO_EVENT, ev);
        let _ = self.conn.flush();
    }
}

impl XDrag {
    /// A connection for a drag of `window` (hex id). `Err` says why there is none (no X server, no XInput 2).
    pub fn open(window_hex: &str, radius: u16) -> Result<(XDrag, Waker), String> {
        let window = u32::from_str_radix(window_hex.trim_start_matches("0x"), 16).map_err(|_| "no window id".to_string())?;
        let (conn, screen) = x11rb::connect(None).map_err(|e| format!("no X server: {e}"))?;
        let root = conn.setup().roots.get(screen).ok_or("no X screen")?.root;
        let v = conn.xinput_xi_query_version(2, 2).map_err(|e| e.to_string())?.reply().map_err(|e| format!("no XInput 2: {e}"))?;
        if v.major_version < 2 {
            return Err("no XInput 2".into());
        }
        let wake = conn.generate_id().map_err(|e| e.to_string())?;
        conn.create_window(0, wake, root, 0, 0, 1, 1, 0, WindowClass::INPUT_ONLY, 0, &CreateWindowAux::new()).map_err(|e| e.to_string())?;
        let mask = xinput::EventMask { deviceid: ALL_MASTER_DEVICES, mask: vec![XIEventMask::RAW_MOTION | XIEventMask::RAW_BUTTON_RELEASE] };
        conn.xinput_xi_select_events(root, &[mask]).map_err(|e| e.to_string())?.check().map_err(|e| format!("XInput 2 events: {e:?}"))?;
        let conn = Arc::new(conn);
        Ok((XDrag { conn: conn.clone(), root, window, wake, radius }, Waker { conn, wake }))
    }

    /// The window's client geometry in root coordinates.
    pub fn geometry(&self) -> Option<Geom> {
        let g = self.conn.get_geometry(self.window).ok()?.reply().ok()?;
        let t = self.conn.translate_coordinates(self.window, self.root, 0, 0).ok()?.reply().ok()?;
        Some(Geom { x: t.dst_x as i32, y: t.dst_y as i32, w: g.width as u32, h: g.height as u32 })
    }

    fn kind(&self, ev: &XEvent) -> Event {
        match ev {
            XEvent::XinputRawMotion(_) => Event::Motion,
            XEvent::XinputRawButtonRelease(_) => Event::Release,
            XEvent::ClientMessage(m) if m.window == self.wake => Event::Stop,
            XEvent::Error(e) if e.bad_value == self.window => Event::WindowGone,
            _ => Event::Other,
        }
    }
}

impl Drop for XDrag {
    fn drop(&mut self) {
        let _ = self.conn.destroy_window(self.wake);
        let _ = self.conn.flush();
    }
}

impl DragIo for XDrag {
    fn events(&mut self) -> Option<Vec<Event>> {
        let first = self.conn.wait_for_event().ok()?;
        let mut out = vec![self.kind(&first)];
        while let Ok(Some(ev)) = self.conn.poll_for_event() {
            out.push(self.kind(&ev));
        }
        Some(out)
    }

    fn pointer(&mut self) -> Option<Pointer> {
        let p = self.conn.query_pointer(self.root).ok()?.reply().ok()?;
        Some(Pointer { x: p.root_x as i32, y: p.root_y as i32, down: p.mask.contains(KeyButMask::BUTTON1) })
    }

    fn configure(&mut self, g: Geom, resize: bool) {
        let mut aux = ConfigureWindowAux::new().x(g.x).y(g.y);
        if resize {
            aux = aux.width(g.w).height(g.h);
        }
        let _ = self.conn.configure_window(self.window, &aux);
        let _ = self.conn.flush();
    }

    fn round(&mut self, w: u32, h: u32) {
        crate::rounded::put(self.conn.as_ref(), self.window, w.min(u16::MAX as u32) as u16, h.min(u16::MAX as u32) as u16, self.radius);
    }
}

impl AppWindows {
    /// Move or resize the widget with the real pointer, in this process (shell.md section 10.3): one X
    /// connection, raw pointer events, one configure request per wake-up, until the button is up or
    /// `drag_stop`. The shape guard is paused meanwhile and the shape put once at the end.
    pub async fn drag_start(self: &Arc<Self>, kind: DragKind) {
        use std::sync::atomic::Ordering;
        self.drag_stop();
        let generation = self.drag_gen.fetch_add(1, Ordering::SeqCst) + 1;
        let Some(id) = self.fast_id().await else { return };
        let me = self.clone();
        tokio::task::spawn_blocking(move || me.drag_blocking(&id, kind, generation));
    }

    fn drag_blocking(&self, id: &str, kind: DragKind, generation: u64) {
        use std::sync::atomic::Ordering;
        static SAID: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
        // The widget ends round at its smallest 240x280; the main window ends without a shape at its smallest 560x400.
        let (min, radius) = drag::limits(self.current_mode());
        let (mut io, waker) = match XDrag::open(id, radius) {
            Ok(x) => x,
            Err(e) => {
                if !SAID.swap(true, Ordering::SeqCst) {
                    tracing::warn!("the widget cannot be dragged here: {e}");
                }
                return;
            }
        };
        let (Some(g0), Some(p0)) = (io.geometry(), drag::DragIo::pointer(&mut io)) else {
            *self.cached_id.lock().unwrap() = None; // the window was made again
            return;
        };
        *self.waker.lock().unwrap() = Some(waker);
        if self.drag_gen.load(Ordering::SeqCst) != generation {
            *self.waker.lock().unwrap() = None; // stopped before it began
            return;
        }
        self.dragging.store(true, Ordering::SeqCst);
        let out = drag::run(&mut io, drag::Drag::new(kind, (p0.x, p0.y), g0, min));
        self.dragging.store(false, Ordering::SeqCst);
        *self.waker.lock().unwrap() = None;
        if out == drag::Outcome::Gone {
            *self.cached_id.lock().unwrap() = None;
        }
    }

    /// The page's pointer-up: end the running drag at once.
    pub fn drag_stop(&self) {
        self.drag_gen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        if let Some(w) = self.waker.lock().unwrap().as_ref() {
            w.wake();
        }
    }
}

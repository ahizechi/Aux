//! The drawn controls of the flyout and the taskbar widget exposed to screen readers through
//! Microsoft Active Accessibility (as in AccountSwitcher). Each control drawn is a child with a name,
//! a role, a state and, for sliders and the repeat button, a value; the default action presses it.

use std::cell::Cell;

use windows::core::{implement, Interface, Result, BSTR, GUID, HRESULT, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Com::{IDispatch, IDispatch_Impl, ITypeInfo, DISPATCH_FLAGS, DISPPARAMS, EXCEPINFO};
use windows::Win32::System::Ole::{IEnumVARIANT, IEnumVARIANT_Impl};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Controls::STATE_SYSTEM_FOCUSABLE;
use windows::Win32::UI::Input::KeyboardAndMouse::GetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;

use crate::panel::{Control, ControlKind};
use crate::{band, panel_scale, with, App};

/// A screen reader pressed a control (wparam: its child id).
pub const WM_ACCESS_ACTION: u32 = WM_APP + 9;
/// A screen reader moved the focus to a control (wparam: its child id).
pub const WM_ACCESS_FOCUS: u32 = WM_APP + 10;

// Not agile: COM then delivers every call, including a screen reader's from another process, on
// the UI thread, where the app state lives.
#[implement(IAccessible, IEnumVARIANT, Agile = false)]
struct Drawn {
    hwnd: HWND,
    position: Cell<usize>,
}

/// A control of either window, its area in client pixels.
struct Item {
    id: i32,
    name: String,
    value: Option<String>,
    kind: ControlKind,
    area: RECT,
    focused: bool,
}

/// The controls `hwnd` shows; None when it is neither window.
fn items(app: &App, hwnd: HWND) -> Option<Vec<Item>> {
    if hwnd == app.panel {
        let s = panel_scale(hwnd);
        let px = |v: f32| (v * s).round() as i32;
        let item = |c: Control| Item {
            id: c.action.child_id(),
            area: RECT { left: px(c.area.left), top: px(c.area.top), right: px(c.area.right), bottom: px(c.area.bottom) },
            focused: app.ui.focus == Some(c.action),
            name: c.name,
            value: c.value,
            kind: c.kind,
        };
        return Some(app.ui.controls().into_iter().map(item).collect());
    }
    let band = app.band.as_ref().filter(|b| b.hwnd == hwnd)?;
    let item = |(hit, name, area): (band::Hit, String, RECT)| Item { id: hit.child_id(), name, value: None, kind: ControlKind::Button, area, focused: false };
    Some(band.controls(&app.ui.now, &crate::band_shows(app)).into_iter().map(item).collect())
}

pub fn object_result(app: &mut App, hwnd: HWND, wparam: WPARAM) -> LRESULT {
    // From now on the flyout tells screen readers what changes.
    app.access_used |= hwnd == app.panel;
    let accessible: IAccessible = Drawn { hwnd, position: Cell::new(0) }.into();
    // COM takes the returned object through the system accessibility marshaler.
    unsafe { LresultFromObject(&IAccessible::IID, wparam, &accessible) }
}

fn no_value<T>() -> Result<T> {
    Err(S_FALSE.into())
}

impl Drawn {
    fn app<T>(&self, f: impl FnOnce(&App) -> Result<T>) -> Result<T> {
        with(|app| if unsafe { IsWindowVisible(self.hwnd) }.as_bool() { f(app) } else { Err(CO_E_OBJNOTCONNECTED.into()) }).ok_or(CO_E_OBJNOTCONNECTED)?
    }

    fn items(&self) -> Result<Vec<Item>> {
        self.app(|app| items(app, self.hwnd).ok_or(CO_E_OBJNOTCONNECTED.into()))
    }

    fn control<T>(&self, child: &VARIANT, f: impl FnOnce(&Item) -> Result<T>) -> Result<T> {
        let id = i32::try_from(child)?;
        f(self.items()?.iter().find(|c| c.id == id).ok_or(E_INVALIDARG)?)
    }

    fn command(&self, child: &VARIANT, message: u32) -> Result<()> {
        self.control(child, |control| unsafe { PostMessageW(Some(self.hwnd), message, WPARAM(control.id as usize), LPARAM(0)) })
    }
}

impl IDispatch_Impl for Drawn_Impl {
    fn GetTypeInfoCount(&self) -> Result<u32> {
        Ok(0)
    }
    fn GetTypeInfo(&self, _: u32, _: u32) -> Result<ITypeInfo> {
        Err(E_NOTIMPL.into())
    }
    fn GetIDsOfNames(&self, _: *const GUID, _: *const PCWSTR, _: u32, _: u32, _: *mut i32) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn Invoke(
        &self,
        _: i32,
        _: *const GUID,
        _: u32,
        _: DISPATCH_FLAGS,
        _: *const DISPPARAMS,
        _: *mut VARIANT,
        _: *mut EXCEPINFO,
        _: *mut u32,
    ) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

impl IAccessible_Impl for Drawn_Impl {
    fn accParent(&self) -> Result<IDispatch> {
        let mut parent = std::ptr::null_mut();
        unsafe {
            CreateStdAccessibleObject(self.hwnd, OBJID_WINDOW.0, &IAccessible::IID, &mut parent)?;
            IAccessible::from_raw(parent).cast()
        }
    }
    fn accChildCount(&self) -> Result<i32> {
        Ok(self.items()?.len() as i32)
    }
    fn get_accChild(&self, child: &VARIANT) -> Result<IDispatch> {
        self.control(child, |_| no_value())
    }
    fn get_accName(&self, child: &VARIANT) -> Result<BSTR> {
        if i32::try_from(child)? == 0 {
            self.app(|app| Ok(BSTR::from(if self.hwnd == app.panel { app.ui.accessible_name() } else { "Aux" })))
        } else {
            self.control(child, |control| Ok(BSTR::from(control.name.as_str())))
        }
    }
    fn get_accValue(&self, child: &VARIANT) -> Result<BSTR> {
        if i32::try_from(child)? == 0 {
            return no_value();
        }
        self.control(child, |control| control.value.as_deref().map(BSTR::from).map_or_else(no_value, Ok))
    }
    fn get_accDescription(&self, child: &VARIANT) -> Result<BSTR> {
        if i32::try_from(child)? == 0 {
            return self.app(|app| app.ui.accessible_status().filter(|_| self.hwnd == app.panel).as_deref().map(BSTR::from).map_or_else(no_value, Ok));
        }
        no_value()
    }
    fn get_accRole(&self, child: &VARIANT) -> Result<VARIANT> {
        if i32::try_from(child)? == 0 {
            return Ok((ROLE_SYSTEM_PANE as i32).into());
        }
        self.control(child, |control| {
            let role = match control.kind {
                ControlKind::Button => ROLE_SYSTEM_PUSHBUTTON,
                ControlKind::Choice(_) => ROLE_SYSTEM_RADIOBUTTON,
                ControlKind::Toggle(_) => ROLE_SYSTEM_CHECKBUTTON,
                ControlKind::Slider => ROLE_SYSTEM_SLIDER,
                ControlKind::Text => ROLE_SYSTEM_TEXT,
                ControlKind::Menu(_) => ROLE_SYSTEM_BUTTONDROPDOWN,
            };
            Ok((role as i32).into())
        })
    }
    fn get_accState(&self, child: &VARIANT) -> Result<VARIANT> {
        let focused_window = unsafe { GetFocus() } == self.hwnd;
        if i32::try_from(child)? == 0 {
            return self.app(|app| {
                let focusable = if self.hwnd == app.panel { STATE_SYSTEM_FOCUSABLE.0 } else { 0 };
                let state = focusable | if focused_window { STATE_SYSTEM_FOCUSED } else { 0 };
                Ok((state as i32).into())
            });
        }
        // The widget never takes the keyboard.
        let focusable = self.app(|app| Ok(self.hwnd == app.panel))?;
        self.control(child, |control| {
            let mut state = if focusable { STATE_SYSTEM_FOCUSABLE.0 } else { 0 };
            if control.focused && focused_window {
                state |= STATE_SYSTEM_FOCUSED;
            }
            match control.kind {
                ControlKind::Choice(true) => state |= STATE_SYSTEM_SELECTED | STATE_SYSTEM_CHECKED,
                ControlKind::Toggle(true) => state |= STATE_SYSTEM_CHECKED,
                ControlKind::Menu(true) => state |= STATE_SYSTEM_EXPANDED,
                ControlKind::Menu(false) => state |= STATE_SYSTEM_COLLAPSED,
                _ => {}
            }
            Ok((state as i32).into())
        })
    }
    fn get_accHelp(&self, _: &VARIANT) -> Result<BSTR> {
        no_value()
    }
    fn get_accHelpTopic(&self, _: *mut BSTR, _: &VARIANT) -> Result<i32> {
        no_value()
    }
    fn get_accKeyboardShortcut(&self, child: &VARIANT) -> Result<BSTR> {
        self.control(child, |control| match control.kind {
            ControlKind::Slider => Ok(BSTR::from("Left, Right")),
            _ => no_value(),
        })
    }
    fn accFocus(&self) -> Result<VARIANT> {
        self.app(|app| {
            if unsafe { GetFocus() } != self.hwnd {
                return Ok(VARIANT::default());
            }
            Ok(app.ui.focus.map_or(0, |a| a.child_id()).into())
        })
    }
    fn accSelection(&self) -> Result<VARIANT> {
        Ok(VARIANT::default())
    }
    fn get_accDefaultAction(&self, child: &VARIANT) -> Result<BSTR> {
        self.control(child, |control| {
            Ok(BSTR::from(match control.kind {
                ControlKind::Toggle(_) => "Toggle",
                ControlKind::Choice(_) => "Select",
                ControlKind::Slider | ControlKind::Text => return no_value(),
                ControlKind::Menu(true) => "Close",
                ControlKind::Menu(false) => "Open",
                ControlKind::Button => "Press",
            }))
        })
    }
    fn accSelect(&self, flags: i32, child: &VARIANT) -> Result<()> {
        if flags & SELFLAG_TAKESELECTION as i32 != 0 {
            self.command(child, WM_ACCESS_ACTION)
        } else if flags & SELFLAG_TAKEFOCUS as i32 != 0 {
            self.command(child, WM_ACCESS_FOCUS)
        } else {
            Err(E_INVALIDARG.into())
        }
    }
    fn accLocation(&self, left: *mut i32, top: *mut i32, width: *mut i32, height: *mut i32, child: &VARIANT) -> Result<()> {
        if [left, top, width, height].iter().any(|p| p.is_null()) {
            return Err(E_POINTER.into());
        }
        let area = if i32::try_from(child)? == 0 {
            self.app(|_| {
                let mut area = RECT::default();
                unsafe { GetWindowRect(self.hwnd, &mut area)? };
                Ok(area)
            })?
        } else {
            self.control(child, |control| {
                let mut origin = POINT::default();
                unsafe {
                    let _ = ClientToScreen(self.hwnd, &mut origin);
                }
                let RECT { left, top, right, bottom } = control.area;
                Ok(RECT { left: origin.x + left, top: origin.y + top, right: origin.x + right, bottom: origin.y + bottom })
            })?
        };
        unsafe {
            left.write(area.left);
            top.write(area.top);
            width.write(area.right - area.left);
            height.write(area.bottom - area.top);
        }
        Ok(())
    }
    fn accNavigate(&self, direction: i32, start: &VARIANT) -> Result<VARIANT> {
        let start = i32::try_from(start)?;
        let controls = self.items()?;
        let i = controls.iter().position(|c| c.id == start);
        let control = match direction as u32 {
            NAVDIR_FIRSTCHILD if start == 0 => controls.first(),
            NAVDIR_LASTCHILD if start == 0 => controls.last(),
            NAVDIR_NEXT => i.and_then(|i| controls.get(i + 1)),
            NAVDIR_PREVIOUS => i.and_then(|i| i.checked_sub(1)).and_then(|i| controls.get(i)),
            _ => return Err(E_INVALIDARG.into()),
        };
        control.map(|c| c.id.into()).map_or_else(no_value, Ok)
    }
    fn accHitTest(&self, x: i32, y: i32) -> Result<VARIANT> {
        self.app(|app| {
            let mut point = POINT { x, y };
            let mut area = RECT::default();
            unsafe {
                let _ = ScreenToClient(self.hwnd, &mut point);
                GetClientRect(self.hwnd, &mut area)?;
            }
            if point.x < 0 || point.y < 0 || point.x >= area.right || point.y >= area.bottom {
                return Ok(VARIANT::default());
            }
            if let Some(b) = app.band.as_ref().filter(|b| b.hwnd == self.hwnd) {
                return Ok(b.hit(point.x).child_id().into());
            }
            let s = panel_scale(self.hwnd);
            let (x, y) = (point.x as f32 / s, point.y as f32 / s);
            let id = app.ui.hit(x, y).map_or(0, |a| a.child_id());
            Ok(id.into())
        })
    }
    fn accDoDefaultAction(&self, child: &VARIANT) -> Result<()> {
        self.command(child, WM_ACCESS_ACTION)
    }
    fn put_accName(&self, _: &VARIANT, _: &BSTR) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn put_accValue(&self, _: &VARIANT, _: &BSTR) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}

// MSAA child ids stay the same while the list changes, so they aren't consecutive: enumerate the
// real ones.
impl IEnumVARIANT_Impl for Drawn_Impl {
    fn Next(&self, count: u32, output: *mut VARIANT, fetched: *mut u32) -> HRESULT {
        if output.is_null() || (fetched.is_null() && count != 1) {
            return E_POINTER;
        }
        let result = self.items().map(|items| {
            let position = self.position.get();
            let mut n = 0;
            for control in items.iter().skip(position).take(count as usize) {
                unsafe {
                    output.add(n).write(control.id.into());
                }
                n += 1;
            }
            self.position.set(position + n);
            n as u32
        });
        match result {
            Ok(n) => {
                if !fetched.is_null() {
                    unsafe {
                        fetched.write(n);
                    }
                }
                if n == count {
                    S_OK
                } else {
                    S_FALSE
                }
            }
            Err(error) => error.code(),
        }
    }
    fn Skip(&self, count: u32) -> HRESULT {
        match self.items() {
            Ok(items) => {
                let next = self.position.get().saturating_add(count as usize);
                self.position.set(next.min(items.len()));
                if next <= items.len() { S_OK } else { S_FALSE }
            }
            Err(error) => error.code(),
        }
    }
    fn Reset(&self) -> Result<()> {
        self.position.set(0);
        Ok(())
    }
    fn Clone(&self) -> Result<IEnumVARIANT> {
        Ok(Drawn { hwnd: self.hwnd, position: Cell::new(self.position.get()) }.into())
    }
}

/// What screen readers were last told, so only changes are announced.
#[derive(Default)]
pub struct Announcements {
    focus: Option<i32>,
    items: Vec<Control>,
    description: Option<String>,
}

/// Tells screen readers what changed since the last frame: the focus, the list of controls,
/// their states, values and names, and the status. Nothing is done until one has asked for the
/// flyout. (The widget can't have the focus, so it is only read when asked.)
pub fn publish(app: &mut App) {
    if !app.access_used {
        return;
    }
    let hwnd = app.panel;
    let mut events = Vec::new();
    let old = &mut app.access;
    if !unsafe { IsWindowVisible(hwnd) }.as_bool() {
        *old = Announcements::default();
        return;
    }
    let focus = (unsafe { GetFocus() } == hwnd).then(|| app.ui.focus.map_or(0, |a| a.child_id()));
    if let Some(child) = focus.filter(|_| focus != old.focus) {
        events.push((EVENT_OBJECT_FOCUS, child));
    }
    old.focus = focus;
    let items = app.ui.controls();
    if items.iter().map(|i| i.action).ne(old.items.iter().map(|i| i.action)) {
        events.push((EVENT_OBJECT_REORDER, 0));
    }
    for new in &items {
        if let Some(previous) = old.items.iter().find(|item| item.action == new.action) {
            let child = new.action.child_id();
            if new.kind != previous.kind {
                events.push((EVENT_OBJECT_STATECHANGE, child));
            }
            if new.value != previous.value {
                events.push((EVENT_OBJECT_VALUECHANGE, child));
            }
            if new.name != previous.name {
                events.push((EVENT_OBJECT_NAMECHANGE, child));
            }
        }
    }
    old.items = items;
    let description = app.ui.accessible_status();
    if description != old.description {
        events.push((EVENT_OBJECT_DESCRIPTIONCHANGE, 0));
    }
    old.description = description;
    for (kind, child) in events {
        unsafe {
            NotifyWinEvent(kind, hwnd, OBJID_CLIENT.0, child);
        }
    }
}

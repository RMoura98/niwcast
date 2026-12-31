//! Dragging out of Niwcast into another program.
//! What each kind of entry gives follows Tinycast's `Features/Clipboard/Model/ClipDragPayload.swift` (AGPL-3.0).

use super::wide;
use crate::Dragged;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{GlobalFree, HGLOBAL};
use windows::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, STGMEDIUM, STGMEDIUM_0, TYMED_HGLOBAL};
use windows::Win32::System::DataExchange::RegisterClipboardFormatW;
use windows::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};
use windows::Win32::System::Ole::{IDropSource, CF_UNICODETEXT, DROPEFFECT_COPY, DROPEFFECT_LINK, DROPEFFECT_NONE};
use windows::Win32::UI::Shell::{
    BHID_DataObject, IShellItem, SHCreateDataObject, SHCreateItemFromParsingName, SHDoDragDrop,
};

fn add_text(data: &IDataObject, format: u16, text: &str) -> Result<()> {
    let text = wide(text);
    let shape = FORMATETC {
        cfFormat: format,
        ptd: std::ptr::null_mut(),
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
    };
    // SAFETY: the memory is as large as `text`. Once SetData succeeds the object frees it.
    unsafe {
        let memory: HGLOBAL = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2)?;
        let target = GlobalLock(memory).cast::<u16>();
        std::ptr::copy_nonoverlapping(text.as_ptr(), target, text.len());
        let _ = GlobalUnlock(memory);
        let medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: memory },
            pUnkForRelease: Default::default(),
        };
        data.SetData(&shape, &medium, true).inspect_err(|_| drop(GlobalFree(Some(memory))))
    }
}

pub(super) fn data(what: &Dragged) -> Result<IDataObject> {
    // SAFETY: strings outlive the calls.
    unsafe {
        match what {
            Dragged::File(path) | Dragged::App(path) => {
                let path = wide(path);
                let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None)?;
                item.BindToHandler(None, &BHID_DataObject)
            }
            Dragged::Text(text) | Dragged::Link(text) => {
                let data: IDataObject = SHCreateDataObject(None, None, None)?;
                if matches!(what, Dragged::Link(_)) {
                    add_text(&data, RegisterClipboardFormatW(w!("UniformResourceLocatorW")) as u16, text.trim())?;
                }
                add_text(&data, CF_UNICODETEXT.0, text)?;
                Ok(data)
            }
        }
    }
}

/// Copy or link, never move: a drag must not make a file vanish from where it was.
pub fn drag_out(what: &Dragged) -> std::result::Result<bool, String> {
    let allowed = if matches!(what, Dragged::App(_)) { DROPEFFECT_LINK } else { DROPEFFECT_COPY | DROPEFFECT_LINK };
    let done = data(what)
        // SAFETY: Tauri has set up OLE on this thread.
        .and_then(|data| unsafe { SHDoDragDrop(None, &data, None::<&IDropSource>, allowed) });
    done.map(|e| e != DROPEFFECT_NONE).map_err(|e| format!("That couldn't be dragged: {}", e.message()))
}

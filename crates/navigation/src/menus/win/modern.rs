//! Menu bars that apps draw themselves, read through UI Automation, the interface screen readers use.
//! Many list what is in a menu only while it is open. Such a menu is offered as one entry that opens it.

#![allow(non_upper_case_globals)] // For Windows' own names, used as patterns.

use super::with_patience;
use crate::menus::{
    menu::{self, Item, Node, MAX_DEPTH},
    system::Trouble,
};
use std::time::{Duration, Instant};
use windows::{
    core::{Interface, Result},
    Win32::{
        Foundation::HWND,
        System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED},
        System::Variant::VARIANT,
        UI::Accessibility::*,
    },
};

/// How far down a window a menu bar is looked for, and in how many places.
const LEVELS: usize = 9;
const PLACES: usize = 400;
const SEARCHING: Duration = Duration::from_millis(700);
const ONE_CALL_MS: u32 = 700;
const MOST_BARS: usize = 4;
/// Windows' own menu with Restore, Move and Close, which every window has.
const WINDOW_MENU: &str = "SystemMenuBar";

pub struct Ui {
    automation: IUIAutomation,
    /// Asks for the properties below with each element.
    one: IUIAutomationCacheRequest,
    /// The same for everything inside an element, in a single call.
    all: IUIAutomationCacheRequest,
    any: IUIAutomationCondition,
}

struct Com;
impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: pairs with the CoInitializeEx below, on the same thread.
        unsafe { CoUninitialize() };
    }
}

/// `NotResponding` when it takes too long. The work may then still be running.
pub fn on_own_thread<T: Send + 'static>(
    patience: Duration,
    work: impl FnOnce(&Ui) -> std::result::Result<T, Trouble> + Send + 'static,
) -> std::result::Result<T, Trouble> {
    let done = with_patience(patience, move || {
        // SAFETY: a new thread, so no other mode was chosen for it.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok().ok()?;
        let _com = Com;
        let ui = Ui::new().ok()?;
        Some(work(&ui))
    });
    // Without UI Automation, no such menu can be read.
    done.ok_or(Trouble::NotResponding)?.unwrap_or(Err(Trouble::NoMenu))
}

const PROPERTIES: [UIA_PROPERTY_ID; 11] = [
    UIA_NamePropertyId,
    UIA_ControlTypePropertyId,
    UIA_IsEnabledPropertyId,
    UIA_AcceleratorKeyPropertyId,
    UIA_AutomationIdPropertyId,
    UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_IsExpandCollapsePatternAvailablePropertyId,
    UIA_ExpandCollapseExpandCollapseStatePropertyId,
    UIA_IsLegacyIAccessiblePatternAvailablePropertyId,
];

// SAFETY, for this whole block: UI Automation objects are used on the thread that made them, through the
// windows crate's own wrappers, and every value they return is owned.
impl Ui {
    fn new() -> Result<Self> {
        unsafe {
            let automation: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)
                .or_else(|_| CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER))?;
            if let Ok(newer) = automation.cast::<IUIAutomation2>() {
                let _ = newer.SetConnectionTimeout(ONE_CALL_MS);
                let _ = newer.SetTransactionTimeout(ONE_CALL_MS);
                let _ = newer.SetAutoSetFocus(false);
            }
            let request = |scope| -> Result<IUIAutomationCacheRequest> {
                let request = automation.CreateCacheRequest()?;
                for property in PROPERTIES {
                    request.AddProperty(property)?;
                }
                request.SetTreeScope(scope)?;
                Ok(request)
            };
            Ok(Self {
                one: request(TreeScope_Element)?,
                all: request(TreeScope_Subtree)?,
                any: automation.ControlViewCondition()?,
                automation,
            })
        }
    }

    pub fn read(&self, window: HWND) -> Vec<Node> {
        self.bars(window).iter().flat_map(|bar| nodes(bar, 0)).map(|(node, _)| node).collect()
    }

    /// `may_press` is asked last, because whoever waits may have given up by then.
    pub fn press(&self, window: HWND, item: &Item, may_press: impl Fn() -> bool) -> std::result::Result<(), Trouble> {
        let bars = self.bars(window);
        let found = bars.iter().find_map(|bar| find(nodes(bar, 0), item, &mut vec![])).ok_or(Trouble::Changed)?;
        if !may_press() {
            return Err(Trouble::NotResponding);
        }
        match if item.opens { open(&found) } else { choose(&found) } {
            Ok(()) => Ok(()),
            // It is still busy with what was chosen, such as a dialog.
            Err(e) if e.code().0 as u32 == UIA_E_TIMEOUT => Ok(()),
            Err(_) => Err(Trouble::Changed),
        }
    }

    /// The menu bars in a window, each with everything readable inside it.
    fn bars(&self, window: HWND) -> Vec<IUIAutomationElement> {
        let Ok(root) = (unsafe { self.automation.ElementFromHandleBuildCache(window, &self.one) }) else { return vec![] };
        let until = Instant::now() + SEARCHING;
        let (mut bars, mut documents) = (vec![], vec![]);
        let mut level = vec![root];
        let mut places = 0;
        for _ in 0..LEVELS {
            let mut next = vec![];
            for parent in level {
                if places >= PLACES || bars.len() >= MOST_BARS || Instant::now() >= until {
                    break;
                }
                places += 1;
                for child in self.children(&parent) {
                    match kind(&child) {
                        UIA_MenuBarControlTypeId | UIA_MenuControlTypeId => bars.extend(self.whole(&child)),
                        UIA_DocumentControlTypeId => documents.push(child),
                        other if may_hold_a_bar(other) => next.push(child),
                        _ => {}
                    }
                }
            }
            level = next;
        }
        // Apps made of web pages, such as VS Code, keep theirs inside the page.
        if bars.is_empty() {
            for page in documents.iter().take(2) {
                if Instant::now() >= until {
                    break;
                }
                let found = unsafe {
                    self.automation
                        .CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(UIA_MenuBarControlTypeId.0))
                        .and_then(|is_bar| page.FindFirstBuildCache(TreeScope_Descendants, &is_bar, &self.all))
                };
                bars.extend(found);
            }
        }
        bars
    }

    fn children(&self, parent: &IUIAutomationElement) -> Vec<IUIAutomationElement> {
        list(unsafe { parent.FindAllBuildCache(TreeScope_Children, &self.any, &self.one) })
    }

    fn whole(&self, bar: &IUIAutomationElement) -> Option<IUIAutomationElement> {
        let id = unsafe { bar.CachedAutomationId() }.unwrap_or_default();
        if id == WINDOW_MENU {
            return None;
        }
        unsafe { bar.BuildUpdatedCache(&self.all) }.ok()
    }
}

fn list(found: Result<IUIAutomationElementArray>) -> Vec<IUIAutomationElement> {
    let Ok(found) = found else { return vec![] };
    // SAFETY: the positions come from the array's own length.
    unsafe { (0..found.Length().unwrap_or(0)).filter_map(|i| found.GetElement(i).ok()).collect() }
}

fn kind(element: &IUIAutomationElement) -> UIA_CONTROLTYPE_ID {
    // SAFETY: reads what was fetched with the element. The same goes for the functions below.
    unsafe { element.CachedControlType() }.unwrap_or_default()
}

/// Leaves out what can hold thousands of rows and never a menu bar.
fn may_hold_a_bar(kind: UIA_CONTROLTYPE_ID) -> bool {
    [
        UIA_WindowControlTypeId,
        UIA_PaneControlTypeId,
        UIA_GroupControlTypeId,
        UIA_CustomControlTypeId,
        UIA_TitleBarControlTypeId,
        UIA_ToolBarControlTypeId,
        UIA_AppBarControlTypeId,
        UIA_HeaderControlTypeId,
    ]
    .contains(&kind)
}

fn has(element: &IUIAutomationElement, property: UIA_PROPERTY_ID) -> bool {
    unsafe { element.GetCachedPropertyValue(property) }.is_ok_and(|v| bool::try_from(&v).unwrap_or(false))
}

fn state(element: &IUIAutomationElement) -> Option<ExpandCollapseState> {
    if !has(element, UIA_IsExpandCollapsePatternAvailablePropertyId) {
        return None;
    }
    let value = unsafe { element.GetCachedPropertyValue(UIA_ExpandCollapseExpandCollapseStatePropertyId) }.ok()?;
    i32::try_from(&value).ok().map(ExpandCollapseState).filter(|s| *s != ExpandCollapseState_LeafNode)
}

/// The entries of a bar or menu, each with its element.
fn nodes(parent: &IUIAutomationElement, depth: usize) -> Vec<(Node, IUIAutomationElement)> {
    if depth >= MAX_DEPTH {
        return vec![];
    }
    let mut out = vec![];
    for child in list(unsafe { parent.GetCachedChildren() }) {
        if kind(&child) != UIA_MenuItemControlTypeId {
            // A list or frame between a menu and its entries has no name worth showing.
            if [UIA_MenuControlTypeId, UIA_ListControlTypeId].contains(&kind(&child)) || may_hold_a_bar(kind(&child)) {
                out.extend(nodes(&child, depth + 1));
            }
            continue;
        }
        let (title, after_tab) = menu::split_text(&unsafe { child.CachedName() }.unwrap_or_default().to_string());
        let shortcut = unsafe { child.CachedAcceleratorKey() }.unwrap_or_default().to_string();
        let expands = state(&child).is_some();
        let children = nodes(&child, depth + 1).into_iter().map(|(node, _)| node).collect::<Vec<_>>();
        let node = Node {
            title,
            shortcut: if shortcut.trim().is_empty() { after_tab } else { shortcut },
            enabled: unsafe { child.CachedIsEnabled() }.is_ok_and(|e| e.as_bool()),
            can_press: PRESSABLE.iter().any(|p| has(&child, *p)),
            submenu: expands || !children.is_empty(),
            can_open: expands,
            children,
        };
        out.push((node, child));
    }
    out
}

const PRESSABLE: [UIA_PROPERTY_ID; 4] = [
    UIA_IsInvokePatternAvailablePropertyId,
    UIA_IsTogglePatternAvailablePropertyId,
    UIA_IsSelectionItemPatternAvailablePropertyId,
    UIA_IsLegacyIAccessiblePatternAvailablePropertyId,
];

fn find(all: Vec<(Node, IUIAutomationElement)>, item: &Item, trail: &mut Vec<String>) -> Option<IUIAutomationElement> {
    for (node, element) in all {
        if item.is(&node, trail) {
            return Some(element);
        }
        if node.children.is_empty() || !node.enabled {
            continue;
        }
        let named = !node.title.is_empty();
        if named {
            trail.push(node.title);
        }
        let found = if item.parents.starts_with(trail) { find(nodes(&element, 0), item, trail) } else { None };
        if named {
            trail.pop();
        }
        if found.is_some() {
            return found;
        }
    }
    None
}

fn open(element: &IUIAutomationElement) -> Result<()> {
    unsafe { element.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(UIA_ExpandCollapsePatternId)?.Expand() }
}

fn choose(element: &IUIAutomationElement) -> Result<()> {
    unsafe {
        if let Ok(it) = element.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId) {
            return it.Invoke();
        }
        if let Ok(it) = element.GetCurrentPatternAs::<IUIAutomationTogglePattern>(UIA_TogglePatternId) {
            return it.Toggle();
        }
        if let Ok(it) = element.GetCurrentPatternAs::<IUIAutomationSelectionItemPattern>(UIA_SelectionItemPatternId) {
            return it.Select();
        }
        element.GetCurrentPatternAs::<IUIAutomationLegacyIAccessiblePattern>(UIA_LegacyIAccessiblePatternId)?.DoDefaultAction()
    }
}

use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::IUIAutomationElement;
use windows::Win32::UI::Controls::{
    COMBOBOXINFO, EM_GETLINECOUNT, EM_GETSEL, EM_REPLACESEL, EM_SETSEL, GetComboBoxInfo,
    GetListBoxInfo,
};
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::Win32::UI::WindowsAndMessaging::{
    CB_ERR, CB_FINDSTRINGEXACT, CB_GETDROPPEDSTATE, CB_SETCURSEL, CB_SHOWDROPDOWN, CBN_SELCHANGE,
    CBN_SELENDOK, ES_PASSWORD, ES_READONLY, GA_PARENT, GUITHREADINFO, GWL_STYLE, GetAncestor,
    GetDlgCtrlID, GetForegroundWindow, GetGUIThreadInfo, GetWindowLongPtrW,
    GetWindowThreadProcessId, LB_GETCURSEL, LB_SETCURSEL, LBN_SELCHANGE, LBS_NOTIFY,
    SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_COMMAND, WM_GETTEXT, WM_GETTEXTLENGTH, WM_PASTE,
};
use windows::core::HSTRING;

use crate::geometry::Area;
use crate::text::with_windows_line_breaks;
use crate::window::{ChildWindows, WindowFinder};

pub struct ClassicControl {
    window: HWND,
}

impl ClassicControl {
    const FROM_THE_FIRST_ITEM: usize = usize::MAX;
    const TO_THE_END_OF_TEXT: isize = -1;
    const CAN_BE_UNDONE: usize = 1;
    const LONGEST_ANSWER_MS: u32 = 1000;
    const PASTE_ATTEMPTS: u32 = 10;
    const PAUSE_WHILE_OTHERS_READ_CLIPBOARD: Duration = Duration::from_millis(20);

    pub fn of(element: &IUIAutomationElement) -> Option<Self> {
        unsafe { element.CurrentNativeWindowHandle() }
            .ok()
            .filter(|window| !window.is_invalid())
            .map(|window| Self { window })
    }

    pub fn put_text(&self, text: &str) -> bool {
        let Some(combo_box) = self.combo_box() else {
            return self.replace_text(text);
        };
        let field = Self {
            window: combo_box.hwndItem,
        };
        Self::choose(&combo_box, text)
            || (combo_box.hwndItem != combo_box.hwndCombo && field.replace_text(text))
    }

    pub fn put_text_inside(&self, text: &str) -> bool {
        self.only_text_field_inside()
            .is_some_and(|field| field.replace_text(text))
    }

    pub fn text_inside(&self) -> Option<String> {
        self.only_text_field_inside()
            .filter(|field| !field.has_style(ES_PASSWORD))
            .map(|field| field.text())
    }

    pub fn in_focus() -> Option<Self> {
        let mut thread = GUITHREADINFO {
            cbSize: size_of::<GUITHREADINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            let front = GetWindowThreadProcessId(GetForegroundWindow(), None);
            GetGUIThreadInfo(front, &mut thread)
        }
        .ok()?;
        (!thread.hwndFocus.is_invalid()).then_some(Self {
            window: thread.hwndFocus,
        })
    }

    pub fn paste(&self) -> bool {
        let accepts_text =
            self.is_text_field() && self.is_enabled() && !self.has_style(ES_READONLY);
        accepts_text && (0..Self::PASTE_ATTEMPTS).any(|_| self.has_changed_by_pasting())
    }

    pub fn whole_text(&self) -> Option<String> {
        self.is_readable_text_field().then(|| self.text())
    }

    pub fn largest_text_field_in(window: HWND) -> Option<HWND> {
        ChildWindows::descendants(window)
            .into_iter()
            .filter(|&child| ChildWindows::is_shown(child))
            .filter(|&child| Self { window: child }.is_readable_text_field())
            .max_by_key(|&child| Area::from(WindowFinder::outer_rect(child)).pixel_count())
    }

    pub fn select_all_text(&self) -> bool {
        let is_text_field = self.is_text_field();
        if is_text_field {
            self.send(EM_SETSEL, 0, Self::TO_THE_END_OF_TEXT);
        }
        is_text_field
    }

    pub fn drop_list(&self, is_open: bool) -> bool {
        let is_combo_box = self.combo_box().is_some();
        if is_combo_box {
            self.send(CB_SHOWDROPDOWN, usize::from(is_open), 0);
        }
        is_combo_box
    }

    pub fn is_list_of_combo_box(&self) -> bool {
        self.combo_box()
            .is_some_and(|combo_box| combo_box.hwndList == self.window)
    }

    pub fn tell_app_about_choice(&self) {
        if let Some(combo_box) = self.combo_box() {
            Self::choose_at(&combo_box, self.send(LB_GETCURSEL, 0, 0));
        } else if self.is_list_box_that_reports() {
            self.tell_app(LBN_SELCHANGE);
        }
    }

    fn has_changed_by_pasting(&self) -> bool {
        let length_and_caret = || {
            (
                self.send(WM_GETTEXTLENGTH, 0, 0),
                self.send(EM_GETSEL, 0, 0),
            )
        };
        let before = length_and_caret();
        self.send(WM_PASTE, 0, 0);
        let has_changed = length_and_caret() != before;
        if !has_changed {
            thread::sleep(Self::PAUSE_WHILE_OTHERS_READ_CLIPBOARD);
        }
        has_changed
    }

    fn choose(parts: &COMBOBOXINFO, choice: &str) -> bool {
        let combo_box = Self {
            window: parts.hwndCombo,
        };
        let choice = HSTRING::from(choice);
        let index = combo_box.send(
            CB_FINDSTRINGEXACT,
            Self::FROM_THE_FIRST_ITEM,
            choice.as_ptr() as isize,
        );
        let is_offered = index != CB_ERR as isize && combo_box.is_enabled();
        if is_offered {
            Self::choose_at(parts, index);
        }
        is_offered
    }

    fn choose_at(parts: &COMBOBOXINFO, index: isize) {
        let combo_box = Self {
            window: parts.hwndCombo,
        };
        let list = Self {
            window: parts.hwndList,
        };
        if combo_box.send(CB_GETDROPPEDSTATE, 0, 0) != 0 {
            combo_box.drop_list(false);
        }
        list.send(LB_SETCURSEL, index as usize, 0);
        [CBN_SELENDOK, CBN_SELCHANGE]
            .into_iter()
            .for_each(|event| combo_box.tell_app(event));
        let has_app_kept_choice = list.send(LB_GETCURSEL, 0, 0) == index;
        if has_app_kept_choice {
            combo_box.send(CB_SETCURSEL, index as usize, 0);
        }
    }

    fn replace_text(&self, text: &str) -> bool {
        let accepts_text =
            self.is_enabled() && !self.has_style(ES_READONLY) && self.select_all_text();
        if accepts_text {
            let text = HSTRING::from(with_windows_line_breaks(text));
            self.send(EM_REPLACESEL, Self::CAN_BE_UNDONE, text.as_ptr() as isize);
        }
        accepts_text
    }

    fn text(&self) -> String {
        let length = self.send(WM_GETTEXTLENGTH, 0, 0).max(0) as usize;
        let mut buffer = vec![0u16; length + 1];
        let copied = self.send(WM_GETTEXT, buffer.len(), buffer.as_mut_ptr() as isize);
        String::from_utf16_lossy(&buffer[..copied.max(0) as usize])
    }

    fn only_text_field_inside(&self) -> Option<Self> {
        let mut fields = ChildWindows::descendants(self.window)
            .into_iter()
            .map(|window| Self { window })
            .filter(Self::is_text_field);
        let only_field = fields.next()?;
        fields.next().is_none().then_some(only_field)
    }

    fn is_readable_text_field(&self) -> bool {
        self.is_text_field() && !self.has_style(ES_PASSWORD)
    }

    fn is_text_field(&self) -> bool {
        self.send(EM_GETLINECOUNT, 0, 0) > 0
    }

    fn combo_box(&self) -> Option<COMBOBOXINFO> {
        let mut parts = COMBOBOXINFO {
            cbSize: size_of::<COMBOBOXINFO>() as u32,
            ..Default::default()
        };
        unsafe { GetComboBoxInfo(self.window, &mut parts) }
            .ok()
            .map(|()| parts)
            .filter(|parts| !parts.hwndCombo.is_invalid())
    }

    fn is_list_box_that_reports(&self) -> bool {
        let is_list_box = unsafe { GetListBoxInfo(self.window) } != 0;
        is_list_box && self.has_style(LBS_NOTIFY)
    }

    fn is_enabled(&self) -> bool {
        unsafe { IsWindowEnabled(self.window) }.as_bool()
    }

    fn has_style(&self, style: i32) -> bool {
        let own_style = unsafe { GetWindowLongPtrW(self.window, GWL_STYLE) } as i32;
        own_style & style != 0
    }

    fn tell_app(&self, event: u32) {
        let id = unsafe { GetDlgCtrlID(self.window) } as u16;
        let app = Self {
            window: unsafe { GetAncestor(self.window, GA_PARENT) },
        };
        app.send(
            WM_COMMAND,
            usize::from(id) | (event as usize) << u16::BITS,
            self.window.0 as isize,
        );
    }

    fn send(&self, message: u32, first: usize, second: isize) -> isize {
        let mut answer = 0;
        unsafe {
            SendMessageTimeoutW(
                self.window,
                message,
                WPARAM(first),
                LPARAM(second),
                SMTO_ABORTIFHUNG,
                Self::LONGEST_ANSWER_MS,
                Some(&mut answer),
            );
        }
        answer as isize
    }
}

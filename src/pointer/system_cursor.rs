use windows::Win32::UI::Magnification::{MagInitialize, MagShowSystemCursor};

pub struct SystemCursor {
    can_be_hidden: bool,
    is_hidden: bool,
}

impl SystemCursor {
    pub fn new() -> Self {
        Self {
            can_be_hidden: unsafe { MagInitialize() }.as_bool(),
            is_hidden: false,
        }
    }

    pub fn hide(&mut self) {
        if self.can_be_hidden && !self.is_hidden {
            self.is_hidden = unsafe { MagShowSystemCursor(false) }.as_bool();
        }
    }

    pub fn show(&mut self) {
        if self.is_hidden {
            self.is_hidden = !unsafe { MagShowSystemCursor(true) }.as_bool();
        }
    }
}

impl Drop for SystemCursor {
    fn drop(&mut self) {
        self.show();
    }
}

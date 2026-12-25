use std::ops::Deref;

#[derive(Clone)]
pub struct MtaShared<T>(T);

impl<T> MtaShared<T> {
    pub const fn new(value: T) -> Self {
        Self(value)
    }
}

impl<T> Deref for MtaShared<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.0
    }
}

unsafe impl<T> Send for MtaShared<T> {}

unsafe impl<T> Sync for MtaShared<T> {}

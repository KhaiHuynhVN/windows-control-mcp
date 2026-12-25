use anyhow::{Context, Result};
use windows::Win32::Foundation::{HANDLE, HLOCAL, LocalFree};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW};
use windows::core::{PCWSTR, w};

pub struct SharedObjects;

impl SharedObjects {
    const USABLE_BY_NORMAL_AND_ADMINISTRATOR_PROCESSES: PCWSTR =
        w!("D:(A;;GA;;;WD)S:(ML;;NW;;;LW)");

    pub fn event(name: PCWSTR) -> Result<HANDLE> {
        Self::create(|attributes| unsafe { CreateEventW(Some(attributes), true, false, name) })
    }

    pub fn mutex(name: PCWSTR) -> Result<HANDLE> {
        Self::create(|attributes| unsafe { CreateMutexW(Some(attributes), false, name) })
    }

    fn create(
        open: impl FnOnce(&SECURITY_ATTRIBUTES) -> windows::core::Result<HANDLE>,
    ) -> Result<HANDLE> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                Self::USABLE_BY_NORMAL_AND_ADMINISTRATOR_PROCESSES,
                SDDL_REVISION_1,
                &mut descriptor,
                None,
            )
        }
        .context("the access rules for shared objects are invalid")?;
        let object = open(&SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: false.into(),
        });
        unsafe { LocalFree(Some(HLOCAL(descriptor.0))) };
        object.context("Windows could not create an object shared between agents")
    }
}

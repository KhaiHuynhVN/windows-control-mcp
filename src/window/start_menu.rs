use std::iter;
use std::path::Path;

use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, IEnumShellItems, IShellItem, IShellItem2, KF_FLAG_DEFAULT,
    SHGetKnownFolderItem, SIGDN, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::core::{Interface, PWSTR, Result};

use super::models::StartMenuApp;
use crate::text::{comparable, contains_start_of_words};

pub struct StartMenu;

impl StartMenu {
    const APPS_FOLDER: &'static str = "shell:AppsFolder\\";
    const PROGRAM_EXTENSION: &'static str = "exe";

    pub fn apps_called(name: &str) -> Result<Vec<StartMenuApp>> {
        let wanted = comparable(name.trim());
        let items = Self::items()?;
        let exactly_named = items.iter().find(|(name, _)| comparable(name) == wanted);
        Ok(match exactly_named {
            Some((name, item)) => Self::describe(name, item).into_iter().collect(),
            None => items
                .iter()
                .filter(|(name, _)| contains_start_of_words(&comparable(name), &wanted))
                .filter_map(|(name, item)| Self::describe(name, item))
                .collect(),
        })
    }

    fn items() -> Result<Vec<(String, IShellItem)>> {
        let every_item: IEnumShellItems = unsafe {
            SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?
                .BindToHandler(None, &BHID_EnumItems)?
        };
        Ok(iter::from_fn(|| {
            let mut next = [None];
            unsafe { every_item.Next(&mut next, None) }.ok()?;
            next.into_iter().next().flatten()
        })
        .filter_map(|item| Some((Self::name_of(&item, SIGDN_NORMALDISPLAY)?, item)))
        .collect())
    }

    fn describe(name: &str, item: &IShellItem) -> Option<StartMenuApp> {
        let id = Self::name_of(item, SIGDN_PARENTRELATIVEPARSING)?;
        Some(StartMenuApp {
            name: name.to_owned(),
            address: format!("{}{id}", Self::APPS_FOLDER),
            program_name: Self::program_behind(item),
        })
    }

    fn program_behind(item: &IShellItem) -> Option<String> {
        let path = unsafe {
            item.cast::<IShellItem2>()
                .ok()?
                .GetString(&PKEY_Link_TargetParsingPath)
        }
        .ok()
        .and_then(Self::take_text)?;
        let path = Path::new(&path);
        let is_program = path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case(Self::PROGRAM_EXTENSION));
        is_program.then(|| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })?
    }

    fn name_of(item: &IShellItem, kind: SIGDN) -> Option<String> {
        unsafe { item.GetDisplayName(kind) }
            .ok()
            .and_then(Self::take_text)
    }

    fn take_text(text: PWSTR) -> Option<String> {
        unsafe {
            let copy = text.to_string().ok();
            CoTaskMemFree(Some(text.as_ptr().cast()));
            copy
        }
    }
}

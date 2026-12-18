//! Read the executable Windows actually resolves for .crab, without changing the registry.
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Association {
    Current,
    Missing,
    Other,
    Unavailable,
}

pub fn status() -> Association {
    #[cfg(windows)]
    {
        windows::status()
    }
    #[cfg(not(windows))]
    {
        Association::Unavailable
    }
}

#[cfg(windows)]
mod windows {
    use super::Association;
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};

    #[link(name = "shlwapi")]
    extern "system" {
        fn AssocQueryStringW(
            flags: u32,
            kind: u32,
            extension: *const u16,
            verb: *const u16,
            output: *mut u16,
            characters: *mut u32,
        ) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn CompareStringOrdinal(
            a: *const u16,
            alen: i32,
            b: *const u16,
            blen: i32,
            ignore_case: i32,
        ) -> i32;
    }

    const ASSOCF_INIT_IGNOREUNKNOWN: u32 = 0x0000_0400;
    const ASSOCSTR_EXECUTABLE: u32 = 2;
    const S_FALSE: i32 = 1;
    const CSTR_EQUAL: i32 = 2;
    const NO_ASSOCIATION: i32 = 0x8007_0483_u32 as i32;
    const FILE_NOT_FOUND: i32 = 0x8007_0002_u32 as i32;
    const PATH_NOT_FOUND: i32 = 0x8007_0003_u32 as i32;

    fn failure(code: i32) -> Association {
        match code {
            NO_ASSOCIATION | FILE_NOT_FOUND | PATH_NOT_FOUND => Association::Missing,
            _ => Association::Unavailable,
        }
    }

    fn executable(extension: &str) -> Result<PathBuf, Association> {
        let extension = extension.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
        let mut characters = 0;
        // SAFETY: the extension is NUL-terminated and the length pointer is valid.
        let size = unsafe {
            AssocQueryStringW(
                ASSOCF_INIT_IGNOREUNKNOWN,
                ASSOCSTR_EXECUTABLE,
                extension.as_ptr(),
                std::ptr::null(),
                std::ptr::null_mut(),
                &mut characters,
            )
        };
        if size != S_FALSE || !(2..=32_768).contains(&characters) {
            return Err(failure(size));
        }
        let mut output = vec![0; characters as usize];
        // SAFETY: the allocated buffer holds the size passed to Windows.
        let result = unsafe {
            AssocQueryStringW(
                ASSOCF_INIT_IGNOREUNKNOWN,
                ASSOCSTR_EXECUTABLE,
                extension.as_ptr(),
                std::ptr::null(),
                output.as_mut_ptr(),
                &mut characters,
            )
        };
        if result != 0 {
            return Err(failure(result));
        }
        let end = output
            .iter()
            .position(|&unit| unit == 0)
            .ok_or(Association::Unavailable)?;
        if end == 0 {
            return Err(Association::Missing);
        }
        Ok(PathBuf::from(OsString::from_wide(&output[..end])))
    }

    fn equal(a: &Path, b: &Path) -> bool {
        let a = a.as_os_str().encode_wide().collect::<Vec<_>>();
        let b = b.as_os_str().encode_wide().collect::<Vec<_>>();
        // SAFETY: both pointers refer to the provided UTF-16 buffers.
        unsafe {
            CompareStringOrdinal(a.as_ptr(), a.len() as i32, b.as_ptr(), b.len() as i32, 1)
                == CSTR_EQUAL
        }
    }

    fn same_executable(a: &Path, b: &Path) -> bool {
        equal(a, b)
            || match (a.canonicalize(), b.canonicalize()) {
                (Ok(a), Ok(b)) => equal(&a, &b),
                _ => false,
            }
    }

    pub(super) fn status() -> Association {
        let Ok(running) = std::env::current_exe() else {
            return Association::Unavailable;
        };
        match executable(&format!(".{}", crab_core::project::PROJECT_EXT)) {
            Ok(handler) if same_executable(&handler, &running) => Association::Current,
            Ok(_) => Association::Other,
            Err(status) => status,
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn distinguishes_two_copies_and_ignores_windows_case() {
            assert!(same_executable(
                Path::new(r"C:\Тест\CrabLogic.exe"),
                Path::new(r"c:\тест\crablogic.exe")
            ));
            assert!(!same_executable(
                Path::new(r"C:\Old\CrabLogic.exe"),
                Path::new(r"C:\New\CrabLogic.exe")
            ));
        }

        #[test]
        fn unregistered_extension_is_not_current() {
            assert_eq!(
                executable(".crablogic-no-association-test-7b6fc2"),
                Err(Association::Missing)
            );
        }
    }
}
